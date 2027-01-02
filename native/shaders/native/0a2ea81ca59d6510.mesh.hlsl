// 0a2ea81ca59d6510, mesh: things hung on bones, with one set of texture directions: `boned.hlsli`.
// BINDS: 1ba8627acbc9b0ea
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 0a2ea81ca59d6510.mesh.dxil shaders/native/0a2ea81ca59d6510.mesh.hlsl
#include "boned.hlsli"
