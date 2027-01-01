// What the window shows (src/render/screen.rs): the engine's picture, and its interface over it.
//
//   dxc -T vs_6_6 -E corner -Fo screen_corner.dxil screen.hlsl
//   dxc -T ps_6_6 -E texel -Fo screen_texel.dxil screen.hlsl
//   dxc -T ps_6_6 -E pane -Fo screen_pane.dxil screen.hlsl
//
// The interface has a size of its own, and its colours are multiplied by how much they cover. On a screen in HDR the engine makes its picture for
// that (PQ, BT.2020), but not its interface: that is brought there, its white as bright as `white` says (nits).
cbuffer C : register(b0) {
    uint under, over, what;
    float white;
    float2 size;
    // What the light of the picture is multiplied by; 1: it stays as it is.
    float times;
    // How the interface lies on the picture (`Wanted::places` in src/render/laid.rs): how much of its width it takes, in the middle; how large the
    // radar is, 0: it stays where it is; where the radar's left end is.
    float fit, radar, edge;
    // Where the picture begins on the buffer (src/render/canvas.rs); `size` is how large it is there, and black is around it.
    float2 origin;
    // How many of the picture's texels go into a pixel, across and down. Less than one: the window has more pixels than the picture ([`larger`]).
    float by;
    // How much of the height is black, from above and from below, beside the interface.
    float beside;
    // How much lighter its dark parts get, on an ordinary screen (from Darner's planes.rs, GPL-3.0-or-later).
    float lift;
    // On an ordinary screen: how many nits of a picture made for one in HDR are its white.
    float ordinary;
    // On a screen in HDR, for an interface laid over the picture as light (`IN_LIGHT`): how bright its white is (nits).
    float shines;
    // Darner b71ed85 (GPL-3.0-or-later). Scene only, in the output's colour space.
    float3 tint;
    // The brightest the screen gets, in nits. For RENODX.
    float peak_nits;
    // Where the radar and what belongs to it are in the interface, from and to, as parts of its width (`Wanted::across`).
    float2 across;
    // Congac full SDR/HDR scene color grading (runs strictly under HUD; 0 cost when grade_on == 0).
    float grade_on;
    float brightness, contrast, gamma;
    float shadows, highlights, black_level;
    float saturation, vibrance, tint_g;
    float red_gain, green_gain, blue_gain;
    float clarity, hdr_knee;
    // How much of the contrast between neighbours that a larger window costs comes back, 0 to 1.
    float crisp;
    // As `by`, down: a shape that is right to a hundredth counts as the same. For [`larger`] alone.
    float down;
};
SamplerState stretch : register(s0);

static const uint COVERED = 1, UNDER_IS_PLAIN = 2, OVER_IS_PLAIN = 4, UNDER_IS_BRIGHT = 8, OVER_IS_BRIGHT = 16, IN_LIGHT = 32, RENODX = 64;

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float2(i & 1, i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

float3 pq(float3 nits) {
    float3 p = pow(saturate(nits / 10000.0), 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float3 nits_of(float3 c) {
    float3 p = pow(saturate(c), 1.0 / 78.84375);
    return 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125);
}

float3 widened(float3 l) {
    return float3(
        dot(l, float3(0.6274039, 0.3292830, 0.0433131)),
        dot(l, float3(0.0690973, 0.9195404, 0.0113623)),
        dot(l, float3(0.0163914, 0.0880133, 0.8955953)));
}

float4 brought(float4 c, float white) {
    float covers = saturate(c.a);
    float3 l = pow(saturate(c.rgb / max(covers, 1e-4)), 2.2);
    return float4(pq(widened(l) * white) * covers, covers);
}

// The other way: what is made for a screen in HDR, on an ordinary one. (Windows or the screen refused HDR after the engine was told of it.) What is
// brighter than three quarters of white nears it, in its own colour.
float4 back(float4 c) {
    float covers = saturate(c.a);
    float3 l = nits_of(c.rgb / max(covers, 1e-4)) / ordinary;
    l = max(float3(
        dot(l, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(l, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(l, float3(-0.0181508, -0.1005789, 1.1187297))), 0.0);
    float most = max(l.r, max(l.g, l.b));
    if (most > 0.75)
        l *= (1.0 - 0.25 * exp((0.75 - most) * 4.0)) / most;
    return float4(pow(saturate(l), 1.0 / 2.2) * covers, covers);
}

// The radar and what belongs to it lie below this in the interface.
static const float BELOW = 0.76;

bool in_corner(float2 p) {
    return p.x >= across.x && p.x < across.y && p.y > BELOW;
}

// The interface at a place of the picture (0 to 1).
float4 interface_at(Texture2D<float4> laid, float2 p) {
    float2 own = p;
    if (fit != 1.0)
        own.x = (p.x - (1.0 - fit) * 0.5) / fit;
    float4 c = own.x < 0.0 || own.x > 1.0 ? 0.0 : laid.SampleLevel(stretch, own, 0.0);
    if (radar > 0.0) {
        if (in_corner(own))
            c = 0.0;
        float2 by = 1.0 / float2(fit * radar, radar);
        float2 from = float2(across.x + (p.x - edge - across.x * fit) * by.x, 1.0 - (1.0 - p.y) * by.y);
        if (in_corner(from)) {
            // (Smaller than it was drawn: a texel for each quarter of the pixel.)
            float2 q = 0.25 * by / size;
            float4 r = laid.SampleLevel(stretch, from + q, 0.0) + laid.SampleLevel(stretch, from - q, 0.0)
                + laid.SampleLevel(stretch, from + float2(q.x, -q.y), 0.0) + laid.SampleLevel(stretch, from + float2(-q.x, q.y), 0.0);
            r *= 0.25;
            c = r + c * (1.0 - r.a);
        }
    }
    return c;
}

// What is on the picture under a pixel that takes several of its texels: their mean, each as much as is under the pixel, as light.
float3 mean(Texture2D<float4> picture, float2 p, bool bright) {
    float2 first = (p - 0.5) * by, last = first + by;
    float2 most = size * by - 1.0;
    float3 sum = 0.0;
    float parts = 0.0;
    for (float y = floor(first.y); y < last.y; y++) {
        for (float x = floor(first.x); x < last.x; x++) {
            float2 t = float2(x, y);
            float2 there = min(last, t + 1.0) - max(first, t);
            float part = max(there.x, 0.0) * max(there.y, 0.0);
            float3 c = picture.Load(int3(clamp(t, 0.0, most), 0)).rgb;
            sum += part * (bright ? nits_of(c) : pow(max(c, 0.0), 2.2));
            parts += part;
        }
    }
    sum /= max(parts, 1e-6);
    return bright ? pq(sum) : pow(sum, 1.0 / 2.2);
}

// The picture in a window with more pixels than it has. Windows would mix the four nearest texels, which takes the edge off everything there is in it.
// This finds out how the edge runs that a pixel lies on and takes a kernel (Lanczos', two lobes) that is long along it and narrow across it: AMD's
// FidelityFX Super Resolution 1.0, EASU (ffx_fsr1.h), written anew for one pixel shader. Works on numbers as a screen takes them, so before `back`.
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"),
// to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense,
// and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
// IN THE SOFTWARE.
float luma2(float3 c) {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

// One of the four texels around the place, `w` of it: a above it, b c d in its row, e below.
void leans(inout float2 dir, inout float len, float w, float a, float b, float c, float d, float e) {
    float2 across = float2(d - b, e - a);
    float2 most = float2(max(abs(d - c), abs(c - b)), max(abs(e - c), abs(c - a)));
    float2 l = saturate(abs(across) / max(most, 1e-6));
    dir += across * w;
    len += dot(l * l, 1.0) * w;
}

void takes(inout float3 sum, inout float all, float2 off, float2 dir, float2 len, float lob, float clp, float3 c) {
    float2 v = float2(dot(off, dir), dot(off, float2(-dir.y, dir.x))) * len;
    float d2 = min(dot(v, v), clp);
    float b = 0.4 * d2 - 1.0, a = lob * d2 - 1.0;
    float w = (1.5625 * b * b - 0.5625) * a * a;
    sum += c * w;
    all += w;
}

float3 larger(Texture2D<float4> picture, float2 at) {
    float2 part = float2(by, down);
    float2 pp = at * part - 0.5;
    int2 fp = int2(floor(pp));
    pp -= fp;
    int2 most = int2(size * part + 0.5) - 1;
#define TAKEN(x, y) picture.Load(int3(clamp(fp + int2(x, y), 0, most), 0)).rgb
    float3 b = TAKEN(0, -1), c = TAKEN(1, -1);
    float3 e = TAKEN(-1, 0), f = TAKEN(0, 0), g = TAKEN(1, 0), h = TAKEN(2, 0);
    float3 i = TAKEN(-1, 1), j = TAKEN(0, 1), k = TAKEN(1, 1), l = TAKEN(2, 1);
    float3 n = TAKEN(0, 2), o = TAKEN(1, 2);
#undef TAKEN
    float bl = luma2(b), cl = luma2(c), el = luma2(e), fl = luma2(f), gl = luma2(g), hl = luma2(h);
    float il = luma2(i), jl = luma2(j), kl = luma2(k), ll = luma2(l), nl = luma2(n), ol = luma2(o);
    float2 dir = 0.0;
    float len = 0.0;
    leans(dir, len, (1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    leans(dir, len, pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    leans(dir, len, (1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    leans(dir, len, pp.x * pp.y, gl, jl, kl, ll, ol);
    float r = dot(dir, dir);
    dir = r < 1.0 / 32768.0 ? float2(1.0, 0.0) : dir * rsqrt(r);
    len *= 0.5;
    len *= len;
    float longer = 1.0 / max(abs(dir.x), abs(dir.y));
    float2 len2 = float2(1.0 + (longer - 1.0) * len, 1.0 - 0.5 * len);
    float lob = 0.5 + (0.21 - 0.5) * len, clp = 1.0 / lob;
    float3 sum = 0.0;
    float all = 0.0;
    takes(sum, all, float2(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    takes(sum, all, float2(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    takes(sum, all, float2(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    takes(sum, all, float2(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    takes(sum, all, float2(0.0, 0.0) - pp, dir, len2, lob, clp, f);
    takes(sum, all, float2(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    takes(sum, all, float2(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    takes(sum, all, float2(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    takes(sum, all, float2(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    takes(sum, all, float2(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    takes(sum, all, float2(1.0, 2.0) - pp, dir, len2, lob, clp, o);
    takes(sum, all, float2(0.0, 2.0) - pp, dir, len2, lob, clp, n);
    float3 least4 = min(min(f, g), min(j, k)), most4 = max(max(f, g), max(j, k));
    float3 made = clamp(sum / all, least4, most4);
    if (crisp > 0.0) {
        // (What is finer than the ring of texels around the place, more of it: never beyond the darkest and the brightest there.)
        float3 near = lerp(lerp(f, g, pp.x), lerp(j, k, pp.x), pp.y);
        float3 ring = (lerp(b, c, pp.x) * (1.0 - pp.y) + lerp(n, o, pp.x) * pp.y + lerp(e, i, pp.y) * (1.0 - pp.x) + lerp(h, l, pp.y) * pp.x) * 0.5;
        float3 least = min(least4, min(min(min(b, c), min(e, h)), min(min(i, l), min(n, o))));
        float3 highest = max(most4, max(max(max(b, c), max(e, h)), max(max(i, l), max(n, o))));
        made = clamp(made + crisp * (made - lerp(near, ring, 0.5)), least, highest);
    }
    return made;
}

// The picture's light in the manner of RenoDX: a little toe below middle grey, the highlights rolled off toward the screen's peak in luminance, so
// that their hue stays, and only the very brightest going some way to white. Paper white stays where it is; the interface is laid over it afterwards.
float3 renodx(float3 nits) {
    float pw = max(white, 80.0);
    float3 norm = max(nits, 0.0) / pw;
    float yn = dot(norm, float3(0.2627, 0.6780, 0.0593));
    float peak_ratio = max(peak_nits, pw * 2.0) / pw;
    float y_toe = yn < 0.18 ? 0.18 * pow(max(yn / 0.18, 0.0), 1.04) : yn;
    float y_out = y_toe <= 1.0 ? y_toe : 1.0 + (peak_ratio - 1.0) * (1.0 - exp(-(y_toe - 1.0) / max(peak_ratio - 1.0, 0.25)));
    float3 rgb_lum = norm * (y_out / max(yn, 1e-6));
    float blowout = smoothstep(peak_ratio * 0.7, peak_ratio * 1.15, yn) * 0.15;
    float3 graded = lerp(rgb_lum, y_out.xxx, blowout);
    return pq(clamp(graded, 0.0, peak_ratio) * pw);
}

float4 texel(float4 pixel : SV_Position) : SV_Target {
    float2 at = pixel.xy - origin;
    if (any(at < 0.0) || any(at >= size))
        return float4(0.0, 0.0, 0.0, 1.0);
    Texture2D<float4> picture = ResourceDescriptorHeap[under];
    float4 c = float4(by == 1.0 ? picture.Load(int3(at, 0)).rgb : by < 1.0 ? larger(picture, at) : mean(picture, at, white > 0.0 ? !(what & UNDER_IS_PLAIN) : (what & UNDER_IS_BRIGHT) != 0), 1.0);
    if (what & UNDER_IS_PLAIN)
        c = brought(c, white);
    if (what & UNDER_IS_BRIGHT)
        c = back(c);
    float3 more = times * tint;
    if (any(more != 1.0))
        c.rgb = white > 0.0 ? pq(nits_of(c.rgb) * more) : pow(saturate(pow(max(c.rgb, 0.0), 2.2) * more), 1.0 / 2.2);
    if (lift > 0.0 && !(white > 0.0)) {
        float dark = saturate(1.0 - 2.0 * max(c.r, max(c.g, c.b)));
        c.rgb += lift * dark * dark;
    }
    if ((what & RENODX) != 0 && white > 0.0)
        c.rgb = renodx(nits_of(c.rgb));
    if (grade_on > 0.5) {
        float paper = white > 0.0 ? max(white, 80.0) : 1.0;
        float3 luma_w = white > 0.0 ? float3(0.2627, 0.6780, 0.0593) : float3(0.2126, 0.7152, 0.0722);
        float3 lin = white > 0.0 ? (nits_of(c.rgb) / paper) : pow(max(c.rgb, 0.0), 2.2);
        float3 wb = float3(1.0 + tint_g * 0.08, 1.0 - tint_g * 0.14, 1.0 + tint_g * 0.08);
        float wb_luma = max(dot(wb, luma_w), 0.2);
        lin = max(lin * ((wb / wb_luma) * float3(red_gain, green_gain, blue_gain)), 0.0);
        float y0 = dot(lin, luma_w);
        if (abs(shadows) > 1e-4) {
            float py = pow(saturate(y0), 0.454545);
            float sw = pow(max(1.0 - py, 0.0), 2.2);
            float sh = shadows * 0.32 * sw;
            // A near-black chroma residual must not be multiplied by the shadow lift.
            // Fade from a neutral lift to chroma-preserving gain over the first few stops.
            float keep = smoothstep(0.0, 0.04, y0);
            float3 raised = lin + max(sh, 0.0) * 0.22;
            float3 scaled = lin * max(1.0 + sh / max(y0, 0.04), 0.0);
            lin = lerp(raised, scaled, keep);
        }
        if (abs(highlights) > 1e-4) {
            float hw = white > 0.0 ? smoothstep(0.5, 2.5, y0) : pow(saturate(y0), 2.0);
            lin *= max(1.0 + highlights * 0.35 * hw, 0.1);
        }
        float3 t = pow(max(lin, 0.0), 0.45454545);
        t = max(t + black_level * 0.15 + brightness * 0.30, 0.0);
        t = pow(max(t, 0.0), 1.0 / max(gamma, 0.1));
        t = max((t - 0.46) * contrast + 0.46, 0.0);
        if (clarity > 1e-4) {
            float3 u = saturate(t);
            float3 scurve = u * u * (3.0 - 2.0 * u);
            float3 delta = (scurve - u) * (clarity * 0.45);
            float min_c = min(u.r, min(u.g, u.b));
            float haze = min_c * (1.0 - min_c) * (clarity * 0.10);
            t = max(t + delta - haze, 0.0);
        }
        lin = pow(max(t, 0.0), 2.2);
        float y1 = dot(lin, luma_w);
        lin = max(lerp(y1.xxx, lin, saturation), 0.0);
        if (abs(vibrance) > 1e-4) {
            float mx = max(lin.r, max(lin.g, lin.b));
            float mn = min(lin.r, min(lin.g, lin.b));
            float sat_est = (mx > 1e-4) ? saturate((mx - mn) / mx) : 0.0;
            float vib = 1.0 + vibrance * (1.0 - sat_est) * 0.85;
            float y2 = dot(lin, luma_w);
            lin = max(lerp(y2.xxx, lin, vib), 0.0);
        }
        if (white > 0.0 && hdr_knee > 1e-4) {
            float peak = max(peak_nits / paper, 1.5);
            float knee = lerp(peak * 0.90, peak * 0.55, hdr_knee);
            float mc = max(lin.r, max(lin.g, lin.b));
            if (mc > knee) {
                float over = mc - knee;
                float room = max(peak - knee, 0.05);
                lin *= (knee + room * (over / (over + room))) / mc;
            }
        }
        c.rgb = white > 0.0 ? pq(lin * paper) : pow(saturate(lin), 0.45454545);
    }
    if (what & COVERED) {
        Texture2D<float4> laid = ResourceDescriptorHeap[over];
        // (Two pixels of the black are under the interface's edge.)
        if (abs(at.x / size.x - 0.5) * 2.0 > fit - 4.0 / size.x && min(at.y, size.y - at.y) < beside * size.y)
            c.rgb = 0.0;
        float4 i = interface_at(laid, at / size);
        if (what & IN_LIGHT) {
            // (As the engine lays it over a picture itself: from Tequila's planes.rs. Where there is nothing of it the picture stays to the bit.)
            if (any(i != 0.0))
                c.rgb = pq(widened(pow(saturate(i.rgb), 2.2)) * shines + (1.0 - pow(saturate(i.a), 0.65)) * nits_of(c.rgb));
            return float4(c.rgb, 1.0);
        }
        if (what & OVER_IS_PLAIN)
            i = brought(i, white);
        if (what & OVER_IS_BRIGHT)
            i = back(i);
        c.rgb = c.rgb * (1.0 - i.a) + i.rgb;
    }
    return float4(c.rgb, 1.0);
}

// A panel of ours over it, texel for texel: from where it begins on, row by row, blue in the lowest byte.
//
// This runs for pixels beside the panel as well: they are drawn four at a time, and at its edge some of the four lie outside. Nobody sees what
// comes of them, but they read too, and the card does not know how long the buffer is.
cbuffer P : register(b0) {
    uint2 begins, extent;
    float nits;
};
ByteAddressBuffer sheet : register(t0);

float4 pane(float4 at : SV_Position) : SV_Target {
    uint2 p = min(uint2(at.xy) - begins, extent - 1);
    uint c = sheet.Load(4 * (p.y * extent.x + p.x));
    float4 t = float4(c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24) / 255.0;
    return nits > 0.0 ? brought(t, nits) : t;
}
