// Light in the place of what rays would find (src/render/estimate.rs), while nothing is built for them. From Darner's ambient.rs, mirror.rs and
// light_records.rs (GPL-3.0-or-later), with what its own defaults leave of them.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_<entry>.dxil estimate.hlsl
//   (corner: vs_6_6, mirror: ps_6_6)
#define RS "RootConstants(num32BitConstants=6, b0), DescriptorTable(SRV(t0, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE))," \
           "DescriptorTable(UAV(u0, flags=DESCRIPTORS_VOLATILE)), UAV(u1), UAV(u2), CBV(b1), CBV(b2)"
#define CX 64
#define CY 36
#define CELLS (CX * CY)
#define PX 160
#define PY 90
cbuffer Set : register(b0) {
    // The share of the estimate.
    float level;
    // The most the air scatters, as a multiple of the light around.
    float other;
    // The depth's size.
    uint width; uint height;
    uint count;
    float decode;
};
// The engine's view: its near plane, and half its height at a distance of one.
static const float near = 0.1;
static const float tan_y = 0.45;
// Of the shade in creases, and how far it reaches (metres).
static const float strength = 1.0;
static const float radius = 0.6;
// How much of a frame goes into the slow mean.
static const float follow = 0.04;
Texture2D<float> depth : register(t0);
// Cells: the light they send out (then, at CELLS, the slow mean), from
// CELLS + 1 on where they are.
// From WHERE on, one a cell: the light-weighted sums its place is made of. From
// DEPTHS on, 75 elements a cell: 1/z at 15x15 spots of it, three in an element, as
// `place` saw them in the frame whose light the next keep reads.
#define WHERE (2 * CELLS + 1)
#define DEPTHS (WHERE + CELLS)
// The slow mean of the light before `keep` held the lamps down (and, in w, the luminance of the
// last frame's own mean), then from WHOLE + 1 on that light, one a cell.
#define WHOLE (DEPTHS + 75 * CELLS)
#define ROOM (WHOLE + 1 + CELLS)
RWStructuredBuffer<float4> cells : register(u1);
// The same as constants, for the walks over all of them: the light they send out, and (from 1 on) where they are.
// A walk's threads read the same cell at the same time, which is what a card has constants for.
cbuffer Lit : register(b1) { float4 cell_light[CELLS]; };
cbuffer Placed : register(b2) { float4 cell_place[CELLS + 1]; };
// Three a point: red, green and blue, each a mean and a direction.
RWStructuredBuffer<float4> points : register(u2);
// The same as bytes, for the count of the list at MORE.
RWByteAddressBuffer raw_points : register(u2);
void put(uint at, float4 v) { raw_points.Store4(at * 16, asuint(v)); }
#define POINTS_READY (PX * PY * 3)
// From OTHERS on, three a point three times more: the light at the nearest, at the farthest
// and at a surface between them in the point's tile, where they are not the point's own; from
// OTHER_Z on, one a point: how far its own surface and those three are (0: none).
#define OTHERS (POINTS_READY + 1)
#define OTHER_Z (OTHERS + PX * PY * 9)
// The list of those surfaces, for `gather_more`: how many, then for each where it is and
// where its light goes.
#define MORE (OTHER_Z + PX * PY)
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// The keep's share of the new frame in a cell's light (the rest is the frame before).
static const float KEEP_NEW = 0.5;
// A texel counts for no more than this many times the room's slow mean. The title lights what is
// beside a lamp itself; the lamp's light from the cells, coarse as they are, moved over the ground
// and the trees beside it with the view. What this takes is given back evenly (`evenly`).
static const float LAMP_MOST = 3.0;
// The slow mean's share of a point's light, and the mean falls four times slower than it rises, so a lamp
// leaving the view does not darken the room at once.
static const float MEAN_SHARE = 0.5;

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

// The depth buffer stores near / z. On a plane this is linear in screen
// coordinates. Derive the normal directly from its gradient, keeping the
// small depth differences that disappear when subtracting distant XYZs.
float depth_at(int2 p, int2 size) {
    return max(depth.Load(int3(clamp(p, int2(0, 0), size - 1), 0)), near / 1000.0);
}

float2 eye_ray(int2 p, float2 size) {
    return (float2(p) + 0.5 - size * 0.5) * (float2(2.0, -2.0) * tan_y / size.y);
}

float3 surface_normal(int2 p, int2 size, float centre, float2 ray) {
    float2 prev = float2(depth_at(p - int2(1, 0), size), depth_at(p - int2(0, 1), size));
    float2 next = float2(depth_at(p + int2(1, 0), size), depth_at(p + int2(0, 1), size));
    float2 a = centre - prev, b = next - centre;
    // Use both neighbours on a continuous surface. At a silhouette, prefer
    // the side on the same surface. Avoid the clamped copy at the border.
    float2 slope = abs(a - b) < centre * 0.0005 ? (a + b) * 0.5 : (abs(a) < abs(b) ? a : b);
    slope = p == 0 ? b : (p + 1 >= size ? a : slope);
    float2 grad = slope * float2(1.0, -1.0);
    return normalize(float3(-grad, dot(ray, grad) - centre * (2.0 * tan_y / size.y)));
}

// The light the lamps were held down by, the same everywhere.
float3 evenly() {
    return max(cells[WHOLE].rgb - cells[CELLS].rgb, 0.0);
}

RWTexture2D<float3> radiance : register(u0);
// One group a cell, one thread for each of its 25 places: a thread for the whole cell waited
// for some 900 texels one after the other.
groupshared float3 part_light[25];
groupshared float4 part_place[25];
groupshared float3 part_whole[25];
[RootSignature(RS)]
[numthreads(5, 5, 1)]
void keep(uint3 at : SV_GroupID, uint3 part : SV_GroupThreadID, uint one : SV_GroupIndex) {
    uint w, h;
    radiance.GetDimensions(w, h);
    uint cell = at.y * CX + at.x;
    float4 place_sum = 0;
    float2 spots = float2(CX, CY) * 15.0 / float2(w, h);
    uint x = part.x, y = part.y;
    // Every texel of the place, not one: a lamp of a texel or two, which the
    // frame's jitter moves by part of a texel, stays in the sum. A single
    // sample found it in one frame and missed it in the next, and at night
    // the cell's light, and the light the estimate gives the street around
    // it, jumped by ten times and more (`place_span`).
    uint2 a = (uint2(at.x * 5 + x, at.y * 5 + y) * uint2(w, h)) / uint2(CX * 5, CY * 5);
    uint2 b = max((uint2(at.x * 5 + x + 1, at.y * 5 + y + 1) * uint2(w, h)) / uint2(CX * 5, CY * 5), a + 1);
    float2 first = float2(at.x * 5 + x, at.y * 5 + y) * 3.0;
    uint from = DEPTHS + cell * 75 + (y * 5 + x) * 3;
    float3x3 away = float3x3(cells[from].xyz, cells[from + 1].xyz, cells[from + 2].xyz);
    float3 place = 0, whole = 0;
    // By the last frame's own mean where that is more: a dark picture that turns bright at once
    // is not held down until the slow mean has followed.
    float room = max(dot(cells[CELLS].rgb, LUMA), cells[WHOLE].w);
    float held = cells[CELLS].a > 0.0 ? clamp(LAMP_MOST * room, 1e-3, 20.0) : 20.0;
    for (uint ty = a.y; ty < b.y; ty++) {
        float down = (float(ty) + 0.5) * spots.y - first.y;
        float3 row = down < 1.0 ? away[0] : down < 2.0 ? away[1] : away[2];
        for (uint tx = a.x; tx < b.x; tx++) {
            float3 t = max(radiance[uint2(tx, ty)], 0.0);
            t = any(isnan(t)) || any(isinf(t)) ? 0.0 : t;
            // Lamps and glints count, but not for everything.
            t /= max(1.0, dot(t, LUMA) / 20.0);
            whole += t;
            t /= max(1.0, dot(t, LUMA) / held);
            place += t;
            // Where this light is: by the depth of its own texel and its own frame.
            // Each texel counts by its light, and by 1/z, so that the sky behind a
            // lamp does not pull it away. The small part is for a cell without light.
            float across = (float(tx) + 0.5) * spots.x - first.x;
            float lit = dot(t, LUMA) + 1e-6;
            place_sum += lit * float4(tx, ty, 1.0, across < 1.0 ? row.x : across < 2.0 ? row.y : row.z);
        }
    }
    float own = 1.0 / float((b.x - a.x) * (b.y - a.y));
    float3 sum = 0, whole_sum = 0;
    // A 25-lane group fits in a single wave on common desktop GPUs.
    // If a wave contains all 25 lanes there cannot be another wave.
    // The shared-memory fallback is therefore uniform across the group.
    if (WaveActiveCountBits(true) == 25) {
        sum = WaveActiveSum(place * own);
        whole_sum = WaveActiveSum(whole * own);
        place_sum = WaveActiveSum(place_sum);
        if (one != 0) return;
    } else {
        part_light[one] = place * own;
        part_whole[one] = whole * own;
        part_place[one] = place_sum;
        GroupMemoryBarrierWithGroupSync();
        if (one != 0) return;
        place_sum = 0;
        for (uint i = 0; i < 25; i++) {
            sum += part_light[i];
            whole_sum += part_whole[i];
            place_sum += part_place[i];
        }
    }
    // Keep the centre depth next to the colour. The single group in mean
    // then reads this grid consecutively instead of striding 1200 bytes.
    cells[WHOLE + 1 + cell] = float4(whole_sum / 25.0, cells[DEPTHS + cell * 75 + 37].y);
    // Half of the frame before: a lamp so small that the jitter shows it in one
    // frame's radiance and not in the next still pumps a little otherwise.
    float4 was = cells[at.y * CX + at.x];
    float3 now = sum / 25.0;
    cells[at.y * CX + at.x] = float4(was.a > 0.0 && all(isfinite(was.rgb)) ? lerp(was.rgb, now, KEEP_NEW) : now, 1.0);
    // From the texels' sums to the directions'.
    float2 ndc = (place_sum.xy + 0.5 * place_sum.z) * 2.0 / float2(w, h) - place_sum.z;
    place_sum.xy = float2(ndc.x * tan_y * float(w) / float(h), -ndc.y * tan_y);
    // The place follows at the same rate as the light.
    float4 before = cells[WHERE + cell];
    if (was.a > 0.0 && before.w > 0.0 && all(isfinite(before))) place_sum = lerp(before, place_sum, KEEP_NEW);
    cells[WHERE + cell] = place_sum;
    float3 p = place_sum.xyz / max(place_sum.w, 1e-12);
    cells[CELLS + 1 + cell] = float4(p, p.z * p.z);
}
// One thread a column of the cells: one thread for them all waited for each in turn.
groupshared float3 column[CX];
groupshared float3 column_whole[CX];
groupshared float column_near[CX];
[RootSignature(RS)]
[numthreads(CX, 1, 1)]
void mean(uint one : SV_GroupIndex) {
    float3 sum = 0, whole = 0;
    float close = 0;
    for (uint i = one; i < CELLS; i += CX) {
        sum += cells[i].rgb;
        float4 sample_cell = cells[WHOLE + 1 + i];
        whole += sample_cell.rgb;
        // Centre of each 15x15 tile, stored as inverse metres. A view
        // across open water or sky leaves the extra probe step inactive.
        close += smoothstep(1.0 / 32.0, 1.0 / 12.0, sample_cell.w);
    }
    column_near[one] = close;
    column[one] = sum;
    column_whole[one] = whole;
    GroupMemoryBarrierWithGroupSync();
    if (one != 0) return;
    for (uint c = 1; c < CX; c++) {
        sum += column[c];
        whole += column_whole[c];
        close += column_near[c];
    }
    float enclosed = smoothstep(0.72, 0.94, close / float(CELLS));
    // Release at once when looking outside. A slow decay after a camera
    // cut would darken the first frames of sky reflected by water.
    float history = cells[ROOM].x;
    cells[ROOM] = float4(min(enclosed, lerp(history, enclosed, 0.35)), 0, 0, 0);
    float4 was = cells[CELLS];
    float3 now = sum / CELLS;
    float rate = dot(now, LUMA) < dot(was.rgb, LUMA) ? follow * 0.25 : follow;
    cells[CELLS] = float4(was.a > 0.0 ? lerp(was.rgb, now, rate) : now, 1.0);
    // At the same rate, so that their difference is only what the lamps were held down by.
    cells[WHOLE] = float4(was.a > 0.0 ? lerp(cells[WHOLE].rgb, whole / CELLS, rate) : whole / CELLS, dot(now, LUMA));
}

// One group per cell, three adjacent depths per lane. Keep the original
// 5x5 places, each laid out as three float4 rows for the next keep.
[RootSignature(RS)]
[numthreads(15, 5, 1)]
void place(uint3 at : SV_GroupID, uint lane : SV_GroupIndex) {
    uint cell = at.y * CX + at.x;
    if (cell == 0 && lane == 0) points[MORE] = 0;
    float2 size = float2(width, height);
    uint2 first = uint2(lane / 3 % 5 * 3, lane / 15 * 3 + lane % 3);
    float3 d;
    [unroll]
    for (uint j = 0; j < 3; j++) {
        float2 in_cell = (float2(first.x + j, first.y) + 0.5) / 15.0;
        int2 q = int2((float2(at.xy) + in_cell) * size / float2(CX, CY));
        d[j] = depth.Load(int3(clamp(q, int2(0, 0), int2(size) - 1), 0));
    }
    // The light kept later in this frame uses this frame's own depth.
    cells[DEPTHS + cell * 75 + lane] = float4(max(max(d, 1e-7) / near, 0.001), 0.0);
}

// The sums a place's light is made of.
struct Sums { float3 toward; float whole; float3 light; float3 red, green, blue; };
void add(inout Sums s, float3 p, float r2, float4 c, float3 L) {
    float3 d = c.xyz - p;
    float dd = dot(d, d);
    float w = c.w / (dd + r2);
    float3 weighted_dir = d * (w * rsqrt(dd + 0.25 * r2));
    s.whole += w;
    s.toward += weighted_dir;
    s.light += w * L;
    s.red += weighted_dir * L.r;
    s.green += weighted_dir * L.g;
    s.blue += weighted_dir * L.b;
}
float spread(float3 p) { return 0.25 + 0.0025 * p.z * p.z; }
void put(Sums s, uint at0) {
    float whole = max(s.whole, 1e-6);
    float3 light = s.light / whole;
    float3 toward = s.toward / whole;
    put(at0, float4(s.red / whole - light.r * toward, light.r));
    put(at0 + 1, float4(s.green / whole - light.g * toward, light.g));
    put(at0 + 2, float4(s.blue / whole - light.b * toward, light.b));
}
// The cells' light at a place, put at `at0`. Eight cells a round let the GPU overlap
// memory latency and arithmetic. Keep all 2304 cells in order.
void light_at(float3 p, uint at0) {
    float r2 = spread(p);
    Sums s = (Sums)0;
    [loop]
    for (uint base = 0; base < CELLS; base += 8) {
        [unroll]
        for (uint j = 0; j < 8; j++) add(s, p, r2, cell_place[1 + base + j], cell_light[base + j].rgb);
    }
    put(s, at0);
}
// The same at two places at once: a cell is fetched once for both.
void light_at_two(float3 p, float3 q, uint at_p, uint at_q) {
    float r2 = spread(p), q2 = spread(q);
    Sums s = (Sums)0, t = (Sums)0;
    [loop]
    for (uint base = 0; base < CELLS; base += 8) {
        [unroll]
        for (uint j = 0; j < 8; j++) {
            float4 c = cell_place[1 + base + j];
            float3 L = cell_light[base + j].rgb;
            add(s, p, r2, c, L);
            add(t, q, q2, c, L);
        }
    }
    put(s, at_p);
    put(t, at_q);
}
// One bank per lane. Keep only depth for the second walk of a tile,
// instead of spilling 36 XYZ positions and 18 ratios per thread. Lanes
// use only their own column, so no group barrier is required.
groupshared float tile_z[36 * 32];
int2 tile_texel(uint2 at, uint i, float2 size) {
    float2 in_tile = (float2(i % 6, i / 6) + 0.5) / 6.0;
    return int2((float2(at) + in_tile) * size / float2(PX, PY));
}

// The other surfaces of a point's tile.
void others_at(uint2 at, uint lane, float2 size, float3 p) {
    uint point_at = at.y * PX + at.x;
    // A point shows one surface, its tile may hold more: the bar of a door or a trunk and
    // what is behind. Seen by the point in one frame and missed in the next, a bar took the
    // light of the room behind it, beside the lamps, and flashed as the camera moved. The
    // nearest and the farthest surface of the tile get their light too.
    float3 nearest = p, farthest = p;
    float bend = 0.0;
    for (uint i = 0; i < 36; i++) {
        float3 o = seen(tile_texel(at.xy, i, size), size);
        tile_z[32 * i + lane] = o.z;
        if (o.z < nearest.z) nearest = o;
        if (o.z > farthest.z) farthest = o;
        // 1/z is even across a flat surface however it leans: two spots on opposite sides of
        // the point then make twice the point's. Where they do not, an edge runs through.
        if (i >= 18) {
            float opposite = tile_z[32 * (35 - i) + lane];
            bend = max(bend, abs(p.z / opposite + p.z / o.z - 2.0));
        }
    }
    // With an edge in the tile, a desk close behind a door's bar is a surface of its own too.
    float apart = bend > 0.03 ? 1.02 : 1.1;
    float3 others = float3(nearest.z * apart < p.z ? nearest.z : 0.0, farthest.z > p.z * apart ? farthest.z : 0.0, 0.0);
    // Trunks one behind the other: one between the nearest and the farthest surface took their
    // light wherever no point showed it. Of the surfaces between, the one most apart from the
    // point's own, the nearest and the farthest.
    uint between_index = 0;
    float most_apart = apart;
    // No sample can be far enough from both endpoints of a flat tile.
    [branch]
    if (farthest.z > nearest.z * apart) for (uint j = 0; j < 36; j++) {
        float z = tile_z[32 * j + lane];
        float off = min(max(z, p.z) / min(z, p.z), min(z / nearest.z, farthest.z / z));
        if (off > most_apart) {
            most_apart = off;
            between_index = j;
            others.z = z;
        }
    }
    uint slot;
    if (others.x > 0.0) {
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(nearest), OTHERS + point_at * 3));
    }
    if (others.y > 0.0) {
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(farthest), OTHERS + (PX * PY + point_at) * 3));
    }
    if (others.z > 0.0) {
        float3 between = seen(tile_texel(at.xy, between_index, size), size);
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(between), OTHERS + (2 * PX * PY + point_at) * 3));
    }
    put(OTHER_Z + point_at, float4(p.z, others));
    // The UAV barrier after this dispatch makes the points and flag visible together.
    if (point_at == 0) put(POINTS_READY, float4(1, 0, 0, 0));
}
// Two points a thread, one above the other.
[RootSignature(RS)]
[numthreads(32, 1, 1)]
void gather(uint3 at : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    // The CPU can record a keep ahead of a gather that executes first.
    if (cells[CELLS].a == 0.0) return;
    float2 size = float2(width, height);
    float3 p[2];
    [unroll]
    for (uint i = 0; i < 2; i++) p[i] = seen(int2((float2(at.x, at.y * 2 + i) + 0.5) * size / float2(PX, PY)), size);
    uint first = (at.y * 2 * PX + at.x) * 3;
    light_at_two(p[0], p[1], first, first + PX * 3);
    [loop]
    for (uint j = 0; j < 2; j++) others_at(uint2(at.x, at.y * 2 + j), lane, size, p[j]);
}
// The listed surfaces' light, shared out evenly: done in the gather by the thread that found
// it, one bar made all the threads that run together wait for a second walk over the cells.
[RootSignature(RS)]
[numthreads(32, 1, 1)]
void gather_more(uint3 at : SV_DispatchThreadID) {
    uint count = raw_points.Load(MORE * 16);
    for (uint i = at.x; i < count; i += PX * PY) {
        uint4 one = raw_points.Load4((MORE + 1 + i) * 16);
        light_at(asfloat(one.xyz), one.w);
    }
}

RWTexture3D<float3> scattered : register(u0);
// No more than a multiple of the light around: of the room as the last
// seconds showed it, and of the surface seen in this direction (towards a
// window the air outside may be as bright as the sky is).
[RootSignature(RS)]
[numthreads(8, 8, 2)]
void clear_air(uint3 at : SV_DispatchThreadID) {
    uint w, h, d;
    scattered.GetDimensions(w, h, d);
    if (at.x >= w || at.y >= h || at.z >= d) return;
    float4 room = cells[CELLS];
    if (room.a == 0.0) return;
    uint2 q = min(uint2((float2(at.xy) + 0.5) / float2(w, h) * float2(PX, PY)), uint2(PX - 1, PY - 1));
    uint at0 = (q.y * PX + q.x) * 3;
    float3 seen_there = room.rgb;
    if (points[POINTS_READY].x > 0.0) {
        seen_there = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
    }
    float far = float(at.z) / float(d);
    float cap = other * lerp(dot(room.rgb, LUMA), dot(seen_there, LUMA), far);
    float3 c = scattered[at];
    float has = dot(c, LUMA);
    if (has > cap) scattered[at] = c * (cap / has);
}

RWTexture2D<float3> reflected : register(u0);
// The sky pass is replaced on opaque surfaces and glass. It is unsafe to
// blend with a previous occupant of this UAV, even with zero weight (NaNs).
// Use measured room radiance where a foreground edge exposes the sky or
// the camera has moved away from all four of the gathered surfaces.
float3 clean_radiance(float3 c) {
    return any(isnan(c)) || any(isinf(c)) ? 0.0 : clamp(c, 0.0, 65000.0);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void reflect_light(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float4 room = cells[CELLS];
    float3 fallback = room.a > 0.0 ? clean_radiance(room.rgb) : 0;
    if (room.a == 0.0 || points[POINTS_READY].x == 0.0) {
        reflected[at.xy] = fallback * level;
        return;
    }
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(w, h));
    float centre = depth_at(p, int2(size));
    float2 view = eye_ray(p, size);
    float3 c = float3(view, 1.0) * (near / centre);
    if (c.z >= 999.0) {
        reflected[at.xy] = fallback * level;
        return;
    }
    float3 n = surface_normal(p, int2(size), centre, view);
    float3 v = normalize(float3(view, 1.0));
    float3 ray = v - 2.0 * dot(v, n) * n;
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    float confidence = 0;
    [unroll]
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        uint index = q.y * PX + q.x;
        float4 zs = points[OTHER_Z + index];
        uint at0 = index * 3;
        float off = abs(zs.x - c.z);
        // The gather already found up to three more layers in a tile.
        // Pick a matching surface rather than interpolating across the door edge.
        [unroll]
        for (uint j = 0; j < 3; ++j) {
            float d = abs(zs[j + 1] - c.z);
            if (zs[j + 1] > 0 && d < off) {
                at0 = OTHERS + (j * PX * PY + index) * 3;
                off = d;
            }
        }
        off /= c.z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float bilinear = b.x * b.y;
        float wgt = (bilinear + 1e-3) / (0.02 + off);
        confidence += bilinear * (1 - smoothstep(0.03, 0.30, off));
        sr += wgt * points[at0];
        sg += wgt * points[at0 + 1];
        sb += wgt * points[at0 + 2];
        sum += wgt;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    // Radiance from the first moments: three times the direction's share
    // for an even spread of directions, a little less for a smooth image.
    float3 found = all + 2.0 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / sum;
    found = clamp(found, 0.1 * all, 3.0 * all);
    reflected[at.xy] = lerp(fallback, clean_radiance(found), saturate(confidence) * (1 - MEAN_SHARE)) * level;
}

// When depth is unavailable, reconstruct the ambient term continuously
// across the point grid. Nearest-neighbour reads produced stable square
// patches on transparent surfaces even at native resolution.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void bound_light(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float4 room = cells[CELLS];
    float3 found = room.a > 0 ? clean_radiance(room.rgb) : 0;
    if (room.a > 0 && points[POINTS_READY].x > 0.0) {
        float2 grid = (float2(at.xy) + 0.5) * float2(PX, PY) / float2(w, h) - 0.5;
        int2 base = int2(floor(grid));
        float2 f = frac(grid);
        float3 local = 0;
        [unroll]
        for (int i = 0; i < 4; i++) {
            int2 q = clamp(base + int2(i & 1, i >> 1), 0, int2(PX - 1, PY - 1));
            uint p = (q.y * PX + q.x) * 3;
            float2 b = float2(i & 1 ? f.x : 1 - f.x, i >> 1 ? f.y : 1 - f.y);
            local += b.x * b.y * float3(points[p].w, points[p + 1].w, points[p + 2].w);
        }
        found = lerp(clean_radiance(local), found, 0.2);
    }
    reflected[at.xy] = found * level;
}

RWTexture2D<uint> light : register(u0);
uint pack(float3 c) {
    // RGB9E5. Rounding the peak up by half a mantissa step chooses the
    // shared exponent even at a power-of-two boundary. Adding the bias
    // rounds directly into the low nine bits, including subnormal values.
    c = clamp(c, 0.0, 65408.0);
    float peak = max(max(c.r, c.g), max(c.b, asfloat(0x37800000u)));
    uint bias = (asuint(peak) + 0x07804000u) & 0x7f800000u;
    uint3 m = asuint(c + asfloat(bias)) & 511u;
    return m.x | (m.y << 9) | (m.z << 18) | ((bias << 4) + 0x10000000u);
}
// The probe pass reads a half-float hit distance in metres. Unused slots
// have distance zero. Only a ray ending at the sky sentinel (10000 m)
// can carry outdoor sky into an enclosed view without any geometry hit.
// Apply the shoulder before mip generation, without touching hit history.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void indoor_probe(uint3 at : SV_DispatchThreadID) {
    float enclosed = cells[ROOM].x;
    if (enclosed <= 0.001 || cells[CELLS].a == 0.0) return;
    float hit = depth.Load(int3(at.xy, 0));
    if (hit != 10000.0) return;
    uint raw = light[at.xy];
    float3 c = float3(uint3(raw, raw >> 9, raw >> 18) & 511u) * exp2(float(raw >> 27) - 24.0);
    float3 ambient = clean_radiance(cells[CELLS].rgb);
    float shoulder = max(dot(ambient, LUMA) * 1.5, 0.015);
    float3 bounced = c * (shoulder / (shoulder + dot(c, LUMA))) + ambient * 0.5;
    light[at.xy] = pack(lerp(c, bounced, saturate(level * enclosed)));
}

// How much a surface counts for a texel by how far off in depth it is: a tenth of the way off
// half of what it would by 1 / off, farther off next to nothing. A thin bar beside a lamp took
// some of the light of the room behind it, and changed as it moved among the points.
float at_depth(float z, float at) {
    float off = abs(z - at) / at;
    return 1.0 / ((0.02 + off) * (1.0 + 100.0 * off * off));
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    if (at.x >= width || at.y >= height) return;
    // Preserve the title's light until a keep and gather have executed.
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    int2 p = int2(at.xy);
    float centre = depth_at(p, int2(size));
    float2 view = eye_ray(p, size);
    float3 c = float3(view, 1.0) * (near / centre);
    float3 n = surface_normal(p, int2(size), centre, view);
    // How open it is.
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        // Keep all twelve sample locations. Rotate a fixed spiral once
        // per pixel so constant sine/cosine pairs fold at compile time.
        float sn, cs;
        sincos(noise * 6.2831853, sn, cs);
        float2 axis = float2(cs, sn) * px;
        [unroll]
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963;
            float2 v0 = float2(cos(a), sin(a)) * sqrt((i + 0.5) / N);
            float2 o = v0.x * axis + v0.y * float2(-axis.y, axis.x);
            float2 offset = round(o);
            float z = near / depth_at(p + int2(offset), int2(size));
            float dz = z - c.z;
            // Form the displacement locally to avoid cancellation on flat walls.
            float2 delta = offset * (float2(2.0, -2.0) * tan_y / size.y);
            float3 v = float3(view * dz + delta * z, dz);
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    float3 found;
    // Between the four points around, those at its own depth first; which
    // four is dithered a little.
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float4 zs = points[OTHER_Z + q.y * PX + q.x];
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) * at_depth(zs.x, c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += w * points[at0];
        sg += w * points[at0 + 1];
        sb += w * points[at0 + 2];
        sum += w;
        // The other surfaces of the point's tile, where it has them.
        float3 others = zs.yzw;
        [branch] if (all(others == 0.0)) continue;
        [unroll]
        for (uint j = 0; j < 3; j++) {
            if (others[j] <= 0.0) continue;
            uint at1 = OTHERS + j * PX * PY * 3 + at0;
            w = (b.x * b.y + 1e-3) * at_depth(others[j], c.z);
            sr += w * points[at1];
            sg += w * points[at1 + 1];
            sb += w * points[at1 + 2];
            sum += w;
        }
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    found = all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
    found = clamp(found, 0.2 * all, 2.5 * all);
    found = (lerp(found, cells[CELLS].rgb, MEAN_SHARE) + evenly()) * level * open;
    found = (isnan(found) || isinf(found)) ? 0.0 : max(found, 0.0);
    // Nothing of what the program left: it is the sky's light where it is true, and else blocks of what its memory held.
    light[p] = pack(found);
}

// The same light everywhere, whatever there is.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void neutral(uint3 at : SV_DispatchThreadID) {
    light[at.xy] = pack(float3(1.0, 0.98, 0.94) * level);
}

// Rays that found nothing reflect nothing: what is in the image is of another frame, or of another picture.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void nothing(uint3 at : SV_DispatchThreadID) {
    reflected[at.xy] = 0.0;
}

// The light the engine measures at places of its choosing, by which it lights a phone's screen among others: 56 bytes each, nine
// coefficients of three colours as halves, the first three the mean. The mean is no less than the light around.
RWByteAddressBuffer records : register(u2);
[RootSignature(RS)]
[numthreads(32, 1, 1)]
void measured(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    float3 room = cells[WHOLE].rgb;
    if (cells[CELLS].a == 0.0 || any(isnan(room)) || any(isinf(room))) return;
    // The first coefficient of light that is the same from everywhere: the light over
    // the first harmonic, 1 / (2 * sqrt(pi)).
    float3 least = min(max(room, 0.0) * level * 3.5449077, 65000.0);
    uint2 was = records.Load2(id.x * 56);
    float3 mean = float3(f16tof32(was.x), f16tof32(was.x >> 16), f16tof32(was.y));
    mean = float3(isnan(mean.x) ? 0.0 : mean.x, isnan(mean.y) ? 0.0 : mean.y, isnan(mean.z) ? 0.0 : mean.z);
    uint3 now = f32tof16(max(mean, least));
    records.Store2(id.x * 56, uint2(now.x | now.y << 16, now.z | (was.y & 0xffff0000)));
}

// What a mirror shows is drawn as a view of its own; its surfaces' colours get the light around.
Texture2D<float4> colour : register(t0);
struct Corner {
    float4 at : SV_Position;
    nointerpolation float3 around : AROUND;
};
// The light around, once for the triangle: the mean of one
// point in a hundred with a fifth of the picture's slow mean (as the
// resolve's stand-in mixes them for a texel).
[RootSignature(RS)]
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.at = float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
    float4 room = cells[CELLS];
    if (room.a == 0.0) {
        c.around = 0.0;
        return c;
    }
    float3 mean = room.rgb;
    mean = any(isnan(mean)) || any(isinf(mean)) ? 0.0 : max(mean, 0.0);
    if (points[POINTS_READY].x == 0.0) {
        c.around = mean * level;
        return c;
    }
    float3 sum = 0.0;
    for (uint y = 0; y < 9; y++) for (uint x = 0; x < 16; x++) {
        uint at0 = ((y * 10 + 5) * PX + x * 10 + 5) * 3;
        float3 l = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
        sum += any(isnan(l)) || any(isinf(l)) ? 0.0 : max(l, 0.0);
    }
    c.around = lerp(sum / 144.0, mean, 0.2) * level;
    return c;
}
[RootSignature(RS)]
float4 mirror(Corner at) : SV_Target {
    float3 c = max(colour.Load(int3(int2(at.at.xy), 0)).rgb, 0.0);
    if (decode > 0.0) c = pow(c, 2.2);
    return float4(c * at.around, 0.0);
}
