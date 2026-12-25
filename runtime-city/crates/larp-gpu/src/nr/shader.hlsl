// DLSS 5 neural rendering's own passes (`crate::nr`), compiled on demand
// like the sharpener's (`cs_5_1`).
//
// The model is shown an 8-bit, display-encoded picture at its working size:
// the "proxy". The encode pass makes it from the title's picture: an SDR
// picture as it is (or smaller), an HDR10 picture (PQ, BT.2020) brought to
// linear BT.709 relative to the paper white and pressed into [0, 1) by one
// hue-keeping scalar (x / sqrt(x^2 + 1) on the peak channel: midtones stay
// nearly as they are, the paper white lands at 0.71, nothing clips).
//
// The resolve pass lays the model's answer on the title's picture at its
// own size, per channel, in linear light:
//
//     ratio  = (given + K) / (shown + K)
//     result = original * ratio            where the model brightened
//     result = (original + K) * ratio - K  where it darkened
//
// with `shown` what the model was shown and `given` what it gave (both
// enlarged where it worked smaller). Where the picture is what the model
// was shown, a darkening is the model's own answer; where the picture is finer
// (the model worked smaller) or brighter (an HDR highlight the proxy
// pressed down), the model's change is carried over as a ratio, which an
// 8-bit step of the proxy cannot blow up. A darkening near black is the
// change itself; a brightening is not, which lifted every shadow into a haze.
//
// Between the two, the gain pass (mode 2) turns the model's answer into
// that ratio at the model's size and steadies it: a 3x3 tent over the
// ratio (the model's per-pixel noise at a quarter of the picture's size
// was seen as sparkles on skin and hair), the ratio held to [1/1.5, 1.5],
// and an average with the last frame's ratio. That one is read where the
// title's motion vectors say the surface was, held to what the ratio is
// around the pixel now, and weighed by how alike the picture is there (the
// proxy's display-encoded luma is kept in alpha to tell): a smooth weight,
// for a threshold switched the averaging on and off from frame to frame, and
// in display code, for in linear light a dark scene never reached it and the
// last frame's ratio trailed behind what moved.
//
// None of it goes by a pixel's grain. Ray-traced shadows, reflections and
// bounce light leave the upscaler's picture with some, another each frame, and
// it came through here in three places: the model took one frame's grain for
// structure, the history was refused texel by texel for it, and the enlarging
// picked a texel by it. At a quarter of the size a texel is a square of 4x4
// pixels, so the picture was in squares that flickered wherever rays lit it,
// and clean with the rays off. The proxy is therefore evened out over frames
// (`encode_pass`), the luma the history goes by is that of the surface
// (`smooth_luma`), and a pixel's own luma only tells which side of an edge it
// is on (`enlarged`).
//
// The model's answer need not be to this frame (`g_fresh`). It runs beside
// the title's next frame (`crate::nr`), so what it gave is of the frame
// before: it is read where the motion vectors say the surface was, as the
// last ratio is, and a frame it was not asked about carries the last ratio
// on alone. Where neither knew the surface (it was hidden, or out of the
// picture) the ratio around it is taken from what looks alike there, and
// none where nothing does.
//
// The resolve then lays the steadied ratio on the picture: enlarged by the
// four ratios around a pixel weighed by how near their proxy's luma is to the
// pixel's (a plain bilinear one laid a bright wall's ratio on dark hair in
// front of it, a halo), and with the change of a dark pixel held to
// the ratio's own range (the K below alone took everything under 0.025 to
// black at a ratio of 1/1.5).

cbuffer Params : register(b0) {
    uint g_mode;       // 0 encode, 1 resolve, 2 gain
    uint g_hdr;        // the picture is HDR10: PQ over BT.2020
    uint g_src_srgb;   // the picture's view decodes sRGB itself
    uint g_same_size;  // the model works at the picture's size
    uint g_src_w;
    uint g_src_h;
    uint g_work_w;
    uint g_work_h;
    float g_white;     // HDR10: the nits that are 1.0 (paper white)
    float g_max_ratio; // HDR10: the most a pixel's light is raised
    float g_reset;     // gain: the last frame's ratio is not of this picture
    float g_strength;  // resolve: how much of the change is shown, 0 to 1
    float2 g_move;     // gain: a motion vector's texel to a part of the picture
    float2 g_vectors;  // gain: the part of the motion vector texture in use, in texels (0: none)
    uint g_fresh;      // gain: the model's answer is none (0), to the last frame (1), to this one (2)
    uint3 g_unused;
};

Texture2D<float4> g_src : register(t0);   // the title's picture
Texture2D<float4> g_proxy : register(t1); // gain: what the model was shown. resolve: the steadied ratio
Texture2D<float4> g_model : register(t2); // gain: what the model gave
Texture2D<float4> g_motion : register(t3); // gain: the title's motion vectors, from here to the last frame
Texture2D<float4> g_now : register(t4);   // gain: this frame's proxy
RWTexture2D<float4> g_dst : register(u0); // encode: the proxy. resolve: the picture
SamplerState g_linear : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Where the resolve goes from a change (below) to a ratio (above), in
// linear light with white (SDR) or the paper white (HDR10) at 1.
static const float K = 0.05;

float3 finite_or_zero(float3 v) {
    return float3(isfinite(v.x) ? v.x : 0.0, isfinite(v.y) ? v.y : 0.0, isfinite(v.z) ? v.z : 0.0);
}

float3 srgb_to_linear(float3 v) {
    v = saturate(v);
    return lerp(v / 12.92, pow((v + 0.055) / 1.055, 2.4), step(0.04045, v));
}

float3 linear_to_srgb(float3 v) {
    v = saturate(v);
    return lerp(v * 12.92, 1.055 * pow(max(v, 1e-8), 1.0 / 2.4) - 0.055, step(0.0031308, v));
}

// SMPTE ST 2084.
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;

float3 pq_to_nits(float3 e) {
    float3 p = pow(saturate(e), 1.0 / PQ_M2);
    return 10000.0 * pow(max(p - PQ_C1, 0.0) / max(PQ_C2 - PQ_C3 * p, 1e-6), 1.0 / PQ_M1);
}

float3 nits_to_pq(float3 nits) {
    float3 y = pow(saturate(nits / 10000.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

float3 bt2020_to_bt709(float3 c) {
    return float3(
        dot(c, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(c, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(c, float3(-0.0181508, -0.1005789, 1.1187297)));
}

float3 bt709_to_bt2020(float3 c) {
    return float3(
        dot(c, float3(0.6274040, 0.3292820, 0.0433136)),
        dot(c, float3(0.0690970, 0.9195400, 0.0113612)),
        dot(c, float3(0.0163916, 0.0880132, 0.8955950)));
}

// The picture's value as linear light: SDR in [0, 1], HDR10 in BT.709
// with the paper white at 1 (below zero outside BT.709).
float3 decode(float3 c) {
    if (g_hdr != 0) {
        return finite_or_zero(bt2020_to_bt709(pq_to_nits(c)) / max(g_white, 1.0));
    }
    return g_src_srgb != 0 ? saturate(c) : srgb_to_linear(c);
}

// The inverse of `decode`, in what the picture stores.
float3 encode(float3 lin) {
    if (g_hdr != 0) {
        return nits_to_pq(max(bt709_to_bt2020(lin), 0.0) * max(g_white, 1.0));
    }
    return linear_to_srgb(lin);
}

// Linear light into the proxy's range: one scalar on the peak channel, so
// no hue moves and no channel clips.
float3 to_proxy(float3 lin) {
    lin = max(lin, 0.0);
    if (g_hdr == 0) {
        return saturate(lin);
    }
    float m = max(lin.r, max(lin.g, lin.b));
    return m > 1e-6 ? lin * rsqrt(m * m + 1.0) : lin;
}

float3 proxy_rgb(Texture2D<float4> picture, uint2 tid) {
    if (g_same_size != 0) {
        float3 c = picture.Load(int3(tid, 0)).rgb;
        return (g_hdr == 0 && g_src_srgb == 0) ? saturate(c) : linear_to_srgb(to_proxy(decode(c)));
    }
    // Four taps across the pixel's footprint in the picture, averaged in the
    // proxy's linear light; at the same size all four are the pixel. Each is
    // a bilinear one, between the pixels of its quarter: loads of one pixel
    // took 4 of the 16 a texel stands for at a quarter of the size, and the
    // grain of ray-traced light went into the proxy as detail of its own.
    float2 span = float2((float)g_src_w / (float)g_work_w, (float)g_src_h / (float)g_work_h);
    float2 centre = (float2(tid) + 0.5) * span;
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 offset = float2((i & 1) != 0 ? 0.25 : -0.25, (i & 2) != 0 ? 0.25 : -0.25) * span;
        float2 at = (centre + offset) / float2(g_src_w, g_src_h);
        sum += to_proxy(decode(picture.SampleLevel(g_linear, at, 0).rgb));
    }
    return linear_to_srgb(sum * 0.25);
}

// Where the surface at `uv` was in the last frame, as a part of the picture.
float2 last_place(float2 uv) {
    if (g_vectors.x > 0.0) {
        float2 v = g_motion.Load(int3(int2(uv * g_vectors), 0)).xy * g_move;
        // Invalid motion cannot identify the previous surface.
        if (!all(isfinite(v))) return float2(-1.0, -1.0);
        uv += v;
    }
    return uv;
}

// The history a gain pass reads is the texture `g_src` names in mode 2.
static const float GAIN_MAX = 1.5;
static const float GAIN_KEEP = 0.8;   // the most the last frame's ratio weighs
static const float LUMA_LIKE = 0.06;  // display-encoded luma apart that halves its weight
static const float LUMA_GRAIN = 0.02; // apart by no more than this is grain: the same surface

// What the model made of the picture around `uv`, as a log ratio.
float3 gain_at(float2 uv) {
    float3 shown = srgb_to_linear(g_proxy.SampleLevel(g_linear, uv, 0).rgb);
    float3 given = srgb_to_linear(g_model.SampleLevel(g_linear, uv, 0).rgb);
    return log(clamp(finite_or_zero((given + K) / (shown + K)), 0.05, 20.0));
}

// How alike two display-encoded lumas are, 1 to 0.
float alike(float a, float b) {
    float apart = max(abs(a - b) - LUMA_GRAIN, 0.0) / LUMA_LIKE;
    return 1.0 / (1.0 + apart * apart);
}

// The proxy, evened out over the frames before where the same surface was.
// The upscaler hands on what grain the title's ray-traced light has left,
// and the model, which is shown one frame of three or four, took each
// frame's grain for detail and sharpened it. What moved or was lit anew is
// not alike and stays as this frame has it.
static const float PROXY_KEEP = 0.75;

void encode_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    float3 now = proxy_rgb(g_src, tid);
    [branch] if (g_reset == 0.0 && g_vectors.x > 0.0) {
        float2 at = last_place((float2(tid) + 0.5) / float2(g_work_w, g_work_h));
        if (all(at >= 0.0) && all(at <= 1.0)) {
            float3 last = g_proxy.SampleLevel(g_linear, at, 0).rgb;
            float3 apart = abs(last - now);
            float same = alike(max(apart.r, max(apart.g, apart.b)), 0.0);
            now = lerp(now, last, PROXY_KEEP * same * same);
        }
    }
    g_dst[tid] = float4(now, 1.0);
}

// The proxy's luma around `tid` without its grain: what is near in luma is
// averaged, an edge is not crossed. Ray-traced light leaves grain that is
// another one each frame, and against the bare luma the last ratio was
// refused in places for it: it faded and came back texel by texel, squares
// of the picture that flickered.
float smooth_luma(int2 tid) {
    float centre = dot(g_now.Load(int3(tid, 0)).rgb, LUMA);
    float sum = 0.0;
    float weight = 0.0;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            int2 q = clamp(tid + int2(x, y), int2(0, 0), int2((int)g_work_w - 1, (int)g_work_h - 1));
            float l = dot(g_now.Load(int3(q, 0)).rgb, LUMA);
            float apart = (l - centre) / 0.10;
            float w = 1.0 / (1.0 + apart * apart);
            w *= w * (x == 0 ? 2.0 : 1.0) * (y == 0 ? 2.0 : 1.0);
            sum += l * w;
            weight += w;
        }
    }
    return sum / weight;
}

// The last ratio around `uv` by what looks like `luma` there: none where
// nothing does.
float3 around(float2 uv, float luma, float4 centre) {
    float2 texel = 1.0 / float2(g_work_w, g_work_h);
    float3 sum = float3(0.0, 0.0, 0.0);
    float weight = 0.0;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            // Reuse the exact centre sample from motion reprojection.
            float4 g = (x == 0 && y == 0) ? centre
                : g_src.SampleLevel(g_linear, uv + float2(x, y) * 2.0 * texel, 0);
            if (all(isfinite(g))) {
                float w = alike(g.a, luma);
                w *= w;
                sum += g.rgb * w;
                weight += w;
            }
        }
    }
    return sum / max(weight, 1.0);
}

void gain_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    float2 size = float2(g_work_w, g_work_h);
    float2 uv = (float2(tid) + 0.5) / size;
    float most = log(GAIN_MAX);
    float luma = smooth_luma(int2(tid));
    float2 was_at = last_place(uv);
    float inside = all(was_at >= 0.0) && all(was_at <= 1.0) ? 1.0 : 0.0;
    // Clamping a newly visible strip of road to the old viewport
    // smeared its edge gain across the strip until the next evaluation.
    // A log gain of zero leaves the new surface unchanged.
    if (g_fresh != 2 && (inside == 0.0 || g_reset != 0.0)) {
        g_dst[tid] = float4(0.0, 0.0, 0.0, luma);
        return;
    }
    was_at = saturate(was_at);

    // The last frame's ratio where this surface was.
    float3 was = float3(0.0, 0.0, 0.0);
    float3 nearby = float3(0.0, 0.0, 0.0);
    float known = 0.0;
    if (g_reset == 0.0) {
        float4 last = g_src.SampleLevel(g_linear, was_at, 0);
        if (all(isfinite(last))) {
            was = last.rgb;
            known = inside * alike(last.a, luma);
        }
        // An inline evaluation only needs the one reprojected history sample.
        [branch] if (g_fresh == 1 || (g_fresh == 0 && known < 1.0))
            nearby = around(was_at, luma, last);
    }
    float3 now;
    [branch] if (g_fresh == 0) {
        now = lerp(nearby, was, known);
    } else {
        float2 at = g_fresh == 1 ? was_at : uv;
        float3 sum = float3(0.0, 0.0, 0.0);
        float3 square = float3(0.0, 0.0, 0.0);
        float weight = 0.0;
        // Two texels each way: the model takes the grain for structure and
        // sharpens it, which a tent of one left in blots of 8 to 12 pixels.
        [unroll] for (int y = -2; y <= 2; ++y) {
            [unroll] for (int x = -2; x <= 2; ++x) {
                float w = (3.0 - abs((float)x)) * (3.0 - abs((float)y));
                float3 g = gain_at(at + float2(x, y) / size);
                sum += g * w;
                square += g * g * w;
                weight += w;
            }
        }
        float3 mean = sum / weight;
        float3 spread = sqrt(max(square / weight - mean * mean, 0.0)) + 0.02;
        float3 held = clamp(was, mean - 1.5 * spread, mean + 1.5 * spread);
        now = lerp(mean, held, GAIN_KEEP * known);
        if (g_fresh == 1) {
            float shown = dot(g_proxy.SampleLevel(g_linear, was_at, 0).rgb, LUMA);
            now = lerp(nearby, now, inside * alike(shown, luma));
        }
    }
    g_dst[tid] = float4(clamp(finite_or_zero(now), -most, most), luma);
}

// The ratio for a pixel of the picture whose display-encoded luma is `luma`,
// and the luma of the picture around it.
float4 enlarged(float2 uv, float luma) {
    float2 pos = uv * float2(g_work_w, g_work_h) - 0.5;
    int2 base = int2(floor(pos));
    float2 f = pos - float2(base);
    float4 four[4];
    float least = 1e6;
    [unroll] for (int i = 0; i < 4; ++i) {
        int2 q = clamp(base + int2(i & 1, i >> 1), int2(0, 0), int2((int)g_work_w - 1, (int)g_work_h - 1));
        four[i] = g_proxy.Load(int3(q, 0));
        four[i].a = isfinite(four[i].a) ? four[i].a : 0.0;
        least = min(least, abs(four[i].a - luma));
    }
    // By how much farther each is than the nearest one, not by how far: where
    // the four are alike a grainy pixel is as far from each, and the ratio is
    // the plain bilinear one. By the distance itself every grain picked a
    // texel of its own, and the ratio's texels showed in the picture.
    float4 sum = float4(0.0, 0.0, 0.0, 0.0);
    float weight = 0.0;
    [unroll] for (int k = 0; k < 4; ++k) {
        float apart = max(abs(four[k].a - luma) - least - LUMA_GRAIN, 0.0) / 0.08;
        float w = ((k & 1) != 0 ? f.x : 1.0 - f.x) * ((k >> 1) != 0 ? f.y : 1.0 - f.y);
        w = (w + 0.001) / (1.0 + apart * apart);
        sum += float4(finite_or_zero(four[k].rgb), four[k].a) * w;
        weight += w;
    }
    return sum / max(weight, 1e-6);
}

void resolve_pass(uint2 tid) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) {
        return;
    }
    float4 source = g_src.Load(int3(tid, 0));
    float3 original = decode(source.rgb);
    float3 before = max(original, 0.0);
    float4 there;
    if (g_same_size != 0) {
        there = g_proxy.Load(int3(tid, 0));
        there = float4(finite_or_zero(there.rgb), isfinite(there.a) ? there.a : 0.0);
    } else {
        float2 uv = (float2(tid) + 0.5) / float2(g_src_w, g_src_h);
        // The SDR UNORM input is already display encoded. Avoid a pow
        // round trip for every output pixel, keeping linear and HDR paths.
        float3 proxy = (g_hdr == 0 && g_src_srgb == 0)
            ? saturate(source.rgb) : linear_to_srgb(to_proxy(original));
        there = enlarged(uv, dot(proxy, LUMA));
    }
    float3 ratio = there.rgb * saturate(g_strength);
    if (g_hdr == 0) {
        // What is bright already is not pushed into white: brightening goes
        // from all of it in the midtones to none at the top.
        float bright = max(before.r, max(before.g, before.b));
        ratio = min(ratio, ratio * (1.0 - smoothstep(0.30, 0.85, bright)));
    }
    // Darker by the change, brighter by the ratio alone: the K of the change
    // lifted the deep shadows by a third where the model brightened a room by
    // a thirtieth, a haze over the whole picture.
    //
    // The change is that of the light around the pixel, laid on it as a
    // factor. Taken off each pixel by itself the same amount left a bright
    // grain and put out the dark one beside it: in the shade, where rays
    // leave the most grain, its contrast nearly doubled.
    float3 factor = exp(ratio);
    float around = max(srgb_to_linear(there.aaa).r, 0.002);
    factor += K / around * min(factor - 1.0, 0.0);
    float3 result = before * max(factor, 0.0);
    // No darker than the ratio's floor of the light there was, and no
    // brighter than its ceiling and a step that does not show on black.
    result = clamp(result, before / GAIN_MAX, before * GAIN_MAX + 0.002);
    if (g_hdr != 0) {
        // Brightening is held to `g_max_ratio` of the pixel's light (plus
        // a floor): a highlight in a part the model brightened as a whole.
        float was = dot(before, LUMA);
        float now = dot(max(result, 0.0), LUMA);
        float most = was * g_max_ratio + 0.02;
        if (now > most) {
            result *= most / now;
        }
    }
    // Colour outside BT.709, which the proxy cannot hold, is kept as it was.
    result += min(original, 0.0);
    g_dst[tid] = float4(encode(finite_or_zero(result)), source.a);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (g_mode == 0) {
        encode_pass(tid.xy);
    } else if (g_mode == 2) {
        gain_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
