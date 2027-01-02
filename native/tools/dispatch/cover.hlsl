cbuffer W : register(b0) { uint first; };
RWByteAddressBuffer bits : register(u0);
RWByteAddressBuffer sum : register(u1);
[RootSignature("RootConstants(num32BitConstants=1,b0),UAV(u0),UAV(u1)")]
[numthreads(1,1,1)] void main(uint3 g : SV_GroupID) {
  uint n = (first & 0x7fffffff) + g.x, was, t;
  if (n < (1u<<27)) bits.InterlockedOr((n>>5)*4, 1u<<(n&31), was); else was = 0;
  sum.InterlockedAdd(0, 1, t);
  if (was >> (n&31) & 1) sum.InterlockedAdd(4, 1, t);
  sum.InterlockedMax(8, n);
}
