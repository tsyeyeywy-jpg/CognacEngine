// Numbers of groups past what D3D12 runs in a row, as commands that run every one of them once (src/render/parts.rs). The idea is from
// Tequila's crates/larp-gpu/src/indirect.rs (GPL-3.0-or-later).
//
//   dxc -T cs_6_6 -E main -Qstrip_reflect -Fo parts.dxil parts.hlsl
//
// A row of n groups is n / 65,535 whole parts, which lie ready in a table of ours that holds as many as 32 bits can name, and one that is
// shorter. So nothing is cut off a row, however long it is.
static const uint PART = 65535;
// Commands a slot has room for, where the table cannot serve: see below.
static const uint ROWS = 7;

struct Command { uint first, x, y, z; };

ByteAddressBuffer given : register(t0);
RWByteAddressBuffer slot : register(u0);
// How many dispatches could not be run whole, and the numbers of the last of them. (Direct3D takes 65,535 in y and in z, and our programs
// are told where a part begins in x alone.)
RWByteAddressBuffer left : register(u1);
cbuffer Words : register(b0) {
    // 1: a group of the card does two of the engine's (parts.rs, PAIRS). An odd one at the end does one too many, of the same tile: such lists
    // have four or eight groups for a tile.
    uint pairs;
    // 1: the program's words are no root constants, so each part is a call of its own (parts.rs, Way::Calls).
    uint calls;
};

[RootSignature("SRV(t0), UAV(u0), UAV(u1), RootConstants(num32BitConstants = 2, b0)")]
[numthreads(1, 1, 1)]
void main() {
    const uint3 all = given.Load3(0);
    // (Without a sum that could pass 32 bits.)
    const uint x = (all.x >> pairs) + (all.x & pairs);
    const uint whole = x / PART, rest = x - whole * PART;
    const bool none = any(all == 0);
    const bool ready = !calls && all.y == 1 && all.z == 1;

    // slot: how many of the table's; how many of its own; two words of nothing; its own.
    uint mine = 0, i;
    if (ready) {
        const Command last = { whole * PART | pairs << 31, rest, 1, 1 };
        slot.Store(16, last);
        mine = rest != 0;
    } else {
        const bool fits = all.y <= PART && all.z <= PART;
        const uint needs = none || !fits ? 0 : whole + (rest != 0);
        mine = min(needs, ROWS);
        for (i = 0; i < ROWS; i++) {
            const Command part = { i * PART | pairs << 31, i < mine ? min(x - i * PART, PART) : 0, i < mine ? all.y : 0, i < mine ? all.z : 0 };
            slot.Store(16 + 16 * i, part);
        }
        if (!none && (!fits || needs > ROWS)) {
            uint before;
            left.InterlockedAdd(0, 1, before);
            left.Store3(4, all);
        }
    }
    slot.Store4(0, uint4(ready ? whole : 0, mine, 0, 0));
}
