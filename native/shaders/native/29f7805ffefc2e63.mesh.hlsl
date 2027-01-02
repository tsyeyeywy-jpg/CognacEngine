// 29f7805ffefc2e63, mesh: things hung on up to four bones a vertex: `boned.hlsli`.
// BINDS: 1ba8627acbc9b0ea
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 29f7805ffefc2e63.mesh.dxil shaders/native/29f7805ffefc2e63.mesh.hlsl
#define FOUR_BONES
#include "boned.hlsli"
