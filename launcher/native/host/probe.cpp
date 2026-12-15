// The hardware probe (probe.h): launcher\cognac\backend\gpu_probe.py in C++20. What this PC can do, asked of Windows
// itself; every source is one real call, nothing is guessed from a model's name:
//
//   dxgi           each adapter's name, ids, memory, driver version and the screens it drives
//   Direct3D 12    a device on each card, what it supports, and the device released at once; nothing is drawn
//   nvml           nvml.dll of the NVIDIA driver, when there is one: architecture, memory bus and clock, PCIe link
//   displays       each screen's mode and refresh rate (user32)
//   drives         the bus of each fixed volume, whether it seeks, its model (IOCTL_STORAGE_QUERY_PROPERTY)
//   power, cpu     a battery, and the processor's instruction sets (kernel32)
//
// The answer has the keys, the types, the order and the values of the Python original, which stays the reference for
// as long as it is there (tests\test_cognac_native_probe.py compares the two). It only reads. A storage driver's
// answer also holds the drive's serial number: that is neither looked at nor printed.
//
// The libraries are loaded by hand and from where the system keeps them: the launcher's window needs none of them, and
// a PC without one of them gets an answer that says so.

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "probe.h"

#include <dxgi.h>
#include <shellapi.h>
#include <winioctl.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <charconv>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <format>
#include <latch>
#include <memory>
#include <thread>
#include <utility>

using Microsoft::WRL::ComPtr;

namespace cognac::probe {

// ------------------------------------------------------------------------------------- what the system's numbers mean

std::string FeatureLevelName(unsigned level) {
    return std::format("{}_{}", level >> 12, (level >> 8) & 0xF);
}

std::string ShaderModelName(unsigned model) {
    return std::format("{}.{}", model >> 4, model & 0xF);
}

std::optional<std::string> RaytracingTierName(unsigned tier) {
    if (tier == 0) return std::nullopt;
    return std::format("{}.{}", tier / 10, tier % 10);
}

std::optional<std::string> MeshShaderTierName(unsigned tier) {
    if (tier == 0) return std::nullopt;
    return std::format("{}", tier / 10);
}

std::optional<std::string> SamplerFeedbackTierName(unsigned tier) {
    if (tier == 0) return std::nullopt;
    return std::format("{}.{}", tier / 100, tier % 100 / 10);
}

std::string DriverVersionText(std::uint64_t version) {
    return std::format("{}.{}.{}.{}", version >> 48, (version >> 32) & 0xFFFF, (version >> 16) & 0xFFFF, version & 0xFFFF);
}

std::string NvidiaDriverText(std::uint64_t version) {
    // The last five digits of the last two numbers: 32.0.15.6614 ends in 5 and 6614, which is driver 566.14.
    const auto build = static_cast<unsigned>(version & 0xFFFF);
    const auto branch = static_cast<unsigned>((version >> 16) & 0xFFFF);
    const unsigned number = build >= 10000 ? build : branch % 10 * 10000 + build;
    return std::format("{}.{:02}", number / 100, number % 100);
}

std::string BusName(unsigned bus) {
    static constexpr std::array<std::string_view, 20> kNames{
        "unknown", "scsi", "atapi", "ata", "1394", "ssa", "fibre", "usb", "raid", "iscsi",
        "sas", "sata", "sd", "mmc", "virtual", "file-virtual", "spaces", "nvme", "scm", "ufs"};
    return bus < kNames.size() ? std::string(kNames[bus]) : std::format("bus-{}", bus);
}

std::string ArchitectureName(unsigned architecture) {
    static constexpr std::array<std::string_view, 9> kNames{"kepler", "maxwell", "pascal", "volta", "turing",
                                                            "ampere", "ada", "hopper", "blackwell"};
    constexpr unsigned kFirst = 2;                      // NVML_DEVICE_ARCH_KEPLER
    if (architecture < kFirst || architecture - kFirst >= kNames.size()) return std::format("arch-{}", architecture);
    return std::string(kNames[architecture - kFirst]);
}

std::string_view MediaKind(std::optional<std::string_view> bus, std::optional<bool> seekPenalty) {
    if (bus == "nvme") return "nvme";
    if (!seekPenalty) return "unknown";
    return *seekPenalty ? "hdd" : "ssd";
}

std::uint64_t Megabytes(std::uint64_t bytes) {
    constexpr std::uint64_t kMegabyte = 1u << 20;
    const std::uint64_t whole = bytes / kMegabyte, rest = bytes % kMegabyte;
    const bool up = rest > kMegabyte / 2 || (rest == kMegabyte / 2 && whole % 2 == 1);
    return whole + (up ? 1 : 0);
}

double Gigabytes(std::uint64_t bytes) {
    // By way of the decimal text, like Python's round(): rounding value * 10 would round twice.
    constexpr double kGigabyte = 1u << 30;
    std::array<char, 32> text{};
    const auto made = std::to_chars(text.data(), text.data() + text.size(), static_cast<double>(bytes) / kGigabyte,
                                    std::chars_format::fixed, 1);
    double rounded = 0;
    std::from_chars(text.data(), made.ptr, rounded);
    return rounded;
}

std::wstring_view Stripped(std::wstring_view text) {
    const auto space = [](wchar_t c) {
        return (c >= 0x09 && c <= 0x0D) || (c >= 0x1C && c <= 0x20) || c == 0x85 || c == 0xA0 || c == 0x1680 ||
               (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000;
    };
    while (!text.empty() && space(text.front())) text.remove_prefix(1);
    while (!text.empty() && space(text.back())) text.remove_suffix(1);
    return text;
}

// ------------------------------------------------------------------------------- what was answered, and the JSON of it

namespace {

// Bytes that should be ASCII; each one that is not becomes U+FFFD.
std::wstring FromAscii(std::span<const std::byte> bytes) {
    std::wstring text;
    text.reserve(bytes.size());
    for (const std::byte byte : bytes) {
        const auto code = std::to_integer<unsigned char>(byte);
        text.push_back(code < 0x80 ? static_cast<wchar_t>(code) : L'\xFFFD');
    }
    return text;
}

// What stands at `offset` of a storage driver's answer, up to its NUL; nothing without an offset, with one beyond the
// answer, or when only white space stands there.
std::optional<std::string> TextAt(std::span<const std::byte> raw, std::size_t offset) {
    if (offset == 0 || offset >= raw.size()) return std::nullopt;
    const auto rest = raw.subspan(offset);
    const auto size = static_cast<std::size_t>(std::ranges::find(rest, std::byte{0}) - rest.begin());
    const std::wstring text = FromAscii(rest.first(size));
    const std::wstring_view stripped = Stripped(text);
    if (stripped.empty()) return std::nullopt;
    return json::Utf8(stripped);
}

struct DeviceFacts {
    std::string bus;
    bool removable;
    std::optional<std::string> model;           // the maker and the product, as far as the drive names them
};

std::optional<DeviceFacts> ParseDevice(std::span<const std::byte> raw) {
    constexpr std::size_t kNeeded = offsetof(STORAGE_DEVICE_DESCRIPTOR, BusType) + sizeof(STORAGE_BUS_TYPE);
    if (raw.size() < kNeeded) return std::nullopt;
    STORAGE_DEVICE_DESCRIPTOR descriptor{};
    std::memcpy(&descriptor, raw.data(), kNeeded);
    const auto vendor = TextAt(raw, descriptor.VendorIdOffset), product = TextAt(raw, descriptor.ProductIdOffset);
    return DeviceFacts{BusName(static_cast<unsigned>(descriptor.BusType)), descriptor.RemovableMedia != FALSE,
                       vendor && product ? *vendor + " " + *product : vendor ? vendor : product};
}

std::optional<bool> ParseSeekPenalty(std::span<const std::byte> raw) {
    constexpr std::size_t kPlace = offsetof(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty);
    if (raw.size() <= kPlace) return std::nullopt;
    return raw[kPlace] != std::byte{0};
}

}  // namespace

json::Object Describe(const D3D12Answers& answers) {
    json::Object caps;
    if (answers.levels) caps.Set("feature_level", FeatureLevelName(answers.levels->MaxSupportedFeatureLevel));
    caps.Set("shader_model", nullptr);
    if (answers.shaderModel) caps.Set("shader_model", ShaderModelName(answers.shaderModel->HighestShaderModel));
    if (answers.options) {
        caps.Set("resource_binding_tier", static_cast<int>(answers.options->ResourceBindingTier));
        caps.Set("resource_heap_tier", static_cast<int>(answers.options->ResourceHeapTier));
    }
    if (answers.options1) {
        caps.Set("wave_ops", answers.options1->WaveOps != FALSE);
        caps.Set("wave_lanes", json::Array{answers.options1->WaveLaneCountMin, answers.options1->WaveLaneCountMax});
        caps.Set("int64_shader_ops", answers.options1->Int64ShaderOps != FALSE);
    }
    if (answers.options5) caps.Set("raytracing_tier", RaytracingTierName(answers.options5->RaytracingTier));
    if (answers.options6) caps.Set("vrs_tier", static_cast<int>(answers.options6->VariableShadingRateTier));
    caps.Set("mesh_shader_tier", nullptr);
    if (answers.options7) {
        caps.Set("mesh_shader_tier", MeshShaderTierName(answers.options7->MeshShaderTier));
        caps.Set("sampler_feedback_tier", SamplerFeedbackTierName(answers.options7->SamplerFeedbackTier));
    }
    if (answers.options12) caps.Set("enhanced_barriers", answers.options12->EnhancedBarriersSupported != FALSE);
    if (answers.options16) caps.Set("gpu_upload_heap", answers.options16->GPUUploadHeapSupported != FALSE);
    if (answers.architecture) caps.Set("uma", answers.architecture->UMA != FALSE);
    return caps;
}

json::Object Describe(const DriveAnswers& answers) {
    const auto gigabytes = [](std::optional<std::uint64_t> bytes) {
        return bytes ? json::Value(Gigabytes(*bytes)) : json::Value();
    };
    const std::optional<DeviceFacts> device = ParseDevice(answers.device);
    const std::optional<bool> seeks = ParseSeekPenalty(answers.seekPenalty);
    json::Object entry{
        {"drive", answers.drive},
        {"bus", device ? json::Value(device->bus) : json::Value()},
        {"model", device ? json::Value(device->model) : json::Value()},
        {"seek_penalty", seeks},
        {"total_gb", gigabytes(answers.total)},
        {"free_gb", gigabytes(answers.free)},
    };
    if (device) entry.Set("removable", device->removable);
    entry.Set("kind", MediaKind(device ? std::optional<std::string_view>(device->bus) : std::nullopt, seeks));
    return entry;
}

json::Object Describe(const SYSTEM_POWER_STATUS& status) {
    constexpr BYTE kUnknown = 255, kNoBattery = 128;
    return {
        {"battery", status.BatteryFlag == kUnknown ? json::Value() : json::Value((status.BatteryFlag & kNoBattery) == 0)},
        {"on_ac", status.ACLineStatus == kUnknown ? json::Value() : json::Value(status.ACLineStatus != 0)},
    };
}

namespace {

// -------------------------------------------------------------------------------------------------- asking the system

constexpr unsigned kMostAdapters = 16, kMostOutputs = 16, kMostDisplays = 32, kMostNvmlCards = 16;
constexpr UINT kNvidia = 0x10DE;                        // the PCI vendor id

struct HandleCloser {
    using pointer = HANDLE;
    void operator()(HANDLE handle) const noexcept { CloseHandle(handle); }
};
using UniqueHandle = std::unique_ptr<void, HandleCloser>;

struct LocalMemory {
    void operator()(void* memory) const noexcept { LocalFree(memory); }
};

// The text of a fixed field of a Windows structure, which has no NUL when it is full.
template <std::size_t Size>
std::wstring_view FieldText(const wchar_t (&field)[Size]) {
    return {field, wcsnlen(field, Size)};
}

// An error of Windows in the words of Python's OSError: "[WinError 126] The specified module could not be found", and
// "[WinError -1073741795] Windows Error 0xc000001d" when Windows has no words for it.
std::string ErrorText(DWORD error) {
    wchar_t* raw = nullptr;
    const DWORD size = FormatMessageW(FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
                                      nullptr, error, 0, reinterpret_cast<wchar_t*>(&raw), 0, nullptr);
    const std::unique_ptr<wchar_t, LocalMemory> owner(raw);
    std::wstring_view text(raw, size);
    while (!text.empty() && (text.back() <= L' ' || text.back() == L'.')) text.remove_suffix(1);
    const std::string words = text.empty() ? std::format("Windows Error 0x{:x}", error) : json::Utf8(text);
    return std::format("[WinError {}] {}", static_cast<std::int32_t>(error), words);
}

template <class Function>
Function* Find(HMODULE library, const char* name) {
    return reinterpret_cast<Function*>(GetProcAddress(library, name));
}

// A function of a system library, or why there is none. A library is never unloaded: a driver behind it may have
// threads of its own, and this process ends with its answer anyway.
template <class Function>
struct SystemFunction {
    SystemFunction(const wchar_t* library, const char* name) {
        const HMODULE module = LoadLibraryExW(library, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        call = module ? Find<Function>(module, name) : nullptr;
        if (!call) error = GetLastError();
    }

    Function* call = nullptr;
    DWORD error = ERROR_SUCCESS;
};

// ------------------------------------------------------------------------------------------------------- Direct3D 12

// One question; nothing when this Direct3D 12 does not know it.
template <class Data>
std::optional<Data> Ask(ID3D12Device& device, D3D12_FEATURE feature, Data data = {}) {
    if (device.CheckFeatureSupport(feature, &data, sizeof(data)) != S_OK) return std::nullopt;
    return data;
}

// The highest shader model. A model newer than the installed Direct3D 12 is refused as a question: the newest one it
// knows gets the answer.
std::optional<D3D12_FEATURE_DATA_SHADER_MODEL> AskShaderModel(ID3D12Device& device) {
    for (const unsigned model : {0x69, 0x68, 0x67, 0x66, 0x65, 0x64, 0x63, 0x62, 0x61, 0x60, 0x51}) {
        const D3D12_FEATURE_DATA_SHADER_MODEL question{static_cast<D3D_SHADER_MODEL>(model)};
        if (const auto answer = Ask(device, D3D12_FEATURE_SHADER_MODEL, question)) return answer;
    }
    return std::nullopt;
}

D3D12Answers AskEverything(ID3D12Device& device) {
    static constexpr std::array kLevels{D3D_FEATURE_LEVEL_12_2, D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_0,
                                        D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
    return {
        .levels = Ask(device, D3D12_FEATURE_FEATURE_LEVELS,
                      D3D12_FEATURE_DATA_FEATURE_LEVELS{static_cast<UINT>(kLevels.size()), kLevels.data(), {}}),
        .shaderModel = AskShaderModel(device),
        .options = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS>(device, D3D12_FEATURE_D3D12_OPTIONS),
        .options1 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS1>(device, D3D12_FEATURE_D3D12_OPTIONS1),
        .options5 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS5>(device, D3D12_FEATURE_D3D12_OPTIONS5),
        .options6 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS6>(device, D3D12_FEATURE_D3D12_OPTIONS6),
        .options7 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS7>(device, D3D12_FEATURE_D3D12_OPTIONS7),
        .options12 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS12>(device, D3D12_FEATURE_D3D12_OPTIONS12),
        .options16 = Ask<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(device, D3D12_FEATURE_D3D12_OPTIONS16),
        .architecture = Ask<D3D12_FEATURE_DATA_ARCHITECTURE1>(device, D3D12_FEATURE_ARCHITECTURE1),
    };
}

// What Direct3D 12 says of one adapter; {"error": ...} when no device can be made on it.
json::Object AskDirect3D12(IDXGIAdapter1& adapter) {
    const SystemFunction<decltype(D3D12CreateDevice)> create(L"d3d12.dll", "D3D12CreateDevice");
    if (!create.call) return {{"error", "d3d12.dll: " + ErrorText(create.error)}};
    ComPtr<ID3D12Device> device;
    const HRESULT result = create.call(&adapter, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&device));
    if (result != S_OK || !device) {
        return {{"error", std::format("D3D12CreateDevice: 0x{:08X}", static_cast<std::uint32_t>(result))}};
    }
    return Describe(AskEverything(*device.Get()));
}

// -------------------------------------------------------------------------------------------------------------- DXGI

// The version of the adapter's user-mode driver, its four numbers in one.
std::optional<std::uint64_t> AskDriverVersion(IDXGIAdapter1& adapter) {
    LARGE_INTEGER version{};
    if (adapter.CheckInterfaceSupport(__uuidof(IDXGIDevice), &version) != S_OK) return std::nullopt;
    return static_cast<std::uint64_t>(version.QuadPart);
}

json::Array AskOutputs(IDXGIAdapter1& adapter) {
    json::Array found;
    for (unsigned index = 0; index < kMostOutputs; ++index) {
        ComPtr<IDXGIOutput> output;
        if (adapter.EnumOutputs(index, &output) != S_OK || !output) break;      // also in a session without a screen
        DXGI_OUTPUT_DESC desc{};
        if (output->GetDesc(&desc) != S_OK) continue;
        found.push_back(json::Object{{"device", json::Utf8(FieldText(desc.DeviceName))},
                                     {"attached", desc.AttachedToDesktop != FALSE}});
    }
    return found;
}

json::Object AskAdapter(unsigned index, IDXGIAdapter1& adapter, const DXGI_ADAPTER_DESC1& desc, Direct3D asked) {
    const bool software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0;
    const std::optional<std::uint64_t> driver = AskDriverVersion(adapter);
    json::Object entry{
        {"index", index},
        {"name", json::Utf8(Stripped(FieldText(desc.Description)))},
        {"vendor_id", desc.VendorId},
        {"device_id", desc.DeviceId},
        {"subsys_id", desc.SubSysId},
        {"revision", desc.Revision},
        {"dedicated_vram_mb", Megabytes(desc.DedicatedVideoMemory)},
        {"shared_memory_mb", Megabytes(desc.SharedSystemMemory)},
        {"software", software},
        {"driver_umd", driver ? json::Value(DriverVersionText(*driver)) : json::Value()},
        {"driver_nvidia", driver && desc.VendorId == kNvidia ? json::Value(NvidiaDriverText(*driver)) : json::Value()},
        {"luid", std::format("{:08X}:{:08X}", desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart)},
        {"outputs", AskOutputs(adapter)},
    };
    if (asked == Direct3D::EveryAdapter || (asked == Direct3D::Cards && !software)) {
        entry.Set("d3d12", AskDirect3D12(adapter));
    }
    return entry;
}

}  // namespace

json::Object Adapters(Direct3D asked) {
    const SystemFunction<decltype(CreateDXGIFactory1)> create(L"dxgi.dll", "CreateDXGIFactory1");
    if (!create.call) return {{"error", "dxgi.dll: " + ErrorText(create.error)}, {"adapters", json::Array{}}};
    ComPtr<IDXGIFactory1> factory;
    const HRESULT result = create.call(IID_PPV_ARGS(&factory));
    if (result != S_OK || !factory) {
        return {{"error", std::format("CreateDXGIFactory1: 0x{:08X}", static_cast<std::uint32_t>(result))},
                {"adapters", json::Array{}}};
    }
    json::Array adapters;
    for (unsigned index = 0; index < kMostAdapters; ++index) {
        ComPtr<IDXGIAdapter1> adapter;
        if (factory->EnumAdapters1(index, &adapter) == DXGI_ERROR_NOT_FOUND || !adapter) break;
        DXGI_ADAPTER_DESC1 desc{};
        if (adapter->GetDesc1(&desc) != S_OK) continue;
        adapters.push_back(AskAdapter(index, *adapter.Get(), desc, asked));
    }
    return {{"adapters", std::move(adapters)}};
}

namespace {

// -------------------------------------------------------------------------------------------------------------- NVML

// The few pieces of NVIDIA's documented C interface (nvml.h) that are used. Every function answers 0 for success and
// writes its answer through its last argument.
using NvmlDevice = struct NvmlDeviceTag*;
constexpr unsigned kNvmlClockMemory = 2;                // NVML_CLOCK_MEM
constexpr std::size_t kNvmlText = 96;                   // NVML_DEVICE_NAME_V2_BUFFER_SIZE

struct NvmlPciInfo {
    char busIdLegacy[16];
    unsigned domain, bus, device, pciDeviceId, pciSubSystemId;
    char busId[32];
};
static_assert(sizeof(NvmlPciInfo) == 68);

struct NvmlMemory {
    unsigned long long total, free, used;
};

// NVML from nvmlInit_v2 to nvmlShutdown.
class Nvml {
public:
    explicit Nvml(HMODULE library) : library_(library) {
        const auto init = Function<int()>("nvmlInit_v2");
        ready_ = init && init() == 0;
    }
    ~Nvml() {
        const auto shutdown = ready_ ? Function<int()>("nvmlShutdown") : nullptr;
        if (shutdown) shutdown();
    }
    Nvml(const Nvml&) = delete;
    Nvml& operator=(const Nvml&) = delete;

    explicit operator bool() const noexcept { return ready_; }

    template <class Signature>
    Signature* Function(const char* name) const {
        return Find<Signature>(library_, name);
    }

    // One answer; nothing when this driver has no such function or the function has no answer for this card.
    template <class Answer, class... Arguments>
    std::optional<Answer> Ask(const char* name, Arguments... arguments) const {
        const auto ask = Function<int(Arguments..., Answer*)>(name);
        Answer answer{};
        if (!ask || ask(arguments..., &answer) != 0) return std::nullopt;
        return answer;
    }

    template <class... Arguments>
    std::optional<std::string> AskText(const char* name, Arguments... arguments) const {
        const auto ask = Function<int(Arguments..., char*, unsigned)>(name);
        std::array<char, kNvmlText> text{};
        if (!ask || ask(arguments..., text.data(), static_cast<unsigned>(text.size())) != 0) return std::nullopt;
        return std::string(text.data(), strnlen(text.data(), text.size()));
    }

private:
    HMODULE library_;
    bool ready_ = false;
};

std::wstring Environment(const wchar_t* name, const wchar_t* otherwise) {
    std::wstring value(MAX_PATH, L'\0');
    for (;;) {
        const DWORD size = GetEnvironmentVariableW(name, value.data(), static_cast<DWORD>(value.size()));
        if (size == 0) return otherwise;
        const bool whole = size < value.size();
        value.resize(size);
        if (whole) return value;
    }
}

// nvml.dll where the driver puts it, by its full path: first as drivers do since 2018, then as they did before.
HMODULE LoadNvml() {
    const std::array places{Environment(L"SystemRoot", L"C:\\Windows") + L"\\System32\\nvml.dll",
                            Environment(L"ProgramFiles", L"C:\\Program Files") + L"\\NVIDIA Corporation\\NVSMI\\nvml.dll"};
    for (const std::wstring& place : places) {
        const HMODULE library = LoadLibraryExW(place.c_str(), nullptr,
                                               LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (library) return library;
    }
    return nullptr;
}

json::Object AskNvmlCard(const Nvml& nvml, unsigned index, NvmlDevice device) {
    json::Object entry{{"index", index}};
    if (const auto name = nvml.AskText("nvmlDeviceGetName", device)) entry.Set("name", *name);
    if (const auto architecture = nvml.Ask<unsigned>("nvmlDeviceGetArchitecture", device)) {
        entry.Set("architecture", ArchitectureName(*architecture));
    }
    int major = 0, minor = 0;
    const auto capability = nvml.Function<int(NvmlDevice, int*, int*)>("nvmlDeviceGetCudaComputeCapability");
    if (capability && capability(device, &major, &minor) == 0) {
        entry.Set("compute_capability", std::format("{}.{}", major, minor));
    }
    if (const auto bits = nvml.Ask<unsigned>("nvmlDeviceGetMemoryBusWidth", device)) entry.Set("memory_bus_bits", *bits);
    if (const auto clock = nvml.Ask<unsigned>("nvmlDeviceGetMaxClockInfo", device, kNvmlClockMemory)) {
        entry.Set("memory_clock_max_mhz", *clock);
    }
    if (const auto pci = nvml.Ask<NvmlPciInfo>("nvmlDeviceGetPciInfo_v3", device)) {
        entry.Set("pci_device_id", pci->pciDeviceId);
    }
    if (const auto memory = nvml.Ask<NvmlMemory>("nvmlDeviceGetMemoryInfo", device)) {
        entry.Set("memory_total_mb", Megabytes(memory->total));
    }
    if (const auto link = nvml.Ask<unsigned>("nvmlDeviceGetMaxPcieLinkGeneration", device)) entry.Set("pcie_gen_max", *link);
    if (const auto lanes = nvml.Ask<unsigned>("nvmlDeviceGetMaxPcieLinkWidth", device)) entry.Set("pcie_width_max", *lanes);
    return entry;
}

// NVML's account of each NVIDIA card; {"error": ...} without the driver's nvml.dll. The page has these three errors
// in its dictionary (launcher\cognac\i18n\ru.json): their words are part of the answer.
json::Object AskNvml() {
    const HMODULE library = LoadNvml();
    if (!library) return {{"error", "nvml.dll not found (no NVIDIA driver)"}, {"devices", json::Array{}}};
    const Nvml nvml(library);
    if (!nvml) return {{"error", "nvmlInit failed"}, {"devices", json::Array{}}};
    json::Value driver;
    if (const auto version = nvml.AskText("nvmlSystemGetDriverVersion")) {
        driver = json::Utf8(FromAscii(std::as_bytes(std::span(*version))));
    }
    const auto count = nvml.Ask<unsigned>("nvmlDeviceGetCount_v2");
    if (!count) return {{"error", "nvmlDeviceGetCount failed"}, {"devices", json::Array{}}, {"driver", driver}};
    json::Array devices;
    for (unsigned index = 0; index < std::min(*count, kMostNvmlCards); ++index) {
        const auto device = nvml.Ask<NvmlDevice>("nvmlDeviceGetHandleByIndex_v2", index);
        if (device) devices.push_back(AskNvmlCard(nvml, index, *device));
    }
    return {{"devices", std::move(devices)}, {"driver", driver}};
}

// --------------------------------------------------------------------------------- screens, drives, power, processor

json::Array AskDisplays() {
    json::Array found;
    for (unsigned index = 0; index < kMostDisplays; ++index) {
        DISPLAY_DEVICEW device{};
        device.cb = sizeof(device);
        if (!EnumDisplayDevicesW(nullptr, index, &device, 0)) break;
        if (!(device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)) continue;
        DEVMODEW mode{};
        mode.dmSize = sizeof(mode);
        if (!EnumDisplaySettingsW(device.DeviceName, ENUM_CURRENT_SETTINGS, &mode)) continue;
        DISPLAY_DEVICEW monitor{};
        monitor.cb = sizeof(monitor);
        std::wstring_view name;
        if (EnumDisplayDevicesW(device.DeviceName, 0, &monitor, 0)) name = Stripped(FieldText(monitor.DeviceString));
        found.push_back(json::Object{
            {"device", json::Utf8(FieldText(device.DeviceName))},
            {"adapter", json::Utf8(Stripped(FieldText(device.DeviceString)))},
            {"monitor", name.empty() ? json::Value() : json::Value(json::Utf8(name))},
            {"width", mode.dmPelsWidth},
            {"height", mode.dmPelsHeight},
            {"refresh_hz", mode.dmDisplayFrequency},
            {"bits", mode.dmBitsPerPel},
            {"primary", (device.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0},
        });
    }
    return found;
}

// The storage driver's answer to one standard query; empty when it has none.
std::vector<std::byte> QueryProperty(HANDLE volume, STORAGE_PROPERTY_ID property, DWORD room) {
    STORAGE_PROPERTY_QUERY query{property, PropertyStandardQuery, {}};
    std::vector<std::byte> answer(room);
    DWORD size = 0;
    if (!DeviceIoControl(volume, IOCTL_STORAGE_QUERY_PROPERTY, &query, sizeof(query), answer.data(), room, &size, nullptr)) {
        return {};
    }
    answer.resize(std::min(size, room));
    return answer;
}

json::Array AskDrives() {
    json::Array found;
    const DWORD present = GetLogicalDrives();           // one bit for each letter
    for (unsigned place = 0; place < 26; ++place) {
        if (!(present & (1u << place))) continue;
        const std::wstring drive{static_cast<wchar_t>(L'A' + place), L':'};
        const std::wstring root = drive + L'\\';
        if (GetDriveTypeW(root.c_str()) != DRIVE_FIXED) continue;
        DriveAnswers answers{.drive = json::Utf8(drive)};
        ULARGE_INTEGER total{}, free{};
        if (GetDiskFreeSpaceExW(root.c_str(), nullptr, &total, &free)) {
            answers.total = total.QuadPart;
            answers.free = free.QuadPart;
        }
        // Opened for no access at all: that is enough for the two queries, and needs no administrator.
        const HANDLE opened = CreateFileW((L"\\\\.\\" + drive).c_str(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                                          OPEN_EXISTING, 0, nullptr);
        if (const UniqueHandle volume(opened == INVALID_HANDLE_VALUE ? nullptr : opened); volume) {
            answers.device = QueryProperty(volume.get(), StorageDeviceProperty, 1024);
            answers.seekPenalty = QueryProperty(volume.get(), StorageDeviceSeekPenaltyProperty, 64);
        }
        found.push_back(Describe(answers));
    }
    return found;
}

json::Object AskPower() {
    SYSTEM_POWER_STATUS status{};
    if (!GetSystemPowerStatus(&status)) return {{"battery", nullptr}};
    return Describe(status);
}

json::Object AskProcessor() {
    return {
        {"sse4_2", IsProcessorFeaturePresent(PF_SSE4_2_INSTRUCTIONS_AVAILABLE) != FALSE},
        {"avx", IsProcessorFeaturePresent(PF_AVX_INSTRUCTIONS_AVAILABLE) != FALSE},
        {"avx2", IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE) != FALSE},
        {"avx512f", IsProcessorFeaturePresent(PF_AVX512F_INSTRUCTIONS_AVAILABLE) != FALSE},
    };
}

// ----------------------------------------------------------------------------------------------------- the whole answer

// Keeps what a library that is not ours did wrong, and ends its part. As in Python's ctypes a breakpoint does not:
// that is how a debugger gets in.
int Examine(const EXCEPTION_RECORD& record, EXCEPTION_RECORD& fault) noexcept {
    fault = record;
    return record.ExceptionCode == EXCEPTION_BREAKPOINT ? EXCEPTION_CONTINUE_SEARCH : EXCEPTION_EXECUTE_HANDLER;
}

// False when `work` ended in a fault. Nothing it held is given back then, because a fault passes the functions on its
// way without running their destructors (/EHsc). That suits this process: a driver that has just crashed is not called
// once more, and the end comes soon. A function of its own: no object with a destructor may stand beside __try.
bool Survives(void (*work)(void*), void* context, EXCEPTION_RECORD& fault) noexcept {
    __try {
        work(context);
        return true;
    } __except (Examine(*GetExceptionInformation()->ExceptionRecord, fault)) {
        return false;
    }
}

// In the words of Python's ctypes: the launcher's System page shows them as they are.
std::string FaultText(const EXCEPTION_RECORD& fault) {
    switch (fault.ExceptionCode) {
    case EXCEPTION_ACCESS_VIOLATION:
        return std::format("OSError: exception: access violation {} 0x{:016X}",
                           fault.ExceptionInformation[0] == 0 ? "reading" : "writing", fault.ExceptionInformation[1]);
    case EXCEPTION_INT_DIVIDE_BY_ZERO: return "OSError: exception: integer divide by zero";
    case EXCEPTION_PRIV_INSTRUCTION: return "OSError: exception: privileged instruction";
    case EXCEPTION_STACK_OVERFLOW: return "OSError: exception: stack overflow";
    default: return "OSError: " + ErrorText(fault.ExceptionCode);
    }
}

// Seconds since 1970, as Python's time.time().
double UnixTime() {
    FILETIME now{};
    GetSystemTimePreciseAsFileTime(&now);
    const std::uint64_t since1601 = (std::uint64_t{now.dwHighDateTime} << 32) | now.dwLowDateTime;     // in 100 ns
    return static_cast<double>(since1601 - 116'444'736'000'000'000) / 1e7;
}

json::Object Probe(Direct3D asked) {
    const std::array<std::pair<std::string_view, std::function<json::Value()>>, 6> parts{{
        {"dxgi", [asked] { return Adapters(asked); }},
        {"nvml", AskNvml},
        {"displays", AskDisplays},
        {"drives", AskDrives},
        {"power", AskPower},
        {"cpu_features", AskProcessor},
    }};
    json::Object errors;
    json::Object answer{{"probe_version", kVersion}, {"read_at", UnixTime()}, {"errors", errors}};
    for (const auto& [name, read] : parts) {
        Part part = Guarded(read);
        answer.Set(name, std::move(part.value));
        if (part.error) errors.Set(name, *part.error);
    }
    return answer.Set("errors", errors);                // in its place, the third
}

// ------------------------------------------------------------------------------------------------------- the process

constexpr auto kLongest = std::chrono::seconds(30);     // backend\hardware.py waits 25 s and then ends it itself
constexpr UINT kTimedOut = WAIT_TIMEOUT;                // 258

// Ends the process after `limit`, whatever it is doing then: a driver that hangs must not leave it behind when the
// launcher that would have ended it is gone.
void LimitTime(std::chrono::milliseconds limit) {
    static std::latch running{1};       // static: the thread may still be in count_down when this function is left
    std::thread([limit] {
        running.count_down();
        std::this_thread::sleep_for(limit);
        TerminateProcess(GetCurrentProcess(), kTimedOut);
    }).detach();
    running.wait();         // a library that hangs while it is loaded would keep a new thread from starting
}

// The bytes as they are, with no code page and no line ending added; false when nobody reads them.
bool Print(std::string_view text) {
    const HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == nullptr || out == INVALID_HANDLE_VALUE) return false;
    while (!text.empty()) {
        DWORD written = 0;
        const auto size = static_cast<DWORD>(std::min<std::size_t>(text.size(), 1 << 16));
        if (!WriteFile(out, text.data(), size, &written, nullptr) || written == 0) return false;
        text.remove_prefix(written);
    }
    return true;
}

// The answer is out: the process ends without the last word an ordinary exit gives every library in it. A driver that
// hangs or crashes when it is unloaded must not make a failure of a complete answer.
[[noreturn]] void End(int code) {
    TerminateProcess(GetCurrentProcess(), static_cast<UINT>(code));
    std::_Exit(code);
}

}  // namespace

Part Guarded(const std::function<json::Value()>& read) {
    struct Work {
        const std::function<json::Value()>& read;
        Part part;
    } work{read, {}};
    EXCEPTION_RECORD fault{};
    const auto run = [](void* context) {
        Work& mine = *static_cast<Work*>(context);
        try {
            mine.part.value = mine.read();
        } catch (const std::exception& err) {
            mine.part.error = std::format("C++ exception: {}", err.what());
        } catch (...) {
            mine.part.error = "C++ exception";
        }
    };
    if (Survives(run, &work, fault)) return std::move(work.part);
    return {nullptr, FaultText(fault)};
}

void RunIfAsked() {
    int count = 0;
    const std::unique_ptr<LPWSTR[], LocalMemory> words(CommandLineToArgvW(GetCommandLineW(), &count));
    if (!words || count < 2) return;
    const std::wstring_view asked = words[1];
    const auto has = [&](std::wstring_view option) {
        return std::any_of(words.get() + 2, words.get() + count, [option](const wchar_t* word) { return option == word; });
    };
    if (asked != L"--probe" && asked != L"--probe-selftest") return;

    // No message box of Windows, for a drive that is not ready, a damaged library or a crash: nobody is there to close it.
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    if (asked == L"--probe") {
        LimitTime(kLongest);
        const bool printed = Print(json::Dump(Probe(has(L"--no-d3d12") ? Direct3D::None : Direct3D::Cards)));
        End(printed ? 0 : 1);
    }
    if (has(L"hang")) {                                 // the time limit itself: it has to end this
        LimitTime(std::chrono::seconds(1));
        Sleep(INFINITE);
    }
    LimitTime(kLongest);
    const auto [account, held] = SelfTest();
    End(Print(json::Dump(account)) && held ? 0 : 1);
}

}  // namespace cognac::probe
