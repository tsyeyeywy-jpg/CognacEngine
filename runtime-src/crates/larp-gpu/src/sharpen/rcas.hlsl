// AMD FidelityFX RCAS (robust contrast adaptive sharpening; AMD's is MIT, Copyright (c) 2021 Advanced Micro
// Devices, Inc.) on DLSS's picture, in a hue-preserving perceptual space, with a ceiling on what a pixel gains.
//
// Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later), crates/larp-gpu/src/sharpen.rs (its changelog
// 0.4.3, "HDR-Safe AMD RCAS"): the space, the lobe with its noise damping and the ceiling are its. Ours differs so
// that the result follows the exposure of the title's scene, which is not known here (it is tone mapped later):
// - The five taps are divided by the brightest of them before they enter the space and multiplied by it after: a
//   scene k times as bright gives a result k times as bright, whatever k. VODKA's space has its white at 1.
// - The ceiling is then 1.5 times the brightest tap at every exposure (VODKA's 1.25 times + 0.25, at 1).
// - Values above 5000 are kept (in VODKA's space they come back as 4999), up to the largest half float.
// - A pixel the filter does not move is written as it was read, to the bit.
//
// SHARPEN_HDR 1: linear, scene-referred light. 0: a display's, in [0, 1], which RCAS takes as it is.
// The registers and constants are the sharpening pass's (`Config`), as city_detail.hlsl reads them.
cbuffer Params : register(b0) {
    uint2 extent : packoffset(c6.x);
    float amount : packoffset(c6.z);
};
Texture2D<float4> src : register(t0);
RWTexture2D<float4> dst : register(u0);

#if SHARPEN_HDR
#define MOST 65504.0
#else
#define MOST 1.0
#endif
// What a pixel may be raised to, of the brightest of its five taps.
#define CEILING 1.5
// RCAS's limit on the lobe: 1/4 - 1/16.
#define LIMIT 0.1875

// Below 0, above the most and infinite go to the range's ends; what is not a number compares false, and is 0.
float3 sane(float3 c) {
    return float3(c.r > 0.0 ? min(c.r, MOST) : 0.0, c.g > 0.0 ? min(c.g, MOST) : 0.0, c.b > 0.0 ? min(c.b, MOST) : 0.0);
}

float most(float3 c) {
    return max(c.r, max(c.g, c.b));
}

float luma(float3 c) {
    return 0.25 * c.r + 0.5 * c.g + 0.25 * c.b;
}

float3 tap(int2 at) {
    return sane(src.Load(int3(clamp(at, int2(0, 0), int2(extent) - 1), 0)).rgb);
}

#if SHARPEN_HDR
// Light with the brightest tap at 1 into [0, 0.71]: near a square root, which is how the eye spaces it. The three
// channels are scaled together, so a colour keeps its hue.
float3 to_work(float3 c) {
    float m = most(c);
    return c * rsqrt(max(m * (1.0 + m), 1e-30));
}

// And back, held at the ceiling.
float3 from_work(float3 t) {
    float peak = most(t);
    float square = peak * peak;
    return t * (min(square / max(1.0 - square, 1e-4), CEILING) / max(peak, 1e-30));
}
#endif

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) {
        return;
    }
    int2 at = int2(id.xy);
    float4 centre = src.Load(int3(at, 0));
    float3 kept = sane(centre.rgb);
    float3 b = tap(at + int2(0, -1));
    float3 d = tap(at + int2(-1, 0));
    float3 e = kept;
    float3 f = tap(at + int2(1, 0));
    float3 h = tap(at + int2(0, 1));
#if SHARPEN_HDR
    float top = max(max(max(most(b), most(d)), max(most(f), most(h))), most(e));
    float expose = 1.0 / max(top, 1e-30);
    b = to_work(b * expose);
    d = to_work(d * expose);
    e = to_work(e * expose);
    f = to_work(f * expose);
    h = to_work(h * expose);
#endif

    // A pixel that stands out from all four neighbours may be noise: down to half the strength.
    float bl = luma(b), dl = luma(d), el = luma(e), fl = luma(f), hl = luma(h);
    float spread = max(max(max(bl, dl), max(fl, hl)), el) - min(min(min(bl, dl), min(fl, hl)), el);
    float noise = 1.0 - 0.5 * saturate(abs(0.25 * (bl + dl + fl + hl) - el) / max(spread, 1e-5));

    // The strongest lobe that leaves the result in [0, 1], in every channel.
    float3 low = min(min(b, d), min(f, h));
    float3 high = max(max(b, d), max(f, h));
    float3 to_black = min(low, e) / max(4.0 * high, 1e-5);
    float3 to_white = (1.0 - max(high, e)) / min(4.0 * low - 4.0, -1e-5);
    float lobe = max(-LIMIT, min(most(max(-to_black, to_white)), 0.0)) * saturate(amount) * noise;

    // (lobe * (b + d + f + h) + e) / (4 * lobe + 1), by differences: exactly e where the five are alike or the
    // strength is 0.
    precise float3 pull = (b - e) + (d - e) + (f - e) + (h - e);
    precise float3 made = e + pull * (lobe / (4.0 * lobe + 1.0));
    if (all(made == e)) {
        dst[id.xy] = float4(kept, centre.a);
        return;
    }
#if SHARPEN_HDR
    dst[id.xy] = float4(min(from_work(max(made, 0.0)) * top, MOST), centre.a);
#else
    dst[id.xy] = float4(saturate(made), centre.a);
#endif
}
