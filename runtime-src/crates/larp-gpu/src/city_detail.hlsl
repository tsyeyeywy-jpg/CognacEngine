// DLSS linear HDR output. Same t0/u0 and b0 layout as the existing sharpening pass.
// A 16x16 group writes a single tile. Clamp reads to the actual upscaled viewport.
cbuffer Detail : register(b0) {
    uint2 extent : packoffset(c6.x);
    float amount : packoffset(c6.z);
};
Texture2D<float4> src : register(t0);
RWTexture2D<float4> dst : register(u0);

float luminance(float3 rgb) {
    return max(dot(rgb, float3(0.2126, 0.7152, 0.0722)), 0.0);
}

// One luminance per pixel plus a two-pixel border. Partial groups
// participate through the group barrier, even outside the viewport.
groupshared float tile[20][20];

[numthreads(16,16,1)]
void main(uint3 id : SV_DispatchThreadID, uint3 local : SV_GroupThreadID) {
    int2 last = int2(extent)-1;
    int2 p = int2(local.xy)+2;
    int x=p.x, t=p.y;
    float4 c = src.Load(int3(min(int2(id.xy),last),0));
    float y = luminance(c.rgb);
    tile[t][x] = y;
    // 144 threads cover the two top and bottom rows and four side columns.
    int i = local.y * 16 + local.x;
    if (i < 144) {
        int2 q = i < 80 ? int2(i%20, i/20 + (i>=40 ? 16 : 0))
                        : int2(i%4 + (i%4>=2 ? 16 : 0), (i-80)/4 + 2);
        int2 at = clamp(int2(id.xy) + q - p, int2(0,0), last);
        tile[q.y][q.x] = luminance(src.Load(int3(at,0)).rgb);
    }
    GroupMemoryBarrierWithGroupSync();
    if (any(id.xy >= extent)) return;
    float n=tile[t-1][x], s=tile[t+1][x], w=tile[t][x-1], e=tile[t][x+1];
    float lo = min(min(n,s), min(w,e));
    float hi = max(max(n,s), max(w,e));
    float mean = (n+s+w+e)*0.25;

    // A noisy highlight can occupy a pair or a 2x2 footprint after
    // reconstruction. A single bright neighbour cannot validate the peak.
    // Demand support on both sides in at least one direction. Continuous
    // edges, narrow lines, diagonal lettering and specular bands survive.
    float support = max(min(n,s),min(w,e));
    float peak = y;
    // DLSS can spread a subpixel spark into a 3-4 pixel island.
    // Test the outer ring too, but only at local crests.
    [branch] if (y > max(0.006, mean*1.035) && y > support*1.04) {
        float d0=tile[t-1][x-1], d1=tile[t+1][x+1];
        float d2=tile[t+1][x-1], d3=tile[t-1][x+1];
        support = max(support,max(min(d0,d1),min(d2,d3)));
        // Permit corners and the shoulders of larger highlights. At least
        // four bright neighbours means a connected area, not a 2x2 dot.
        float threshold = (y-0.012) * (1.0/1.9);
        float count = dot(step(threshold.xxxx,float4(n,s,w,e)),1.0.xxxx)
                    + dot(step(threshold.xxxx,float4(d0,d1,d2,d3)),1.0.xxxx);
        float single = count < 4.0 ? max(0.0,y - (support*1.9 + 0.012)) : 0.0;
        float4 across = float4(tile[t-2][x],tile[t+2][x],tile[t][x-2],tile[t][x+2]);
        float4 corners = float4(tile[t-2][x-2],tile[t+2][x+2],tile[t+2][x-2],tile[t-2][x+2]);
        float4 pairs = min(float4(across.xz,corners.xz),float4(across.yw,corners.yw));
        float farSupport = max(max(pairs.x,pairs.y),max(pairs.z,pairs.w));
        float gate = max(0.0,(y-0.005)/1.55);
        float coverage = dot(step(gate.xxxx,across)+step(gate.xxxx,corners),1.0.xxxx);
        float cluster = coverage < 3.0 ? max(0.0, y - (farSupport*1.55 + 0.005)) : 0.0;
        float excess = max(single,0.72*cluster);
        // Protect coloured lamps. Scale RGB together, never replace a hue.
        float neutral = saturate(2.0 * min(c.r,min(c.g,c.b)) / (y+1e-5));
        float strength = lerp(0.25,0.94,neutral);
        peak -= strength * excess;
    }
    // Bound sharpening to the contrast already present, avoiding halos.
    float delta = (y-mean) * amount;
    float limit = y*0.16;
    float change = peak < y ? 0.0 : clamp(delta, max(-limit,min(lo-y,0.0)), min(limit,max(hi-y,0.0)));
    float gain = (peak+change+1e-5)/(y+1e-5);
    dst[id.xy] = float4(c.rgb*gain, c.a);
}
