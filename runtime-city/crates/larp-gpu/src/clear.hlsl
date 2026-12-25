// Sharpening of DLSS's linear HDR output for a picture drawn at three fifths
// of its side (1536x864 into 2560x1440). What the upscaling softens there is
// not one pixel wide but nearly two: a filter that weighs a pixel against its
// four neighbours alone (crisp.hlsl) sharpens the grain first and the edge
// last. This one takes back two sizes: the pixel against the eight around it,
// and those nine against the four two pixels away.
//
// By ratios alone, as crisp.hlsl: the title's output is unexposed. The root of
// the light is what is compared, the colour is scaled by the change, so an
// edge gets no coloured seam; and the result stays within the neighbours'
// range but for a twentieth of it, so a bright edge gets no halo.
//
// Three pictures of the game at 1440p, made small to 864 lines and large
// again, against themselves, both filters at the strength of 0.5: outdoors
// this one comes 0.1 and 0.25 dB nearer to the picture than crisp.hlsl,
// indoors they are alike; with 3 % of grain added to the small picture it is
// 0.1 to 0.35 dB nearer in all three.
//
// Half of the strength asked for is taken (1.4.2.9). On a driving scene whose
// right picture is known, DLSS's own output has 0.8 to 0.95 of the finest
// detail there should be; the whole of 0.5 made 1.1 of it in wires and 1.65
// in leaves and road, and with it 1 to 12 dB of what is not in the picture:
// grain. Half makes 1.0 and 1.35, and is 0.7 to 4 dB nearer in all of them.
//
// Same t0/u0 and b0 layout as the other filters of the pass.
cbuffer Clear : register(b0) {
    uint2 extent : packoffset(c6.x);
    float amount : packoffset(c6.z);
};
Texture2D<float4> src : register(t0);
RWTexture2D<float4> dst : register(u0);

static const float OVERSHOOT = 0.05;      // past the neighbours' range, of it
static const float2 GRAIN = { 0.006, 0.03 }; // contrast of a flat wall's noise, and of detail
static const float EDGE = 0.4;            // how much less at an edge of full contrast
static const float TAKEN = 0.5;           // of the strength asked for (below)
static const float MOST = 3.0;            // the most a pixel's light is scaled by

float light(int2 at) {
    float3 c = src.Load(int3(clamp(at, int2(0, 0), int2(extent) - 1), 0)).rgb;
    float y = dot(c, float3(0.25, 0.5, 0.25));
    return isfinite(y) ? sqrt(max(y, 0.0)) : 0.0;
}

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) {
        return;
    }
    int2 at = int2(id.xy);
    float4 whole = src.Load(int3(at, 0));
    float e = light(at);
    float n = light(at + int2(0, -1)), w = light(at + int2(-1, 0));
    float o = light(at + int2(1, 0)), s = light(at + int2(0, 1));
    float nw = light(at + int2(-1, -1)), no = light(at + int2(1, -1));
    float sw = light(at + int2(-1, 1)), so = light(at + int2(1, 1));
    float far = 0.25 * (light(at + int2(0, -2)) + light(at + int2(-2, 0)) + light(at + int2(2, 0)) + light(at + int2(0, 2)));
    float low = min(min(min(n, w), min(o, s)), min(min(nw, no), min(sw, so)));
    float high = max(max(max(n, w), max(o, s)), max(max(nw, no), max(sw, so)));
    low = min(low, e);
    high = max(high, e);
    if (!(high > 1e-6) || !(e > 1e-6)) {
        dst[id.xy] = whole;
        return;
    }
    float cross = 0.25 * (n + w + o + s);
    float corner = 0.25 * (nw + no + sw + so);
    float range = high - low;
    float contrast = range / high;
    float near = e - (2.0 * cross + corner) / 3.0;
    float wide = 0.4 * e + 0.4 * cross + 0.2 * corner - far;
    float much = smoothstep(GRAIN.x, GRAIN.y, contrast) * (1.0 - EDGE * smoothstep(0.4, 1.0, contrast));
    float strength = TAKEN * saturate(amount) * much;
    float made = e + strength * (1.4 * near + 2.0 * wide);
    made = clamp(made, max(low - OVERSHOOT * range, 0.0), high + OVERSHOOT * range);
    float ratio = min(made * made / (e * e), MOST);
    // Below zero (outside the picture's primaries) is kept as it was, and so
    // is a channel that is no number.
    float3 c = whole.rgb;
    dst[id.xy] = float4(isfinite(c.r) ? max(c.r, 0.0) * ratio + min(c.r, 0.0) : c.r,
                        isfinite(c.g) ? max(c.g, 0.0) * ratio + min(c.g, 0.0) : c.g,
                        isfinite(c.b) ? max(c.b, 0.0) * ratio + min(c.b, 0.0) : c.b, whole.a);
}
