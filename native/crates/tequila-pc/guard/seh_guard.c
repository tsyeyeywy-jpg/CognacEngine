// AMD compiler guard, from Tequila's crates/larp-gpu/d3d12ma/seh_guard.c
// (after iceboerg00/larp-amd fdfe2bd via VGLALALA/vodka-rdna bbd26617, GPL-3.0).
// The complete SEH frame stays in C: an exception must never unwind through Rust.
#define COBJMACROS
#include <windows.h>
#include <stdint.h>

// ID3D12Device2::CreatePipelineState is COM vtable slot 47 (after IUnknown[3],
// ID3D12Object[4], ID3D12Device[37], ID3D12Device1[3]). Calling by slot avoids
// requiring newer MinGW d3d12.h headers on Debian Bookworm CI runners.
typedef HRESULT(STDMETHODCALLTYPE *CreatePipelineStateFn)(
    void *This, const void *desc, REFIID iid, void **out);

typedef struct CompilerFault {
    uintptr_t instruction;
    uintptr_t module_base;
    uintptr_t read_address;
} CompilerFault;

// Only the known near-null read of amdxc64 (e.g. of 0x8) qualifies. Writes, execution,
// noncontinuable exceptions and faults anywhere else are left to Windows.
int tequila_compiler_filter(const EXCEPTION_RECORD *record, HMODULE compiler, CompilerFault *fault) {
    MEMORY_BASIC_INFORMATION region;
    if (!compiler || !record || record->ExceptionCode != EXCEPTION_ACCESS_VIOLATION ||
        record->ExceptionFlags != 0 || record->NumberParameters < 2 ||
        record->ExceptionInformation[0] != 0 || record->ExceptionInformation[1] >= 0x10000 ||
        !VirtualQuery(record->ExceptionAddress, &region, sizeof(region)) ||
        region.Type != MEM_IMAGE || region.AllocationBase != (void *)compiler) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    fault->instruction = (uintptr_t)record->ExceptionAddress;
    fault->module_base = (uintptr_t)compiler;
    fault->read_address = record->ExceptionInformation[1];
    return EXCEPTION_EXECUTE_HANDLER;
}

#ifdef _MSC_VER
// The driver may load the DLL lazily inside the first creation, so it is looked for only on a fault.
static int filter(EXCEPTION_POINTERS *ep, CompilerFault *fault) {
    if (ep->ExceptionRecord->ExceptionCode != EXCEPTION_ACCESS_VIOLATION)
        return EXCEPTION_CONTINUE_SEARCH;
    return tequila_compiler_filter(ep->ExceptionRecord, GetModuleHandleW(L"amdxc64.dll"), fault);
}
#endif

// Only the COM call is protected. A fault may leave a partially initialized output.
HRESULT tequila_guarded_pipeline(void *device, const void *desc, REFIID iid, void **out,
                                 CompilerFault *fault) {
    CreatePipelineStateFn create_pso = (CreatePipelineStateFn)(*(void ***)device)[47];
#ifdef _MSC_VER
    __try {
        return create_pso(device, desc, iid, out);
    } __except (filter(GetExceptionInformation(), fault)) {
        *out = NULL;
        return E_FAIL;
    }
#else
    (void)fault;
    return create_pso(device, desc, iid, out);
#endif
}
