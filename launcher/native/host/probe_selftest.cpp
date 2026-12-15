// CognacLauncher.exe --probe-selftest: the parts of the probe that call nothing (probe.h) and the JSON writer (json.h),
// on made-up values. One JSON object on standard output; exit code 0 when every check held.
//
//   failures      what this file checks itself and did not hold: a value against the text it must give (what JSON
//                 escapes, surrogate pairs, NaN, the names of levels, models, buses and architectures, a part that fails)
//   tables        what went in and what came out, for tests\test_cognac_native_probe.py to work out again with the
//                 functions of gpu_probe.py: names, rounding, and made-up cards and drives of every kind
//   text, numbers every character of the basic plane and doubles of every size, for it to read and write again
//   adapters      DXGI's adapters with Direct3D 12 asked of the software one too
//
// Nothing here is this PC's, except `adapters`.

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "probe.h"

#include <winioctl.h>

#include <array>
#include <bit>
#include <cstring>
#include <limits>
#include <random>
#include <stdexcept>
#include <utility>

namespace cognac::probe {
namespace {

class Checks {
public:
    // `expected` is the JSON text of `value`.
    void operator()(const json::Value& value, std::string_view expected) {
        ++made_;
        std::string text = json::Dump(value);
        if (text != expected) failures_.push_back(json::Object{{"got", std::move(text)}, {"expected", expected}});
    }

    bool Held() const noexcept { return failures_.empty(); }
    int Made() const noexcept { return made_; }
    const json::Array& Failures() const noexcept { return failures_; }

private:
    int made_ = 0;
    json::Array failures_;
};

void CheckTexts(Checks& check) {
    check("a \"quoted\" \\ and / \x7f", "\"a \\\"quoted\\\" \\\\ and / \x7f\"");
    check("\b\f\n\r\t", R"("\b\f\n\r\t")");
    check(std::string_view("\0\x01\x1f", 3), R"("\u0000\u0001\u001f")");
    check(json::Utf8(L"Универсальный монитор PnP, 显示器"), "\"Универсальный монитор PnP, 显示器\"");

    // UTF-16: whole pairs are one character, halves are replaced and take nothing with them.
    check(json::Utf8(L"\xD83D\xDE00"), "\"\xF0\x9F\x98\x80\"");
    check(json::Utf8(L"\xD800\xDC00\xDBFF\xDFFF"), "\"\xF0\x90\x80\x80\xF4\x8F\xBF\xBF\"");
    check(json::Utf8(L"a\xD83D"), "\"a\xEF\xBF\xBD\"");
    check(json::Utf8(L"\xDE00z"), "\"\xEF\xBF\xBDz\"");
    check(json::Utf8(L"\xD83D\xD83D\xDE00"), "\"\xEF\xBF\xBD\xF0\x9F\x98\x80\"");

    // Bytes that are not UTF-8: a character cut short, one in too many bytes, a surrogate, a byte that never occurs.
    check("\xE2\x82", "\"\xEF\xBF\xBD\"");
    check("\xF0\x9F\x98(", "\"\xEF\xBF\xBD(\"");
    check("\xC0\xAF", "\"\xEF\xBF\xBD\xEF\xBF\xBD\"");
    check("\xED\xA0\x80", "\"\xEF\xBF\xBD\xEF\xBF\xBD\xEF\xBF\xBD\"");
    check("\xF5", "\"\xEF\xBF\xBD\"");
}

void CheckValues(Checks& check) {
    using Double = std::numeric_limits<double>;
    check(Double::quiet_NaN(), "null");
    check(-Double::signaling_NaN(), "null");
    check(json::Object{{"free_gb", Double::infinity()}, {"total_gb", -Double::infinity()}}, R"({"free_gb": null, "total_gb": null})");
    check(json::Array{100.0, 22.6, 0.0015, -0.0, 1e15, 1e16, 1e-4, 1e-5}, "[100.0, 22.6, 0.0015, -0.0, 1000000000000000.0, 1e+16, 0.0001, 1e-05]");
    check(json::Array{Double::max(), Double::denorm_min()}, "[1.7976931348623157e+308, 5e-324]");
    check(std::numeric_limits<std::int64_t>::min(), "-9223372036854775808");
    check(std::numeric_limits<std::uint64_t>::max(), "18446744073709551615");
    check(json::Array{true, false, nullptr, std::optional<bool>(), std::optional<bool>(false)}, "[true, false, null, null, false]");
    check(json::Array{json::Object{}, json::Array{}, ""}, R"([{}, [], ""])");
    json::Object order{{"b", 1}, {"a", 2}};
    order.Set("b", 3).Set("c", 4);
    check(order, R"({"b": 3, "a": 2, "c": 4})");
}

void CheckNames(Checks& check) {
    check(json::Array{FeatureLevelName(0xC200), FeatureLevelName(0xC100), FeatureLevelName(0xC000), FeatureLevelName(0xB100),
                      FeatureLevelName(0xB000)},
          R"(["12_2", "12_1", "12_0", "11_1", "11_0"])");
    check(json::Array{ShaderModelName(0x69), ShaderModelName(0x68), ShaderModelName(0x60), ShaderModelName(0x51)},
          R"(["6.9", "6.8", "6.0", "5.1"])");
    check(json::Array{RaytracingTierName(0), RaytracingTierName(10), RaytracingTierName(11), RaytracingTierName(12)},
          R"([null, "1.0", "1.1", "1.2"])");
    check(json::Array{MeshShaderTierName(0), MeshShaderTierName(10)}, R"([null, "1"])");
    check(json::Array{SamplerFeedbackTierName(0), SamplerFeedbackTierName(90), SamplerFeedbackTierName(100)}, R"([null, "0.9", "1.0"])");
    check(json::Array{BusName(0), BusName(3), BusName(7), BusName(11), BusName(17), BusName(19), BusName(20)},
          R"(["unknown", "ata", "usb", "sata", "nvme", "ufs", "bus-20"])");
    check(json::Array{ArchitectureName(1), ArchitectureName(2), ArchitectureName(6), ArchitectureName(7), ArchitectureName(8),
                      ArchitectureName(10), ArchitectureName(11)},
          R"(["arch-1", "kepler", "turing", "ampere", "ada", "blackwell", "arch-11"])");
    check(json::Array{DriverVersionText(0x0020'0000'0010'0440), NvidiaDriverText(0x0020'0000'0010'0440)}, R"(["32.0.16.1088", "610.88"])");
    check(json::Utf8(Stripped(L" \t\x00A0 AMD Radeon(TM) Graphics \x2003\n")), R"("AMD Radeon(TM) Graphics")");
    check(json::Utf8(Stripped(L" \r\n")), R"("")");
}

void CheckParts(Checks& check) {
    const Part fine = Guarded([] { return 7; });
    check(json::Array{fine.value, fine.error}, "[7, null]");
    const Part thrown = Guarded([]() -> json::Value { throw std::runtime_error("made up"); });
    check(json::Array{thrown.value, thrown.error}, R"([null, "C++ exception: made up"])");
    const Part broken = Guarded([]() -> json::Value {
        static constexpr ULONG_PTR kWritingAt32[]{1, 0x20};             // what Windows says of a write to address 32
        RaiseException(EXCEPTION_ACCESS_VIOLATION, 0, 2, kWritingAt32);
        return "not reached";
    });
    check(json::Array{broken.value, broken.error}, R"([null, "OSError: exception: access violation writing 0x0000000000000020"])");
    const Part odd = Guarded([]() -> json::Value {
        RaiseException(0xE0000001, 0, 0, nullptr);                      // a code of a driver's own
        return "not reached";
    });
    check(json::Array{odd.value, odd.error}, R"([null, "OSError: [WinError -536870911] Windows Error 0xe0000001"])");
}

// ------------------------------------------------------------------------------------------ cards and drives, made up

// Numbers that are the same on every run and every PC.
class Dice {
public:
    unsigned Below(unsigned limit) { return static_cast<unsigned>(engine_() % limit); }
    template <class Choice, std::size_t Count>
    Choice Of(const Choice (&choices)[Count]) { return choices[Below(Count)]; }

private:
    std::mt19937 engine_{20261215};
};

// An answer of `Data` filled by `fill`, or none: each question goes unanswered on one card in five.
template <class Data, class Fill>
std::optional<Data> Maybe(Dice& dice, Fill fill) {
    if (dice.Below(5) == 0) return std::nullopt;
    Data data{};
    fill(data);
    return data;
}

D3D12Answers SomeCard(Dice& dice) {
    const auto yes = [&dice] { return dice.Below(2) ? TRUE : FALSE; };
    return {
        .levels = Maybe<D3D12_FEATURE_DATA_FEATURE_LEVELS>(dice, [&](auto& data) {
            data.MaxSupportedFeatureLevel = dice.Of({D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_12_0,
                                                     D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_2});
        }),
        .shaderModel = Maybe<D3D12_FEATURE_DATA_SHADER_MODEL>(dice, [&](auto& data) {
            data.HighestShaderModel = dice.Of({D3D_SHADER_MODEL_5_1, D3D_SHADER_MODEL_6_0, D3D_SHADER_MODEL_6_5,
                                               D3D_SHADER_MODEL_6_6, D3D_SHADER_MODEL_6_8, D3D_SHADER_MODEL_6_9});
        }),
        .options = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS>(dice, [&](auto& data) {
            data.ResourceBindingTier = static_cast<D3D12_RESOURCE_BINDING_TIER>(1 + dice.Below(3));
            data.MaxGPUVirtualAddressBitsPerResource = 40;
            data.ResourceHeapTier = static_cast<D3D12_RESOURCE_HEAP_TIER>(1 + dice.Below(2));
        }),
        .options1 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS1>(dice, [&](auto& data) {
            data.WaveOps = yes();
            data.WaveLaneCountMin = dice.Of({0u, 4u, 8u, 16u, 32u});
            data.WaveLaneCountMax = dice.Of({0u, 8u, 32u, 64u, 128u});
            data.TotalLaneCount = 3584;
            data.Int64ShaderOps = yes();
        }),
        .options5 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS5>(dice, [&](auto& data) {
            data.RaytracingTier = static_cast<D3D12_RAYTRACING_TIER>(dice.Of({0, 10, 11, 12}));
        }),
        .options6 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS6>(dice, [&](auto& data) {
            data.VariableShadingRateTier = static_cast<D3D12_VARIABLE_SHADING_RATE_TIER>(dice.Below(3));
            data.ShadingRateImageTileSize = 16;
        }),
        .options7 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS7>(dice, [&](auto& data) {
            data.MeshShaderTier = static_cast<D3D12_MESH_SHADER_TIER>(dice.Of({0, 10}));
            data.SamplerFeedbackTier = static_cast<D3D12_SAMPLER_FEEDBACK_TIER>(dice.Of({0, 90, 100}));
        }),
        .options12 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS12>(dice, [&](auto& data) {
            data.MSPrimitivesPipelineStatisticIncludesCulledPrimitives = D3D12_TRI_STATE_UNKNOWN;
            data.EnhancedBarriersSupported = yes();
        }),
        .options16 = Maybe<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(dice, [&](auto& data) {
            data.DynamicDepthBiasSupported = yes();
            data.GPUUploadHeapSupported = yes();
        }),
        .architecture = Maybe<D3D12_FEATURE_DATA_ARCHITECTURE1>(dice, [&](auto& data) {
            data.TileBasedRenderer = yes();
            data.UMA = yes();
            data.CacheCoherentUMA = yes();
        }),
    };
}

// The structure as Direct3D 12 fills it in, in 32-bit words, under the number of its question.
template <class Data>
void SetWords(json::Object& out, D3D12_FEATURE feature, const std::optional<Data>& data) {
    if (!data) return;
    const auto words = std::bit_cast<std::array<std::int32_t, sizeof(Data) / sizeof(std::int32_t)>>(*data);
    out.Set(std::to_string(feature), json::Array(words.begin(), words.end()));
}

json::Value CardRow(const D3D12Answers& card) {
    json::Object answers;
    if (card.levels) {          // holds a pointer: the one field that is an answer
        answers.Set(std::to_string(D3D12_FEATURE_FEATURE_LEVELS), static_cast<int>(card.levels->MaxSupportedFeatureLevel));
    }
    SetWords(answers, D3D12_FEATURE_SHADER_MODEL, card.shaderModel);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS, card.options);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS1, card.options1);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS5, card.options5);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS6, card.options6);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS7, card.options7);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS12, card.options12);
    SetWords(answers, D3D12_FEATURE_D3D12_OPTIONS16, card.options16);
    SetWords(answers, D3D12_FEATURE_ARCHITECTURE1, card.architecture);
    return json::Array{std::move(answers), Describe(card)};
}

// A storage driver's answer about a drive, laid out as they lay it out: the structure, then the texts.
std::vector<std::byte> SomeDevice(Dice& dice) {
    static constexpr std::string_view kMakers[]{"", "ATA     ", "NVMe", "Msft    ", "\xC4\xE8\xF1\xEA"};
    static constexpr std::string_view kProducts[]{"", "   ", "KINGSTON SNV2S1000G", "Virtual Disk    ", " WDC WD10EZEX-08WN4A0",
                                                  "SSD \xE4\xB8\xAD 1\x09TB"};
    STORAGE_DEVICE_DESCRIPTOR descriptor{};
    descriptor.Version = sizeof(descriptor);
    descriptor.RemovableMedia = static_cast<BOOLEAN>(dice.Below(2));
    descriptor.BusType = static_cast<STORAGE_BUS_TYPE>(dice.Below(24));
    std::string texts;
    const auto place = [&](std::string_view text) {
        const auto offset = static_cast<DWORD>(sizeof(descriptor) + texts.size());
        texts.append(text).push_back('\0');
        return offset;
    };
    if (dice.Below(4)) descriptor.VendorIdOffset = place(dice.Of(kMakers));
    if (dice.Below(8)) descriptor.ProductIdOffset = place(dice.Of(kProducts));
    descriptor.SerialNumberOffset = place("SERIAL-NUMBER");
    if (dice.Below(6) == 0) texts.resize(texts.size() - dice.Below(14));            // an answer cut short
    if (dice.Below(6) == 0) descriptor.ProductIdOffset = 4000 + dice.Below(4000);   // beyond the answer
    descriptor.Size = static_cast<DWORD>(sizeof(descriptor) + texts.size());
    std::vector<std::byte> raw(descriptor.Size);
    std::memcpy(raw.data(), &descriptor, sizeof(descriptor));
    std::memcpy(raw.data() + sizeof(descriptor), texts.data(), texts.size());
    if (dice.Below(8) == 0) raw.resize(dice.Below(40));                             // not even the structure
    return raw;
}

DriveAnswers SomeDrive(Dice& dice) {
    DriveAnswers drive{.drive = "D:"};
    if (dice.Below(6)) {
        drive.total = (std::uint64_t{dice.Below(1u << 31)} << 13) + dice.Below(8192);
        drive.free = *drive.total / (1 + dice.Below(9));
    }
    if (dice.Below(5)) drive.device = SomeDevice(dice);         // else a volume that does not answer, as one over two drives
    if (dice.Below(5)) {
        const DEVICE_SEEK_PENALTY_DESCRIPTOR seek{sizeof(seek), sizeof(seek), static_cast<BOOLEAN>(dice.Below(2))};
        const auto raw = std::as_bytes(std::span(&seek, 1));
        drive.seekPenalty.assign(raw.begin(), raw.begin() + (dice.Below(8) ? raw.size() : 8));
    }
    return drive;
}

json::Value DriveRow(const DriveAnswers& drive) {
    const auto hex = [](const std::vector<std::byte>& raw) {
        std::string text;
        for (const std::byte byte : raw) text += std::format("{:02x}", std::to_integer<unsigned>(byte));
        return text;
    };
    return json::Array{hex(drive.device), hex(drive.seekPenalty), drive.total, drive.free, Describe(drive)};
}

json::Object Tables() {
    json::Array buses, architectures, drivers, media, megabytes, gigabytes, power, spaces, cards, drives;
    for (unsigned bus = 0; bus < 32; ++bus) buses.push_back(json::Array{bus, BusName(bus)});
    for (unsigned number = 0; number < 16; ++number) architectures.push_back(json::Array{number, ArchitectureName(number)});
    for (const std::uint64_t release : {0ull, 9ull, 10ull, 15ull, 16ull, 65535ull}) {
        for (const std::uint64_t build : {0ull, 7ull, 88ull, 1088ull, 6614ull, 9999ull, 10000ull, 12345ull, 65535ull}) {
            const std::uint64_t version = 0x0020'0000'0000'0000 | release << 16 | build;
            drivers.push_back(json::Array{DriverVersionText(version), NvidiaDriverText(version)});
        }
    }
    for (const std::optional<std::string_view> bus : {std::optional<std::string_view>(), {"nvme"}, {"sata"}, {"usb"}}) {
        for (const std::optional<bool> seeks : {std::optional<bool>(), {true}, {false}}) {
            media.push_back(json::Array{bus, seeks, MediaKind(bus, seeks)});
        }
    }
    // Sizes about every half: where two ways of rounding part.
    for (const std::uint64_t whole : {0ull, 1ull, 2ull, 12113ull, 12114ull, 16384ull}) {
        for (const std::uint64_t rest : {0ull, 1ull, 524287ull, 524288ull, 524289ull, 1048575ull}) {
            const std::uint64_t bytes = (whole << 20) + rest;
            megabytes.push_back(json::Array{bytes, Megabytes(bytes)});
        }
    }
    for (std::uint64_t twentieth = 0; twentieth < 64; ++twentieth) {
        for (const std::uint64_t bytes : {twentieth * ((1ull << 30) / 20), twentieth << 28, (931ull << 30) + (twentieth << 26), twentieth * 999'653'638'144}) {
            gigabytes.push_back(json::Array{bytes, Gigabytes(bytes)});
        }
    }
    for (const BYTE line : {BYTE{0}, BYTE{1}, BYTE{255}}) {
        for (const BYTE battery : {BYTE{0}, BYTE{1}, BYTE{8}, BYTE{9}, BYTE{128}, BYTE{136}, BYTE{255}}) {
            SYSTEM_POWER_STATUS status{};
            status.ACLineStatus = line;
            status.BatteryFlag = battery;
            power.push_back(json::Array{line, battery, Describe(status)});
        }
    }
    for (unsigned code = 0; code < 0x10000; ++code) {
        const wchar_t unit = static_cast<wchar_t>(code);
        if (Stripped({&unit, 1}).empty()) spaces.push_back(code);
    }
    Dice dice;
    cards.push_back(CardRow({}));
    for (int made = 0; made < 60; ++made) cards.push_back(CardRow(SomeCard(dice)));
    for (int made = 0; made < 120; ++made) drives.push_back(DriveRow(SomeDrive(dice)));
    return {{"buses", buses}, {"architectures", architectures}, {"drivers", drivers}, {"media", media},
            {"megabytes", megabytes}, {"gigabytes", gigabytes}, {"power", power}, {"spaces", spaces},
            {"cards", cards}, {"drives", drives}};
}

std::string EveryCharacter() {
    std::string text;
    for (char32_t code = 0; code < 0x110000; code += code < 0x10000 ? 1 : 0x1001) {
        if (code < 0xD800 || code > 0xDFFF) json::AppendCodePoint(text, code);
    }
    return text;
}

json::Array ManyNumbers() {
    json::Array numbers;
    for (const double number : {1.0 / 3, 0.1 + 0.2, 1797360838.786145, 123456789012345680.0, 9007199254740993.0, 4.35, 2.675, 1e22, 1e23}) {
        for (const double scale : {1.0, -1.0, 1e-3, 1e-5, 1e-300, 1e5, 1e285}) numbers.push_back(number * scale);
    }
    return numbers;
}

}  // namespace

std::pair<json::Object, bool> SelfTest() {
    Checks check;
    CheckTexts(check);
    CheckValues(check);
    CheckNames(check);
    CheckParts(check);
    return {json::Object{{"checks", check.Made()},
                         {"failures", check.Failures()},
                         {"tables", Tables()},
                         {"text", EveryCharacter()},
                         {"numbers", ManyNumbers()},
                         {"adapters", Adapters(Direct3D::EveryAdapter)}},
            check.Held()};
}

}  // namespace cognac::probe
