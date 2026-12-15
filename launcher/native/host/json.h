// JSON as the launcher's native parts write it: a value put together in memory, and its text. Nothing is read here.
//
// The text is the one Python's json.dumps(value, ensure_ascii=False) writes for the same value, so that the answer of
// a ported module can be held against the original's: ", " and ": " between the parts, members in the order they were
// first set, a double as the shortest decimal that reads back as the same double (22.6, 100.0, 1e+16), and only the
// quotation mark, the backslash and the control characters escaped.
//
// Whatever is put in, valid JSON in valid UTF-8 comes out: NaN and the infinities, for which JSON has no number, are
// written as null; half a surrogate pair, and bytes that are not UTF-8, are written as U+FFFD.
#pragma once

#include <array>
#include <charconv>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <format>
#include <initializer_list>
#include <iterator>
#include <optional>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

namespace cognac::json {

// ---------------------------------------------------------------------------------------------------------- text

inline constexpr std::string_view kReplacement = "\xEF\xBF\xBD";        // U+FFFD

inline void AppendCodePoint(std::string& out, char32_t code) {
    const auto put = [&out](char32_t byte) { out.push_back(static_cast<char>(byte)); };
    if (code < 0x80) {
        put(code);
    } else if (code < 0x800) {
        put(0xC0 | (code >> 6));
        put(0x80 | (code & 0x3F));
    } else if (code < 0x10000) {
        put(0xE0 | (code >> 12));
        put(0x80 | ((code >> 6) & 0x3F));
        put(0x80 | (code & 0x3F));
    } else {
        put(0xF0 | (code >> 18));
        put(0x80 | ((code >> 12) & 0x3F));
        put(0x80 | ((code >> 6) & 0x3F));
        put(0x80 | (code & 0x3F));
    }
}

// UTF-16, as Windows gives it, in UTF-8: a surrogate pair is one character, half a pair is U+FFFD.
inline std::string Utf8(std::wstring_view text) {
    static_assert(sizeof(wchar_t) == 2);
    std::string out;
    out.reserve(text.size());
    for (std::size_t i = 0; i < text.size(); ++i) {
        char32_t code = text[i];
        if (code >= 0xD800 && code <= 0xDFFF) {
            const char32_t next = i + 1 < text.size() ? text[i + 1] : 0;
            if (code <= 0xDBFF && next >= 0xDC00 && next <= 0xDFFF) {
                code = 0x10000 + ((code - 0xD800) << 10) + (next - 0xDC00);
                ++i;
            } else {
                code = 0xFFFD;
            }
        }
        AppendCodePoint(out, code);
    }
    return out;
}

// How many bytes at the start of `text` (not empty) belong together, and whether they are a character. Of a broken
// one the bytes that could still have become a character go as one, as in Python's bytes.decode("utf-8", "replace").
struct Utf8Step {
    std::size_t size;
    bool valid;
};

inline Utf8Step NextUtf8(std::string_view text) {
    const auto byte = [text](std::size_t i) { return i < text.size() ? static_cast<unsigned char>(text[i]) : 0u; };
    const unsigned lead = byte(0);
    std::size_t size = 0;
    unsigned low = 0x80, high = 0xBF;           // what the second byte may be; the later ones are always 80..BF
    if (lead < 0x80) {
        return {1, true};
    } else if (lead >= 0xC2 && lead <= 0xDF) {
        size = 2;
    } else if (lead >= 0xE0 && lead <= 0xEF) {
        size = 3;
        if (lead == 0xE0) low = 0xA0;           // below: a shorter form exists
        if (lead == 0xED) high = 0x9F;          // above: a surrogate
    } else if (lead >= 0xF0 && lead <= 0xF4) {
        size = 4;
        if (lead == 0xF0) low = 0x90;
        if (lead == 0xF4) high = 0x8F;          // above: past U+10FFFF
    } else {
        return {1, false};
    }
    for (std::size_t i = 1; i < size; ++i) {
        if (byte(i) < low || byte(i) > high) return {i, false};
        low = 0x80;
        high = 0xBF;
    }
    return {size, true};
}

// ---------------------------------------------------------------------------------------------------------- values

class Value;
struct Member;

using Array = std::vector<Value>;

class Object {
public:
    Object() = default;
    Object(std::initializer_list<Member> members);

    // A name that is already there keeps its place and gets the new value, as in a Python dict.
    Object& Set(std::string_view name, Value value);

    const std::vector<Member>& Members() const noexcept { return members_; }

private:
    std::vector<Member> members_;
};

class Value {
public:
    using Held = std::variant<std::monostate, bool, std::int64_t, std::uint64_t, double, std::string, Array, Object>;

    Value() = default;                                                  // null
    Value(std::nullptr_t) {}
    template <std::same_as<bool> Truth>                                 // a bool only: no pointer turns into "true"
    Value(Truth truth) : held_(truth) {}
    template <std::signed_integral Number>
    Value(Number number) : held_(static_cast<std::int64_t>(number)) {}
    template <std::unsigned_integral Number>
        requires(!std::same_as<Number, bool>)
    Value(Number number) : held_(static_cast<std::uint64_t>(number)) {}
    Value(double number) : held_(number) {}
    Value(const char* text) : held_(std::string(text)) {}               // texts are UTF-8
    Value(std::string_view text) : held_(std::string(text)) {}
    Value(std::string text) : held_(std::move(text)) {}
    Value(Array items) : held_(std::move(items)) {}
    Value(Object members) : held_(std::move(members)) {}
    template <class Content>
    Value(const std::optional<Content>& content) {                      // nothing is null
        if (content) held_ = Value(*content).held_;
    }

    const Held& Get() const noexcept { return held_; }

private:
    Held held_;
};

struct Member {
    std::string name;
    Value value;
};

inline Object::Object(std::initializer_list<Member> members) {
    for (const Member& member : members) Set(member.name, member.value);
}

inline Object& Object::Set(std::string_view name, Value value) {
    for (Member& member : members_) {
        if (member.name == name) {
            member.value = std::move(value);
            return *this;
        }
    }
    members_.push_back({std::string(name), std::move(value)});
    return *this;
}

// --------------------------------------------------------------------------------------------------------- writing

inline void AppendText(std::string& out, std::string_view text) {
    out.push_back('"');
    while (!text.empty()) {
        const Utf8Step step = NextUtf8(text);
        const char first = text.front();
        if (!step.valid) {
            out += kReplacement;
        } else if (step.size > 1) {
            out += text.substr(0, step.size);
        } else {
            switch (first) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\b': out += "\\b"; break;
            case '\f': out += "\\f"; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (static_cast<unsigned char>(first) < 0x20) {
                    std::format_to(std::back_inserter(out), "\\u{:04x}", static_cast<unsigned>(first));
                } else {
                    out.push_back(first);
                }
            }
        }
        text.remove_prefix(step.size);
    }
    out.push_back('"');
}

// A double as Python's repr writes it: the shortest digits that read back as the same one, in full from 1e-4 up to
// 1e16 (with at least one digit after the point) and with an exponent outside that.
inline std::string NumberText(double value) {
    if (!std::isfinite(value)) return "null";
    std::array<char, 32> room{};                                        // the longest is 24: -1.7976931348623157e+308
    const auto made = std::to_chars(room.data(), room.data() + room.size(), value, std::chars_format::scientific);
    const std::string_view text(room.data(), static_cast<std::size_t>(made.ptr - room.data()));
    const std::size_t mark = text.find('e');
    int exponent = 0;
    const char* const number = text.data() + mark + (text[mark + 1] == '+' ? 2 : 1);
    std::from_chars(number, made.ptr, exponent);
    if (exponent < -4 || exponent >= 16) return std::string(text);

    std::string digits;
    for (const char c : text.substr(0, mark)) {
        if (c >= '0' && c <= '9') digits.push_back(c);
    }
    if (exponent < 0) digits.insert(0, static_cast<std::size_t>(-exponent), '0');           // 1.5e-03: 00015
    const std::size_t whole = exponent < 0 ? 1 : static_cast<std::size_t>(exponent) + 1;
    if (digits.size() <= whole) digits.append(whole + 1 - digits.size(), '0');              // 1e+02: 1000
    digits.insert(whole, 1, '.');
    return text.front() == '-' ? "-" + digits : digits;
}

inline void Append(std::string& out, const Value& value) {
    std::visit(
        [&out](const auto& held) {
            using Held = std::remove_cvref_t<decltype(held)>;
            if constexpr (std::same_as<Held, std::monostate>) {
                out += "null";
            } else if constexpr (std::same_as<Held, bool>) {
                out += held ? "true" : "false";
            } else if constexpr (std::integral<Held>) {
                out += std::to_string(held);
            } else if constexpr (std::same_as<Held, double>) {
                out += NumberText(held);
            } else if constexpr (std::same_as<Held, std::string>) {
                AppendText(out, held);
            } else if constexpr (std::same_as<Held, Array>) {
                std::string_view between;
                out.push_back('[');
                for (const Value& item : held) {
                    out += std::exchange(between, ", ");
                    Append(out, item);
                }
                out.push_back(']');
            } else {
                static_assert(std::same_as<Held, Object>);
                std::string_view between;
                out.push_back('{');
                for (const Member& member : held.Members()) {
                    out += std::exchange(between, ", ");
                    AppendText(out, member.name);
                    out += ": ";
                    Append(out, member.value);
                }
                out.push_back('}');
            }
        },
        value.Get());
}

inline std::string Dump(const Value& value) {
    std::string out;
    Append(out, value);
    return out;
}

}  // namespace cognac::json
