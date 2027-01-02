// What the neural model sees of the engine's picture, and what becomes of its answer (src/render/neural.rs).
//
//   dxc -T cs_6_6 -E main -Fo neural.dxil neural.hlsl
//   dxc -T cs_6_6 -E main -D NR_TILE=1 -Fo neural_tile.dxil neural.hlsl
//   dxc -T cs_6_6 -E main -D NR_FINE=1 -Fo neural_fine.dxil neural.hlsl
//
// The model is shown an 8-bit, display-encoded picture at its working size: the "proxy". The encode pass makes it from the engine's picture: an
// ordinary one as it is (or smaller), an HDR10 one (PQ, BT.2020) brought to linear BT.709 relative to the paper white and pressed into [0, 1) by
// one hue-keeping scalar (x / sqrt(x^2 + 1) on the peak channel: midtones stay nearly as they are, the paper white lands at 0.71, nothing clips).
//
// The resolve pass lays the model's answer on the engine's picture at its own size, per channel, in linear light:
//
//     result = (original + K) * (given + K) / (shown + K) - K
//
// with `shown` what the model was shown and `given` what it gave (both enlarged where it worked smaller). Where the picture is what the model was
// shown, that is the model's own answer; where the picture is finer or brighter, the model's change is carried over as a ratio, which an 8-bit
// step of the proxy cannot blow up. Near black it is the change itself. From Darner's `neural.hlsl` (GPL-3.0-or-later).
//
// Where the model worked smaller, the change of a pixel is the mean of those of the four answers around it, each counted by how near it lies and
// by how much what the model was shown there is like the pixel itself (`g_edges`). Drawn evenly over a silhouette, what was done to a face or a
// roof lay on the sky beside it too, as a seam. Four equal answers, or none like the pixel, come to the even mean.
//
// NR_FINE: where the sizes are no whole number apart (three quarters), the nearest pixels made one pixel of three that the model saw sharp and two of
// them soft, a pattern over all of asphalt and leaves which it took for the picture. A cubic over four by four pixels shows it all of them alike. And its
// change is enlarged by sixteen answers rather than four, still each by how like the pixel it is, so that the fine part of it stays fine.

cbuffer Params : register(b0) {
    uint g_mode;       // 0 encode, 1 resolve
    uint g_hdr;        // the picture is HDR10: PQ over BT.2020
    uint g_first;      // where this pass's four views begin
    uint g_same_size;  // the model works at the picture's size
    uint g_src_w;
    uint g_src_h;
    uint g_work_w;
    uint g_work_h;
    float g_white;     // HDR10: the nits that are 1.0 (paper white)
    float g_max_ratio; // HDR10: the most a pixel's light is raised
    float g_colour;    // resolve: how much of the model's change in colour counts, 0 to 1
    float g_edges;     // resolve at a part of the size: how strictly another surface's answer is left out; 0: evenly
    float g_keep;      // resolve: the most the model makes a pixel lighter, 1 and up; 0: as it likes
    float g_calm;      // resolve: changes smaller than this part of a pixel's light fade; 0: all stay
};

static Texture2D<float4> g_src = ResourceDescriptorHeap[g_first];         // the engine's picture
static Texture2D<float4> g_proxy = ResourceDescriptorHeap[g_first + 1];   // resolve: what the model was shown
static Texture2D<float4> g_model = ResourceDescriptorHeap[g_first + 2];   // resolve: what the model gave
static RWTexture2D<float4> g_dst = ResourceDescriptorHeap[g_first + 3];   // encode: the proxy. resolve: the picture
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
    return srgb_to_linear(c);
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

float4 load_src(int2 at) {
    int2 q = clamp(at, int2(0, 0), int2((int)g_src_w - 1, (int)g_src_h - 1));
    return g_src.Load(int3(q, 0));
}

#ifdef NR_FINE
// Catmull and Rom's, of the distances.
float4 cubic(float4 x) {
    x = abs(x);
    float4 near = (1.5 * x - 2.5) * x * x + 1.0;
    float4 far = ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0;
    return lerp(far * step(x, 2.0), near, step(x, 1.0));
}
#endif

void encode_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    // At the same size the four taps below are all this pixel, and the mean
    // of four equal values is the value, to the bit.
    if (g_same_size != 0) {
        g_dst[tid] = float4(linear_to_srgb(to_proxy(decode(load_src(int2(tid)).rgb))), 1.0);
        return;
    }
    // Taps across the pixel's footprint in the picture, averaged in the
    // proxy's linear light: two each way down to half the size, and as many
    // as it is pixels wide below that. (Four of the sixteen at a quarter of
    // the size left thin things out of one frame and into the next, and the
    // model made them flicker.)
    float2 span = float2((float)g_src_w / (float)g_work_w, (float)g_src_h / (float)g_work_h);
    float2 centre = (float2(tid) + 0.5) * span;
#ifdef NR_FINE
    // (Between one and two pixels each way; beyond, four of them do not cover it, and a whole number of them is even by itself.)
    if (all(span < 1.9)) {
        float2 first = floor(centre - 1.5);
        float4 across = cubic((first.x + 0.5 + float4(0, 1, 2, 3) - centre.x) / span.x);
        float4 down = cubic((first.y + 0.5 + float4(0, 1, 2, 3) - centre.y) / span.y);
        across /= dot(across, 1.0);
        down /= dot(down, 1.0);
        float3 mean = float3(0.0, 0.0, 0.0);
        float3 least = float3(1.0, 1.0, 1.0);
        float3 most = float3(0.0, 0.0, 0.0);
        [unroll] for (int j = 0; j < 4; ++j) {
            [unroll] for (int i = 0; i < 4; ++i) {
                float3 one = to_proxy(decode(load_src(int2(first) + int2(i, j)).rgb));
                mean += across[i] * down[j] * one;
                // (Between the four nearest: a cubic draws a dark line beside a bright edge, which the model would take for one of the picture's.)
                if (i > 0 && i < 3 && j > 0 && j < 3) {
                    least = min(least, one);
                    most = max(most, one);
                }
            }
        }
        g_dst[tid] = float4(linear_to_srgb(clamp(mean, least, most)), 1.0);
        return;
    }
#endif
    int2 taps = clamp(int2(ceil(span - 0.01)), 2, 4);
    float3 sum = float3(0.0, 0.0, 0.0);
    [loop] for (int y = 0; y < taps.y; ++y) {
        [loop] for (int x = 0; x < taps.x; ++x) {
            float2 offset = ((float2(x, y) + 0.5) / float2(taps) - 0.5) * span;
            sum += to_proxy(decode(load_src(int2(floor(centre + offset))).rgb));
        }
    }
    g_dst[tid] = float4(linear_to_srgb(sum / (float)(taps.x * taps.y)), 1.0);
}

// Darner 91a50d0 (GPL-3.0-or-later).
// `now`'s light in the colours of `was`: what the model changed in colour is left out.
float3 in_old_colours(float3 was, float3 now) {
    float light = max(dot(now, LUMA), 0.0);
    // (By the ratio of the light; near black, where that says little, by the difference.)
    static const float FLOOR = 0.002;
    float3 c = max((was + FLOOR) * (light + FLOOR) / (dot(was, LUMA) + FLOOR) - FLOOR, 0.0);
    float most = max(c.r, max(c.g, c.b));
    if (g_hdr == 0 && most > 1.0 && light < 1.0) {
        // More than the screen has of one colour: paler, not darker.
        c = light + (c - light) * (1.0 - light) / (most - light);
    }
    return c;
}

// What the model changed in what it was shown, as a part of it: nought where it changed nothing, to the bit.
float3 change_of(float3 shown, float3 given) {
    float3 was = srgb_to_linear(shown);
    return (srgb_to_linear(given) - was) / (was + K);
}

#ifdef NR_TILE
// Exactly half size, with edges on. Eight output pixels in a row address model pixels -1 through 4
// relative to the group. Cache only the per-model-pixel quantities, never the edge or bilinear weights.
groupshared float3 tile_shown[36];
groupshared float3 tile_change[36];

int2 tile_start(uint2 tid) {
    return int2(tid >> 3) * 4 - 1;
}

void prepare_tile(uint2 tid, uint lane) {
    if (lane < 36) {
        int2 at = tile_start(tid) + int2(lane % 6, lane / 6);
        int3 q = int3(clamp(at, int2(0, 0), int2(g_work_w, g_work_h) - 1), 0);
        float3 shown = g_proxy.Load(q).rgb;
        tile_shown[lane] = shown;
        tile_change[lane] = change_of(shown, g_model.Load(q).rgb);
    }
    // Even lanes below the last row of the picture must participate.
    GroupMemoryBarrierWithGroupSync();
}
#endif

#ifdef NR_FINE
// Eight pixels of the picture lie over no more than eight of the model's; one more in front and two behind are looked at.
static const int SIDE = 12;
groupshared float3 near_shown[SIDE * SIDE];
groupshared float3 near_change[SIDE * SIDE];

int2 near_start(uint2 tid) {
    float2 step = float2((float)g_work_w / (float)g_src_w, (float)g_work_h / (float)g_src_h);
    return int2(floor((float2(tid & ~7u) + 0.5) * step - 0.5)) - 1;
}

void prepare_near(uint2 tid, uint lane) {
    if (g_mode != 0 && g_same_size == 0) {
        // (At a smaller part of the size fewer of them are wanted.)
        int2 over = min(int2(ceil(7.0 * float2((float)g_work_w / (float)g_src_w, (float)g_work_h / (float)g_src_h))) + 5, SIDE);
        int2 start = near_start(tid);
        for (int n = (int)lane; n < over.x * over.y; n += 64) {
            int2 cell = int2(n % over.x, n / over.x);
            int3 q = int3(clamp(start + cell, int2(0, 0), int2(g_work_w, g_work_h) - 1), 0);
            float3 shown = g_proxy.Load(q).rgb;
            near_shown[cell.y * SIDE + cell.x] = shown;
            near_change[cell.y * SIDE + cell.x] = change_of(shown, g_model.Load(q).rgb);
        }
    }
    GroupMemoryBarrierWithGroupSync();
}

// The change for a pixel between sixteen of the model's. `before`: its light.
float3 change_near(uint2 tid, float3 before) {
    float2 at = (float2(tid) + 0.5) * float2((float)g_work_w / (float)g_src_w, (float)g_work_h / (float)g_src_h) - 0.5;
    float2 first = floor(at);
    float2 part = at - first;
    int2 cell = int2(first) - 1 - near_start(tid);
    float4 across = cubic(float4(-1, 0, 1, 2) - part.x);
    float4 down = cubic(float4(-1, 0, 1, 2) - part.y);
    float3 own = linear_to_srgb(to_proxy(before));
    float3 sum = 0.0, even = 0.0;
    float3 least = 1e9, most = -1e9;
    float all_of = 0.0, even_of = 0.0;
    [unroll] for (int j = 0; j < 4; ++j) {
        [unroll] for (int i = 0; i < 4; ++i) {
            int n = (cell.y + j) * SIDE + cell.x + i;
            float3 change = near_change[n];
            float3 apart = near_shown[n] - own;
            float like = 1.0 / (1.0 + g_edges * dot(apart, apart));
            float counts = across[i] * down[j] * like;
            sum += counts * change;
            all_of += counts;
            if (i > 0 && i < 3 && j > 0 && j < 3) {
                float share = (i == 1 ? 1.0 - part.x : part.x) * (j == 1 ? 1.0 - part.y : part.y) * like;
                even += share * change;
                even_of += share;
                least = min(least, change);
                most = max(most, change);
            }
        }
    }
    even /= max(even_of, 1e-6);
    // (At an edge the outer ones, which count against it, can be all that is like the pixel: there the four around it decide.)
    float sure = saturate(all_of / max(even_of, 1e-6) * 2.0 - 1.0);
    float3 room = 0.25 * (most - least);
    return lerp(even, clamp(sum / max(all_of, 1e-6), least - room, most + room), sure);
}
#endif

// The change for a pixel of the picture between four of the model's. `before`: its light.
float3 change_around(uint2 tid, float3 before) {
    int2 last = int2((int)g_work_w - 1, (int)g_work_h - 1);
    float2 at = (float2(tid) + 0.5) * float2((float)g_work_w / (float)g_src_w, (float)g_work_h / (float)g_src_h) - 0.5;
    int2 first = int2(floor(at));
    float2 part = at - float2(first);
    // What the model would have been shown of this pixel alone.
    float3 own = linear_to_srgb(to_proxy(before));
    float3 sum = float3(0.0, 0.0, 0.0);
    float all = 0.0;
    [unroll] for (int i = 0; i < 4; ++i) {
        int2 corner = int2(i & 1, i >> 1);
        float2 share = lerp(1.0 - part, part, float2(corner));
#ifdef NR_TILE
        int2 cell = first + corner - tile_start(tid);
        int index = cell.y * 6 + cell.x;
        float3 shown = tile_shown[index];
        float3 change = tile_change[index];
#else
        int3 q = int3(clamp(first + corner, int2(0, 0), last), 0);
        float3 shown = g_proxy.Load(q).rgb;
        float3 change = change_of(shown, g_model.Load(q).rgb);
#endif
        float3 apart = shown - own;
        // (Never nought together: one of the four has a quarter of the whole at least, and how unlike it is only comes near nought.)
        float counts = share.x * share.y / (1.0 + g_edges * dot(apart, apart));
        sum += counts * change;
        all += counts;
    }
    return sum / max(all, 1e-6);
}

// Small changes, of a few hundredths, are mostly not meant: on cloth and sand in the sun they came out as cloudy patches, and as a light rim beside an
// arm. They fade with their square below `g_calm`, and what is well above it stays as it is. (None stays none.)
float3 calmed(float3 change) {
    float most = max(max(abs(change.x), abs(change.y)), abs(change.z));
    return g_calm > 0.0 ? change * (most * most / (most * most + g_calm * g_calm)) : change;
}

// The model lights a picture anew, and what it takes for a dull place it makes lighter: shadows on sand in the sun came out up to twice as light as the
// engine draws them, greenish, and without their depth. So the gain in light bends towards `g_keep`: a small one stays nearly as it is, a large one
// comes close to that and never over it, and of the change in colour that comes with it as much is held back. What the model makes darker stays. (With
// a floor: near black a ratio says little.)
float3 keep_shadows(float3 was, float3 now) {
    static const float FLOOR = 0.02;
    float gain = (dot(now, LUMA) + FLOOR) / (dot(was, LUMA) + FLOOR);
    if (g_keep < 1.0 || gain <= 1.0) {
        return now;
    }
    float room = max(g_keep - 1.0, 1e-4);
    return was + (now - was) * (room * (1.0 - exp((1.0 - gain) / room)) / (gain - 1.0));
}

void resolve_pass(uint2 tid) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) {
        return;
    }
    float4 source = g_src.Load(int3(tid, 0));
    float3 original = decode(source.rgb);
    float3 before = max(original, 0.0);
    float3 change;
    if (g_same_size != 0) {
        change = change_of(g_proxy.Load(int3(tid, 0)).rgb, g_model.Load(int3(tid, 0)).rgb);
#ifdef NR_FINE
    } else if (g_edges > 0.0) {
        change = change_near(tid, before);
#endif
    } else if (g_edges > 0.0) {
        change = change_around(tid, before);
    } else {
        float2 uv = (float2(tid) + 0.5) / float2(g_src_w, g_src_h);
        change = change_of(g_proxy.SampleLevel(g_linear, uv, 0).rgb, g_model.SampleLevel(g_linear, uv, 0).rgb);
    }
    // (Written so that no change leaves the picture exactly, near black too.)
    float3 result = keep_shadows(before, before + (before + K) * calmed(change));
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
    if (g_colour < 1.0) {
        result = lerp(in_old_colours(before, result), result, g_colour);
    }
    // Colour outside BT.709, which the proxy cannot hold, is kept as it was.
    result += min(original, 0.0);
    // (What the way there and back loses near black, some steps of ten bits in PQ, is not the model's change.)
    float3 lost = source.rgb - encode(original);
    g_dst[tid] = float4(encode(finite_or_zero(result)) + lost, source.a);
}

[numthreads(8, 8, 1)]
#ifdef NR_TILE
void main(uint3 tid : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    prepare_tile(tid.xy, lane);
    resolve_pass(tid.xy);
}
#elif defined(NR_FINE)
void main(uint3 tid : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    prepare_near(tid.xy, lane);
    if (g_mode == 0) {
        encode_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
#else
void main(uint3 tid : SV_DispatchThreadID) {
    if (g_mode == 0) {
        encode_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
#endif
