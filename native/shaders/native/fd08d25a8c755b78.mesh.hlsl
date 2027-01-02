// fd08d25a8c755b78, mesh: things hung on bones, with both sets of texture directions: `boned.hlsli`.
// BINDS: 1ba8627acbc9b0ea
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo fd08d25a8c755b78.mesh.dxil shaders/native/fd08d25a8c755b78.mesh.hlsl
#define SECOND_FRAME
#include "boned.hlsli"
