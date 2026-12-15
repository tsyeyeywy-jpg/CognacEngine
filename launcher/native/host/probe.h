// The hardware probe: what launcher\cognac\backend\gpu_probe.py prints, asked in C++ (probe.cpp says of whom).
//
//     CognacLauncher.exe --probe [--no-d3d12]      one JSON object on standard output, exit code 0
//     CognacLauncher.exe --probe-selftest          the functions below on made-up values, exit code 0 when all is right
//
// A process of its own each time, without a window or a backend: a driver that crashes or hangs while it is asked
// cannot take the launcher down. What was read and what is said of it are kept apart here: the calls fill plain
// structures and numbers, and the functions that turn those into the answer call nothing, so that probe_selftest.cpp
// can check them and tests\test_cognac_native_probe.py can hold them against the Python original.
#pragma once

#include <windows.h>

#include <d3d12.h>

#include <cstddef>
#include <cstdint>
#include <functional>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "json.h"

namespace cognac::probe {

inline constexpr int kVersion = 1;                      // PROBE_VERSION of gpu_probe.py: the shape of the answer

// Does what the command line asks for when its first argument is --probe or --probe-selftest, and ends the process.
// Returns when it is neither.
void RunIfAsked();

// ------------------------------------------------------------------------------------- what the system's numbers mean

std::string FeatureLevelName(unsigned level);                           // D3D_FEATURE_LEVEL 0xC200: "12_2"
std::string ShaderModelName(unsigned model);                            // D3D_SHADER_MODEL 0x68: "6.8"
std::optional<std::string> RaytracingTierName(unsigned tier);           // 11: "1.1"; 0: none
std::optional<std::string> MeshShaderTierName(unsigned tier);           // 10: "1"; 0: none
std::optional<std::string> SamplerFeedbackTierName(unsigned tier);      // 90: "0.9", 100: "1.0"; 0: none
std::string DriverVersionText(std::uint64_t version);                   // four 16-bit numbers: "32.0.16.1088"
std::string NvidiaDriverText(std::uint64_t version);                    // the same driver as NVIDIA counts: "610.88"
std::string BusName(unsigned bus);                                      // STORAGE_BUS_TYPE 17: "nvme"; 20: "bus-20"
std::string ArchitectureName(unsigned architecture);                    // nvmlDeviceArchitecture_t 7: "ampere"
std::string_view MediaKind(std::optional<std::string_view> bus, std::optional<bool> seekPenalty);  // nvme|ssd|hdd|unknown

// Rounded as Python's round() does it, a half to the even neighbour: whole megabytes, gigabytes to one decimal.
std::uint64_t Megabytes(std::uint64_t bytes);
double Gigabytes(std::uint64_t bytes);

// Without the white space around it (what Python's str.strip() takes off).
std::wstring_view Stripped(std::wstring_view text);

// ------------------------------------------------------------------------------- what was answered, and the JSON of it

// ID3D12Device::CheckFeatureSupport, question by question; empty where this Direct3D 12 does not know the question.
struct D3D12Answers {
    std::optional<D3D12_FEATURE_DATA_FEATURE_LEVELS> levels;
    std::optional<D3D12_FEATURE_DATA_SHADER_MODEL> shaderModel;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS> options;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS1> options1;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS5> options5;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS6> options6;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS7> options7;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS12> options12;
    std::optional<D3D12_FEATURE_DATA_D3D12_OPTIONS16> options16;
    std::optional<D3D12_FEATURE_DATA_ARCHITECTURE1> architecture;
};
json::Object Describe(const D3D12Answers& answers);

// One fixed volume; empty where Windows or the storage driver gave no answer.
struct DriveAnswers {
    std::string drive;                                  // "C:"
    std::optional<std::uint64_t> total, free;           // bytes
    std::vector<std::byte> device;                      // STORAGE_DEVICE_DESCRIPTOR and the texts behind it
    std::vector<std::byte> seekPenalty;                 // DEVICE_SEEK_PENALTY_DESCRIPTOR
};
json::Object Describe(const DriveAnswers& answers);

json::Object Describe(const SYSTEM_POWER_STATUS& status);

// One part of the answer. A part that fails is null and says why, and the others still answer: a C++ exception, and
// also an access violation or the like in a library that is not ours (Python's ctypes turns those into exceptions).
struct Part {
    json::Value value;
    std::optional<std::string> error;
};
Part Guarded(const std::function<json::Value()>& read);

// --------------------------------------------------------------------------------------------------- for the self test

// Every adapter DXGI lists. Direct3D 12 is asked of the cards only (the probe), of none (--no-d3d12), or of the
// software adapter too: a second Direct3D 12 on every PC, and the only one on a PC without a card.
enum class Direct3D { None, Cards, EveryAdapter };
json::Object Adapters(Direct3D asked);

// The self test's account, and whether every check held (probe_selftest.cpp).
std::pair<json::Object, bool> SelfTest();

}  // namespace cognac::probe
