// df4b2c7798c14c90, mesh: the ground cover's plants that flutter and give way (behind pixel program d9fcb8a4425fc59b): `plants.hlsli`.
// BINDS: e53d0a6f53887455
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo df4b2c7798c14c90.mesh.dxil shaders/native/df4b2c7798c14c90.mesh.hlsl
//
// As a6a6702e5c2a8ba9.mesh.hlsl, whose head says how it stands in for the translated program and what makes it quicker.
#define TOUCHED
#define GUSTS 2
#define TILES 4

#include "plants.hlsli"
