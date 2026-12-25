// vectors.hlsl - larp's own pass ahead of DLSS: the title's motion vectors without the noise of single pixels, and how
// much of it there was (crate::vectors).
//
// A surface moves as one: over two pixels each way its vectors differ by hundredths of a pixel, or by what a slope in
// the picture makes of them. Vectors that differ from pixel to pixel at random send DLSS to another place of its history
// for each: wires come out as teeth, edges with crumbs, leaves as blots. The mean of a pixel's own surface is given in
// their place, and only there: where the vectors around agree, they go through as they are. So they do where things of
// their own motions stand side by side at one depth, as leaves in the wind do: there a pixel has neighbours that go
// exactly its way, which noise does not leave it.

cbuffer Constants : register(b0)
{
    uint2 size;     // the part of the textures in use
    float2 scale;   // the vectors to render pixels
    uint inverted;  // depth is 1 at the near plane
    uint clean;     // 0: measured alone
    uint2 unused;
};
Texture2D<float4> depth : register(t0);
Texture2D<float4> vectors : register(t1);
RWTexture2D<float2> cleaned : register(u0);
RWByteAddressBuffer counts : register(u1); // never cleared: the reader takes differences

#define ROUND 2                   // pixels each way
#define SIDE (8 + 2 * ROUND)
#define SAME_DEPTH 0.04           // of the nearer one's depth
#define SAME_MOTION 1.5           // render pixels in x and in y: another thing's motion beyond
#define ROUGH float2(0.06, 0.16)  // render pixels: vectors as they are below, the mean above
#define ALIKE 0.04                // render pixels: two neighbours that go the same way
#define MOTIONS float2(0.1, 0.3)  // the part of such pairs: noise below, motions of their own above
#define SOLID 12                  // pixels of the 25 of the same surface, for the measurement

groupshared float3 around[SIDE * SIDE]; // the vector in render pixels, how near
groupshared uint tally[12];             // still, below 4, below 12, faster: pixels, their roughness, noisy ones

[numthreads(8, 8, 1)] void main(uint3 group : SV_GroupID, uint3 at : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    if (index < 12)
        tally[index] = 0;
    for (uint n = index; n < SIDE * SIDE; n += 64)
    {
        const int2 p = int2(group.xy * 8) + int2(n % SIDE, n / SIDE) - ROUND;
        const float d = depth.Load(int3(p, 0)).x;
        // Past the picture's edge: at no depth of anything in it.
        around[n] = all(p >= 0 && p < int2(size)) ? float3(vectors.Load(int3(p, 0)).xy * scale, inverted != 0 ? d : 1.0 - d) : float3(0, 0, -1);
    }
    GroupMemoryBarrierWithGroupSync();

    const uint2 pixel = group.xy * 8 + at.xy;
    const bool inside = all(pixel < size);
    const uint middle = (at.y + ROUND) * SIDE + at.x + ROUND;
    const float3 own = around[middle];
    float2 mean = 0;
    float same = 0;
    int x, y;
    [unroll] for (y = -ROUND; y <= ROUND; ++y)
        [unroll] for (x = -ROUND; x <= ROUND; ++x)
        {
            const float3 v = around[int(middle) + y * SIDE + x];
            const bool one = abs(v.z - own.z) <= SAME_DEPTH * max(v.z, own.z) && all(abs(v.xy - own.xy) <= SAME_MOTION);
            mean += one ? v.xy : 0;
            same += one ? 1 : 0;
        }
    mean /= max(same, 1);
    float rough = 0;
    [unroll] for (y = -ROUND; y <= ROUND; ++y)
        [unroll] for (x = -ROUND; x <= ROUND; ++x)
        {
            const float3 v = around[int(middle) + y * SIDE + x];
            const bool one = abs(v.z - own.z) <= SAME_DEPTH * max(v.z, own.z) && all(abs(v.xy - own.xy) <= SAME_MOTION);
            rough += one ? length(v.xy - mean) : 0;
        }
    rough /= max(same, 1);
    float pairs = 0, alike = 0;
    [unroll] for (y = -ROUND; y <= ROUND; ++y)
        [unroll] for (x = -ROUND; x < ROUND; ++x)
        {
            // Each pixel beside the next one, along the rows and down the columns.
            const int a = int(middle) + y * SIDE + x, b = int(middle) + x * SIDE + y;
            const float3 v = around[a], right = around[a + 1], u = around[b], below = around[b + SIDE];
            const float2 one = float2(max(abs(v.z - own.z), abs(right.z - own.z)) <= SAME_DEPTH * own.z ? 1 : 0,
                                      max(abs(u.z - own.z), abs(below.z - own.z)) <= SAME_DEPTH * own.z ? 1 : 0);
            pairs += one.x + one.y;
            alike += (length(v.xy - right.xy) <= ALIKE ? one.x : 0) + (length(u.xy - below.xy) <= ALIKE ? one.y : 0);
        }
    const float noise = same >= 3 ? smoothstep(ROUGH.x, ROUGH.y, rough) * (1 - smoothstep(MOTIONS.x, MOTIONS.y, alike / max(pairs, 1))) : 0;

    if (inside)
    {
        const float2 asked = vectors.Load(int3(pixel, 0)).xy;
        const float share = clean != 0 ? noise : 0;
        // (Nothing is made of a vector that is no number: `same` is 0 there.)
        cleaned[pixel] = share > 0 ? lerp(asked, mean / scale, share) : asked;
    }

    // One group of sixteen is measured.
    const bool measured = ((group.x | group.y) & 3) == 0;
    if (measured && inside && same >= SOLID)
    {
        const float speed = length(mean);
        const uint bin = speed < 1 ? 0 : speed < 4 ? 1 : speed < 12 ? 2 : 3;
        InterlockedAdd(tally[bin * 3], 1);
        InterlockedAdd(tally[bin * 3 + 1], uint(rough * 64 + 0.5));
        InterlockedAdd(tally[bin * 3 + 2], noise > 0.5 ? 1 : 0);
    }
    GroupMemoryBarrierWithGroupSync();
    if (measured && index < 12 && tally[index] != 0)
        counts.InterlockedAdd(index * 4, tally[index]);
}
