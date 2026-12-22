// Sharpening of DLSS's linear HDR output: the lobe of AMD's RCAS (FidelityFX
// Super Resolution 1, MIT), over the five pixels' own brightest instead of
// over 1. The title's output is unexposed: a filter with thresholds in
// absolute light (NIS's linear mode) left a dark scene as soft as it was and
// overshot on bright edges, a halo around hair and signs. Here the change
// depends on the ratios between neighbours alone, the same in any light.
//
// Same t0/u0 and b0 layout as the other filters of the pass.
cbuffer Crisp : register(b0) {
    uint2 extent : packoffset(c6.x);
    float amount : packoffset(c6.z);
};
Texture2D<float4> src : register(t0);
RWTexture2D<float4> dst : register(u0);

static const float MOST = 0.1875;      // RCAS's limit of the lobe, 1/4 - 1/16
static const float OVERSHOOT = 0.10;   // past the neighbours' range, of its ends

float3 load(int2 at) {
    float3 c = src.Load(int3(clamp(at, int2(0, 0), int2(extent) - 1), 0)).rgb;
    return float3(isfinite(c.r) ? max(c.r, 0.0) : 0.0, isfinite(c.g) ? max(c.g, 0.0) : 0.0, isfinite(c.b) ? max(c.b, 0.0) : 0.0);
}

float luma(float3 c) {
    return dot(c, float3(0.25, 0.5, 0.25));
}

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) {
        return;
    }
    int2 at = int2(id.xy);
    float4 whole = src.Load(int3(at, 0));
    float3 e = load(at);
    float3 b = load(at + int2(0, -1));
    float3 d = load(at + int2(-1, 0));
    float3 f = load(at + int2(1, 0));
    float3 h = load(at + int2(0, 1));
    float3 low4 = min(min(b, d), min(f, h));
    float3 high4 = max(max(b, d), max(f, h));
    float3 low = min(low4, e);
    float3 high = max(high4, e);
    float peak = max(high.r, max(high.g, high.b));
    if (!(peak > 1e-7)) {
        dst[id.xy] = whole;
        return;
    }
    // In units of twice the brightest: always room above, in any light.
    float unit = 0.5 / peak;
    float3 lo = low4 * unit;
    float3 hi = high4 * unit;
    float3 hit_low = lo / max(4.0 * hi, 1e-6);
    float3 hit_high = (1.0 - hi) / (4.0 * lo - 4.0);
    float3 lobes = max(-hit_low, hit_high);
    // Past 1 the asked amount widens the limit a little; the sum of the
    // weights stays above zero (4 * lobe > -1).
    float lobe = max(-MOST, min(max(lobes.r, max(lobes.g, lobes.b)), 0.0)) * clamp(amount * 2.5, 0.0, 1.0);
    lobe *= 1.0 + 0.4 * saturate(amount - 0.4);
    // A pixel apart from all four neighbours is grain sooner than detail.
    float le = luma(e), lb = luma(b), ld = luma(d), lf = luma(f), lh = luma(h);
    float range = max(max(max(lb, ld), max(lf, lh)), le) - min(min(min(lb, ld), min(lf, lh)), le);
    float grain = saturate(abs(0.25 * (lb + ld + lf + lh) - le) / max(range, 1e-7));
    lobe *= 1.0 - 0.5 * grain;
    float3 made = (lobe * (b + d + f + h) + e) / (1.0 + 4.0 * lobe);
    made = clamp(made, low * (1.0 - OVERSHOOT), high * (1.0 + OVERSHOOT));
    // Below zero (outside the picture's primaries) is kept as it was.
    dst[id.xy] = float4(made + min(whole.rgb, 0.0), whole.a);
}
