// Runs crates/tequila-pc/shaders/parts.dxil on a card as src/render/parts.rs does, for counts of groups up to 100 million, and says whether
// every group ran once; then what a dispatch in parts costs. Beside it: parts.dxil, and cover.hlsl as cover.dxil (dxc -T cs_6_6 -E main).
// Build: cl /O2 /EHsc /std:c++17 cover.cpp d3d12.lib dxgi.lib
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <vector>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <iterator>
using Microsoft::WRL::ComPtr; typedef unsigned u32; typedef unsigned long long u64;
#define C(x) do{HRESULT h_=(x);if(FAILED(h_)){printf("fail %s %08x\n",#x,(u32)h_);exit(1);}}while(0)
static std::vector<char> rd(const char*n){std::ifstream f(n,std::ios::binary);return {std::istreambuf_iterator<char>(f),{}};}
ComPtr<ID3D12Device> d;ComPtr<ID3D12CommandQueue> q;ComPtr<ID3D12CommandAllocator> a;ComPtr<ID3D12GraphicsCommandList> l;ComPtr<ID3D12Fence> fe;u64 fv=0;
ComPtr<ID3D12Resource> buf(u64 n,D3D12_HEAP_TYPE t,bool uav=false){D3D12_HEAP_PROPERTIES h{t};D3D12_RESOURCE_DESC r{D3D12_RESOURCE_DIMENSION_BUFFER,0,n,1,1,1,DXGI_FORMAT_UNKNOWN,{1,0},D3D12_TEXTURE_LAYOUT_ROW_MAJOR,uav?D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS:D3D12_RESOURCE_FLAG_NONE};ComPtr<ID3D12Resource> o;
 C(d->CreateCommittedResource(&h,D3D12_HEAP_FLAG_NONE,&r,t==D3D12_HEAP_TYPE_UPLOAD?D3D12_RESOURCE_STATE_GENERIC_READ:t==D3D12_HEAP_TYPE_READBACK?D3D12_RESOURCE_STATE_COPY_DEST:D3D12_RESOURCE_STATE_COMMON,0,IID_PPV_ARGS(&o)));return o;}
void go(){C(l->Close());ID3D12CommandList*x[]={l.Get()};q->ExecuteCommandLists(1,x);C(q->Signal(fe.Get(),++fv));C(fe->SetEventOnCompletion(fv,0));C(d->GetDeviceRemovedReason());C(a->Reset());C(l->Reset(a.Get(),0));}
void bar(ID3D12Resource*r,D3D12_RESOURCE_STATES b,D3D12_RESOURCE_STATES c){D3D12_RESOURCE_BARRIER x{};if(b==c){x.Type=D3D12_RESOURCE_BARRIER_TYPE_UAV;x.UAV.pResource=r;}else{x.Transition={r,D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,b,c};}l->ResourceBarrier(1,&x);}
int main(){ComPtr<IDXGIFactory6> f;C(CreateDXGIFactory2(0,IID_PPV_ARGS(&f)));ComPtr<IDXGIAdapter1> ad;C(f->EnumAdapterByGpuPreference(0,DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,IID_PPV_ARGS(&ad)));DXGI_ADAPTER_DESC1 de;ad->GetDesc1(&de);printf("%ls\n",de.Description);
 C(D3D12CreateDevice(ad.Get(),D3D_FEATURE_LEVEL_12_0,IID_PPV_ARGS(&d)));D3D12_COMMAND_QUEUE_DESC qd{};C(d->CreateCommandQueue(&qd,IID_PPV_ARGS(&q)));C(d->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT,IID_PPV_ARGS(&a)));C(d->CreateCommandList(0,D3D12_COMMAND_LIST_TYPE_DIRECT,a.Get(),0,IID_PPV_ARGS(&l)));C(d->CreateFence(0,D3D12_FENCE_FLAG_NONE,IID_PPV_ARGS(&fe)));
 auto mk=[&](const char*n,ComPtr<ID3D12RootSignature>&rs){auto b=rd(n);C(d->CreateRootSignature(0,b.data(),b.size(),IID_PPV_ARGS(&rs)));D3D12_COMPUTE_PIPELINE_STATE_DESC p{};p.pRootSignature=rs.Get();p.CS={b.data(),b.size()};ComPtr<ID3D12PipelineState> o;C(d->CreateComputePipelineState(&p,IID_PPV_ARGS(&o)));return o;};
 ComPtr<ID3D12RootSignature> r1,r2;auto cut=mk("parts.dxil",r1),cov=mk("cover.dxil",r2);
 D3D12_INDIRECT_ARGUMENT_DESC ar[2]{};ar[0].Type=D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT;ar[0].Constant={0,0,1};ar[1].Type=D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH;D3D12_COMMAND_SIGNATURE_DESC sd{16,2,ar,0};ComPtr<ID3D12CommandSignature> sg;C(d->CreateCommandSignature(&sd,r2.Get(),IID_PPV_ARGS(&sg)));
 const u32 PART=65535,WH=0xffffffffu/PART;auto tab=buf(16ull*WH,D3D12_HEAP_TYPE_UPLOAD);u32*t;tab->Map(0,0,(void**)&t);for(u32 i=0;i<WH;i++){t[i*4]=i*PART;t[i*4+1]=PART;t[i*4+2]=t[i*4+3]=1;}
 auto giv=buf(256,D3D12_HEAP_TYPE_UPLOAD);u32*g;giv->Map(0,0,(void**)&g);auto slot=buf(65536,D3D12_HEAP_TYPE_DEFAULT,true),left=buf(65536,D3D12_HEAP_TYPE_DEFAULT,true),bits=buf(1<<24,D3D12_HEAP_TYPE_DEFAULT,true),sum=buf(65536,D3D12_HEAP_TYPE_DEFAULT,true),back=buf(65536,D3D12_HEAP_TYPE_READBACK);
 auto zero=buf(1<<24,D3D12_HEAP_TYPE_UPLOAD);void*z;zero->Map(0,0,&z);memset(z,0,1<<24);
 const auto U=D3D12_RESOURCE_STATE_UNORDERED_ACCESS,I=D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;const auto CM=D3D12_RESOURCE_STATE_COMMON;
 auto prep=[&]{u32 w[2]={0,0};l->SetComputeRootSignature(r1.Get());l->SetPipelineState(cut.Get());l->SetComputeRootShaderResourceView(0,giv->GetGPUVirtualAddress());l->SetComputeRootUnorderedAccessView(1,slot->GetGPUVirtualAddress());l->SetComputeRootUnorderedAccessView(2,left->GetGPUVirtualAddress());l->SetComputeRoot32BitConstants(3,2,w,0);l->Dispatch(1,1,1);bar(slot.Get(),U,I);l->SetComputeRootSignature(r2.Get());l->SetPipelineState(cov.Get());l->SetComputeRoot32BitConstant(0,0,0);l->SetComputeRootUnorderedAccessView(1,bits->GetGPUVirtualAddress());l->SetComputeRootUnorderedAccessView(2,sum->GetGPUVirtualAddress());};
 u32 cs[]={0,1,65534,65535,65536,131070,131071,393210,393211,1048575,1048576,1048577,2097152,16777217,100000000};int bad=0;
 for(u32 n:cs){g[0]=n;g[1]=g[2]=1;l->CopyBufferRegion(bits.Get(),0,zero.Get(),0,1<<24);l->CopyBufferRegion(sum.Get(),0,zero.Get(),0,64);l->CopyBufferRegion(left.Get(),0,zero.Get(),0,64);bar(bits.Get(),D3D12_RESOURCE_STATE_COPY_DEST,U);bar(sum.Get(),D3D12_RESOURCE_STATE_COPY_DEST,U);bar(left.Get(),D3D12_RESOURCE_STATE_COPY_DEST,U);bar(slot.Get(),CM,U);prep();
  l->ExecuteIndirect(sg.Get(),WH,tab.Get(),0,slot.Get(),0);l->ExecuteIndirect(sg.Get(),7,slot.Get(),16,slot.Get(),4);bar(sum.Get(),U,D3D12_RESOURCE_STATE_COPY_SOURCE);bar(left.Get(),U,D3D12_RESOURCE_STATE_COPY_SOURCE);l->CopyBufferRegion(back.Get(),0,sum.Get(),0,64);l->CopyBufferRegion(back.Get(),64,left.Get(),0,64);go();
  u32*b;back->Map(0,0,(void**)&b);bool ok=b[0]==n&&b[1]==0&&b[2]==(n?n-1:0)&&b[16]==0;bad+=!ok;printf("%10u groups: ran %10u twice %u last %u lost %u %s\n",n,b[0],b[1],b[2],b[16],ok?"ok":"WRONG");back->Unmap(0,0);}
 ComPtr<ID3D12QueryHeap> qh;D3D12_QUERY_HEAP_DESC hd{D3D12_QUERY_HEAP_TYPE_TIMESTAMP,2};C(d->CreateQueryHeap(&hd,IID_PPV_ARGS(&qh)));u64 fr;q->GetTimestampFrequency(&fr);
 for(u32 n:{1000u,70000u})for(int k=0;k<4;k++){double best=1e9,cpu=1e9;for(int rep=0;rep<15;rep++){g[0]=n;g[1]=g[2]=1;bar(slot.Get(),CM,U);prep();l->EndQuery(qh.Get(),D3D12_QUERY_TYPE_TIMESTAMP,0);LARGE_INTEGER A,B,F;QueryPerformanceCounter(&A);
   for(int i=0;i<60;i++){if(k==0){if(n>PART)l->Dispatch(PART,1,1);l->Dispatch(n%PART,1,1);}else{u32 m=k==1?8:k==2?1024:WH;l->ExecuteIndirect(sg.Get(),m,tab.Get(),0,slot.Get(),0);l->ExecuteIndirect(sg.Get(),7,slot.Get(),16,slot.Get(),4);}bar(0,U,U);}
   QueryPerformanceCounter(&B);QueryPerformanceFrequency(&F);l->EndQuery(qh.Get(),D3D12_QUERY_TYPE_TIMESTAMP,1);l->ResolveQueryData(qh.Get(),D3D12_QUERY_TYPE_TIMESTAMP,0,2,back.Get(),0);go();u64*b;back->Map(0,0,(void**)&b);double us=(b[1]-b[0])*1e6/fr/60;back->Unmap(0,0);if(us<best)best=us;double c=(B.QuadPart-A.QuadPart)*1e6/F.QuadPart/60;if(c<cpu)cpu=c;}
  printf("%6u groups, %s: card %.2f us, recording %.2f us a dispatch\n",n,k==0?"plain Dispatch    ":k==1?"up to 8 commands  ":k==2?"up to 1024        ":"up to 65,537      ",best,cpu);}
 return bad;}
