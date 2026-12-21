// CognacLauncher.exe: the native window of the Cognac Launcher (C++20, Win32 + WebView2).
//
// A window of its own with the Cognac icon. It starts the launcher's backend (launcher\cognac\pipe.py with the
// bundled python\python.exe) with two anonymous pipes as its standard input and output, shows the launcher's page in
// an embedded WebView2 and answers every request of that page itself by handing it over the pipe. Nothing listens
// on the network: no HTTP server, no port on 127.0.0.1, no browser window, no console.
//
//   page  --https://cognac.app/...-->  WebResourceRequested  --REQ frame-->  pipe.py  (the same handlers as HTTP)
//   page  <------ response -----------  put_Response          <--RES frame--
//   page  <------ EventSource shim ---  PostWebMessageAsJson  <--EVT frame--  the page's event stream
//
// https://cognac.app is a name inside this window only: every request to it is intercepted before any network
// code runs, and anything addressed elsewhere is refused (links to the outside open in the user's browser).
// What the window passes on is checked first: GET or POST, a path of printable ASCII up to 4096 bytes, a body up
// to 64 KiB. pipe.py checks the same again and documents the frames.
//
// Options, passed on to the backend: --no-run (preview: nothing is started), --settings-dir DIR, --runtime PATH.
// Own option: --devtools (the WebView's developer tools, F12).
// With --probe or --probe-selftest as the first argument it prints an answer and ends, without any window: probe.h.
//
// Without the WebView2 Runtime (a Windows 10 without Edge updates) the window offers the way the launcher was shown
// before: launcher\cognac\server.py, which serves the page on 127.0.0.1 to a browser window. That is the only case
// in which a port is opened, and only after the user said yes.
//
// Build: launcher\native\host\build.ps1 (MSVC and the WebView2 SDK headers; the loader is linked statically).

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>

#include <shellapi.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <wrl.h>

#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <thread>
#include <unordered_map>
#include <vector>

#include "WebView2.h"
#include "WebView2EnvironmentOptions.h"
#include "probe.h"
#include "resource.h"

using Microsoft::WRL::Callback;
using Microsoft::WRL::ComPtr;

namespace {

constexpr wchar_t kWindowClass[] = L"CognacLauncherWindow";
constexpr wchar_t kTitle[] = L"Cognac Engine";
constexpr wchar_t kOrigin[] = L"https://cognac.app";
constexpr wchar_t kMutexName[] = L"Local\\CognacLauncher.SingleInstance";
constexpr size_t kMaxPath = 4096;
constexpr size_t kMaxBody = 64 * 1024;
constexpr size_t kMaxFrame = 256u * 1024 * 1024;      // an answer larger than this is not a launcher file

constexpr UINT WM_APP_READY = WM_APP + 1;
constexpr UINT WM_APP_RESPONSE = WM_APP + 2;
constexpr UINT WM_APP_EVENT = WM_APP + 3;
constexpr UINT WM_APP_BUSY = WM_APP + 4;
constexpr UINT WM_APP_EXIT = WM_APP + 5;
constexpr UINT WM_APP_GONE = WM_APP + 6;
constexpr UINT_PTR kTimerBusy = 1;
constexpr UINT_PTR kTimerReady = 2;

UINT g_showMessage = 0;         // a second start asks the first to show its window

// ---------------------------------------------------------------------------------------------------------- text

std::wstring Widen(std::string_view text, UINT codepage = CP_UTF8) {
    if (text.empty()) return {};
    int size = MultiByteToWideChar(codepage, 0, text.data(), static_cast<int>(text.size()), nullptr, 0);
    std::wstring out(static_cast<size_t>(size), L'\0');
    MultiByteToWideChar(codepage, 0, text.data(), static_cast<int>(text.size()), out.data(), size);
    return out;
}

std::string Narrow(std::wstring_view text) {
    if (text.empty()) return {};
    int size = WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()), nullptr, 0, nullptr, nullptr);
    std::string out(static_cast<size_t>(size), '\0');
    WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()), out.data(), size, nullptr, nullptr);
    return out;
}

// The window's own few messages, in Russian on a Russian Windows and in English elsewhere (the page has its own
// language setting, which is not known here).
std::wstring Words(const wchar_t* english, const wchar_t* russian) {
    return PRIMARYLANGID(GetUserDefaultUILanguage()) == LANG_RUSSIAN ? russian : english;
}

// One argument of a command line, quoted the way CommandLineToArgvW reads it back.
std::wstring QuoteArg(const std::wstring& arg) {
    if (!arg.empty() && arg.find_first_of(L" \t\n\v\"") == std::wstring::npos) return arg;
    std::wstring out = L"\"";
    for (size_t i = 0;; ++i) {
        size_t slashes = 0;
        while (i < arg.size() && arg[i] == L'\\') { ++i; ++slashes; }
        if (i == arg.size()) { out.append(slashes * 2, L'\\'); break; }
        if (arg[i] == L'"') out.append(slashes * 2 + 1, L'\\');
        else out.append(slashes, L'\\');
        out.push_back(arg[i]);
    }
    out.push_back(L'"');
    return out;
}

bool FileExists(const std::wstring& path) {
    DWORD attributes = GetFileAttributesW(path.c_str());
    return attributes != INVALID_FILE_ATTRIBUTES && !(attributes & FILE_ATTRIBUTE_DIRECTORY);
}

std::wstring ParentOf(const std::wstring& path) {
    size_t cut = path.find_last_of(L"\\/");
    return cut == std::wstring::npos ? std::wstring() : path.substr(0, cut);
}

std::wstring ExePath() {
    std::wstring path(MAX_PATH, L'\0');
    for (;;) {
        DWORD size = GetModuleFileNameW(nullptr, path.data(), static_cast<DWORD>(path.size()));
        if (size < path.size()) { path.resize(size); return path; }
        path.resize(path.size() * 2);
    }
}

std::wstring ExeDir() { return ParentOf(ExePath()); }

std::wstring LocalAppData() {
    PWSTR raw = nullptr;
    std::wstring out;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppData, KF_FLAG_CREATE, nullptr, &raw)) && raw) out = raw;
    CoTaskMemFree(raw);
    return out;
}

// The Python that runs the backend: the one the package brings; for a copy of the source repository the one
// COGNAC_PYTHON names or the one on PATH. Empty when there is none.
std::wstring FindPython(const std::wstring& root) {
    std::wstring bundled = root + L"\\python\\python.exe";
    if (FileExists(bundled)) return bundled;
    wchar_t named[MAX_PATH * 2] = {};
    if (GetEnvironmentVariableW(L"COGNAC_PYTHON", named, ARRAYSIZE(named)) && FileExists(named)) return named;
    wchar_t found[MAX_PATH * 2] = {};
    if (SearchPathW(nullptr, L"python.exe", nullptr, ARRAYSIZE(found), found, nullptr)) return found;
    return {};
}

// The way before this window: the launcher's page in a browser window, served by server.py on this PC only.
bool StartInBrowser(const std::wstring& root, const std::vector<std::wstring>& passed) {
    const std::wstring python = FindPython(root);
    const std::wstring script = root + L"\\launcher\\cognac\\server.py";
    if (python.empty() || !FileExists(script)) return false;
    std::wstring line = QuoteArg(python) + L" -X utf8 -I " + QuoteArg(script);
    for (const auto& arg : passed) line += L" " + QuoteArg(arg);
    STARTUPINFOW startup{sizeof(startup)};
    PROCESS_INFORMATION info{};
    if (!CreateProcessW(python.c_str(), line.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW, nullptr, root.c_str(),
                        &startup, &info)) {
        return false;
    }
    CloseHandle(info.hThread);
    CloseHandle(info.hProcess);
    return true;
}

// Launcher 1.3.0 updates itself only from an archive of its own old names, so the program arrives there as
// VictoriaEngine.exe (tools\build_release.py --bridge). Started under that name it puts a copy beside itself under
// its own: what the next update looks for, and the name the user is told. An existing file is left alone.
void KeepOwnName() {
    std::wstring path(MAX_PATH * 4, L'\0');
    const DWORD size = GetModuleFileNameW(nullptr, path.data(), static_cast<DWORD>(path.size()));
    if (size == 0 || size >= path.size()) return;
    path.resize(size);
    const size_t cut = path.find_last_of(L"\\/");
    if (cut == std::wstring::npos || _wcsicmp(path.c_str() + cut + 1, L"VictoriaEngine.exe") != 0) return;
    CopyFileW(path.c_str(), (path.substr(0, cut) + L"\\CognacLauncher.exe").c_str(), TRUE);
}

// ------------------------------------------------------------------------------------------- what may be passed on

// A path the window hands to the backend: "/" and printable ASCII without spaces (the page percent-encodes the rest).
bool PathAllowed(std::string_view path) {
    if (path.empty() || path.front() != '/' || path.size() > kMaxPath) return false;
    return std::all_of(path.begin(), path.end(), [](unsigned char c) { return c >= 0x21 && c <= 0x7e; });
}

// The part of a page URL after the window's own origin, without a fragment; empty when the URL is not ours.
std::string PathOfUri(std::wstring_view uri) {
    const size_t origin = wcslen(kOrigin);
    if (uri.size() < origin || _wcsnicmp(uri.data(), kOrigin, origin) != 0) return {};
    std::wstring_view rest = uri.substr(origin);
    if (!rest.empty() && rest.front() != L'/') return {};        // https://cognac.app.evil.example
    if (size_t hash = rest.find(L'#'); hash != std::wstring_view::npos) rest = rest.substr(0, hash);
    std::string path = Narrow(rest);
    return path.empty() ? "/" : path;
}

bool IsWebLink(std::wstring_view uri) {
    return uri.rfind(L"https://", 0) == 0 || uri.rfind(L"http://", 0) == 0;
}

// ------------------------------------------------------------------------------------------------------- backend

struct Response {
    unsigned long long id = 0;
    int status = 0;
    std::string head;
    std::string body;
};

class Backend {
public:
    ~Backend() { Close(); }

    // Starts python with pipe.py. On failure `error` says why in words for the user.
    bool Start(const std::wstring& root, const std::vector<std::wstring>& passed, std::wstring& error) {
        const std::wstring python = FindPython(root);
        if (python.empty()) {
            error = Words(L"The bundled Python is missing:\n", L"Не найден встроенный Python:\n") + root +
                    L"\\python\\python.exe\n\n" +
                    Words(L"The package was extracted only partly, or an antivirus removed files. "
                          L"Extract the whole archive again.",
                          L"Архив распакован не полностью или антивирус удалил файлы. Распакуйте архив целиком ещё раз.");
            return false;
        }
        std::wstring script = root + L"\\launcher\\cognac\\pipe.py";
        if (!FileExists(script)) {
            error = Words(L"The launcher's files are missing:\n", L"Не найдены файлы лаунчера:\n") + script + L"\n\n" +
                    Words(L"Extract the whole archive again.", L"Распакуйте архив целиком ещё раз.");
            return false;
        }

        SECURITY_ATTRIBUTES inherit{sizeof(inherit), nullptr, TRUE};
        HANDLE childIn = nullptr, childOut = nullptr;
        if (!CreatePipe(&childIn, &toChild_, &inherit, 1 << 16) || !CreatePipe(&fromChild_, &childOut, &inherit, 1 << 20)) {
            error = L"Windows could not create the launcher's pipes.";
            return false;
        }
        SetHandleInformation(toChild_, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(fromChild_, HANDLE_FLAG_INHERIT, 0);

        logPath_ = OpenLog(root, inherit);
        HANDLE childErr = log_ ? log_ : GetStdHandle(STD_ERROR_HANDLE);

        std::wstring line = QuoteArg(python) + L" -X utf8 -I " + QuoteArg(script);
        for (const auto& arg : passed) line += L" " + QuoteArg(arg);
        WriteLog("> " + Narrow(line));

        // Only the three handles of the channel are inherited, whatever else this process has open.
        HANDLE handles[3] = {childIn, childOut, childErr};
        const DWORD handleCount = childErr ? 3 : 2;
        SIZE_T attributeSize = 0;
        InitializeProcThreadAttributeList(nullptr, 1, 0, &attributeSize);
        std::vector<BYTE> attributeBuffer(attributeSize);
        auto attributes = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(attributeBuffer.data());
        STARTUPINFOEXW startup{};
        startup.StartupInfo.cb = sizeof(startup);
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = childIn;
        startup.StartupInfo.hStdOutput = childOut;
        startup.StartupInfo.hStdError = childErr;
        bool listed = InitializeProcThreadAttributeList(attributes, 1, 0, &attributeSize) &&
                      UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles,
                                                handleCount * sizeof(HANDLE), nullptr, nullptr);
        if (listed) startup.lpAttributeList = attributes;

        PROCESS_INFORMATION info{};
        std::wstring mutableLine = line;
        BOOL started = CreateProcessW(python.c_str(), mutableLine.data(), nullptr, nullptr, TRUE,
                                      CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT |
                                          (listed ? EXTENDED_STARTUPINFO_PRESENT : 0),
                                      nullptr, root.c_str(), &startup.StartupInfo, &info);
        DWORD failure = GetLastError();
        if (listed) DeleteProcThreadAttributeList(attributes);
        CloseHandle(childIn);
        CloseHandle(childOut);
        if (!started) {
            error = L"Windows could not start the launcher's Python:\n" + python + L"\n\nError " + std::to_wstring(failure) + L".";
            return false;
        }
        CloseHandle(info.hThread);
        process_ = info.hProcess;
        return true;
    }

    void Listen(HWND window) {
        window_ = window;
        reader_ = std::thread([this] { ReadLoop(); });
    }

    bool Send(const std::string& header, std::string_view first = {}, std::string_view second = {}) {
        std::lock_guard<std::mutex> guard(writeLock_);
        if (!toChild_) return false;
        std::string frame;
        frame.reserve(header.size() + 1 + first.size() + second.size());
        frame.append(header).push_back('\n');
        frame.append(first).append(second);
        size_t done = 0;
        while (done < frame.size()) {
            DWORD written = 0;
            if (!WriteFile(toChild_, frame.data() + done, static_cast<DWORD>(std::min<size_t>(frame.size() - done, 1 << 16)),
                           &written, nullptr) || written == 0) {
                return false;
            }
            done += written;
        }
        return true;
    }

    // Closes the backend's input (its sign to stop) and waits for it; a game it started goes on.
    void Close() {
        {
            std::lock_guard<std::mutex> guard(writeLock_);
            if (toChild_) { CloseHandle(toChild_); toChild_ = nullptr; }
        }
        if (process_) {
            if (WaitForSingleObject(process_, 8000) == WAIT_TIMEOUT) WriteLog("< the backend did not end in 8 s");
            DWORD code = 0;
            if (GetExitCodeProcess(process_, &code) && code != STILL_ACTIVE) WriteLog("< exit code " + std::to_string(code));
            CloseHandle(process_);
            process_ = nullptr;
        }
        if (reader_.joinable()) {
            if (fromChild_) CancelIoEx(fromChild_, nullptr);
            reader_.join();
        }
        if (fromChild_) { CloseHandle(fromChild_); fromChild_ = nullptr; }
        if (log_) { CloseHandle(log_); log_ = nullptr; }
    }

    DWORD ExitCode() const {
        DWORD code = STILL_ACTIVE;
        if (process_) GetExitCodeProcess(process_, &code);
        return code;
    }

    const std::wstring& LogPath() const { return logPath_; }

    // The last lines the backend wrote to its log, for the window that says why it did not start.
    std::wstring LogTail(size_t lines = 12) const {
        if (logPath_.empty()) return L"(no log could be written)";
        HANDLE file = CreateFileW(logPath_.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                                  nullptr, OPEN_EXISTING, 0, nullptr);
        if (file == INVALID_HANDLE_VALUE) return L"(the log cannot be read)";
        LARGE_INTEGER size{};
        GetFileSizeEx(file, &size);
        const LONGLONG take = std::min<LONGLONG>(size.QuadPart, 8192);
        LARGE_INTEGER from{};
        from.QuadPart = size.QuadPart - take;
        SetFilePointerEx(file, from, nullptr, FILE_BEGIN);
        std::string text(static_cast<size_t>(take), '\0');
        DWORD got = 0;
        ReadFile(file, text.data(), static_cast<DWORD>(take), &got, nullptr);
        CloseHandle(file);
        text.resize(got);
        std::deque<std::string> tail;
        size_t start = 0;
        while (start <= text.size()) {
            size_t end = text.find('\n', start);
            std::string row = text.substr(start, end == std::string::npos ? std::string::npos : end - start);
            if (!row.empty() && row.back() == '\r') row.pop_back();
            if (!row.empty()) { tail.push_back(row.size() > 300 ? row.substr(0, 300) + "..." : row); }
            if (tail.size() > lines) tail.pop_front();
            if (end == std::string::npos) break;
            start = end + 1;
        }
        std::string joined;
        for (const auto& row : tail) joined += row + "\n";
        return joined.empty() ? L"(it wrote nothing)" : Widen(joined);
    }

private:
    std::wstring OpenLog(const std::wstring& root, SECURITY_ATTRIBUTES& inherit) {
        const std::wstring folders[] = {root + L"\\logs", LocalAppData() + L"\\Cognac\\logs"};
        for (const auto& folder : folders) {
            SHCreateDirectoryExW(nullptr, folder.c_str(), nullptr);
            std::wstring path = folder + L"\\launcher-start.log";
            HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE, &inherit,
                                      CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
            if (file != INVALID_HANDLE_VALUE) { log_ = file; return path; }
        }
        return {};
    }

    void WriteLog(const std::string& line) {
        if (!log_) return;
        std::string text = line + "\r\n";
        DWORD written = 0;
        WriteFile(log_, text.data(), static_cast<DWORD>(text.size()), &written, nullptr);
    }

    bool Fill() {
        if (start_ > 0) { buffer_.erase(0, start_); start_ = 0; }
        char chunk[1 << 16];
        DWORD got = 0;
        if (!ReadFile(fromChild_, chunk, sizeof(chunk), &got, nullptr) || got == 0) return false;
        buffer_.append(chunk, got);
        return true;
    }

    bool ReadLine(std::string& line) {
        for (;;) {
            size_t end = buffer_.find('\n', start_);
            if (end != std::string::npos) {
                line.assign(buffer_, start_, end - start_);
                start_ = end + 1;
                return true;
            }
            if (buffer_.size() - start_ > 512 || !Fill()) return false;
        }
    }

    bool ReadExact(size_t count, std::string& out) {
        while (buffer_.size() - start_ < count) {
            if (!Fill()) return false;
        }
        out.assign(buffer_, start_, count);
        start_ += count;
        return true;
    }

    void ReadLoop() {
        std::string line;
        while (ReadLine(line)) {
            char kind[8] = {};
            unsigned long long a = 0, b = 0, c = 0, d = 0;
            if (line == "CTL ready") {
                PostMessageW(window_, WM_APP_READY, 0, 0);
            } else if (line == "CTL exit") {
                PostMessageW(window_, WM_APP_EXIT, 0, 0);
            } else if (sscanf_s(line.c_str(), "CTL busy %llu", &a) == 1) {
                PostMessageW(window_, WM_APP_BUSY, a ? 1 : 0, 0);
            } else if (sscanf_s(line.c_str(), "RES %llu %llu %llu %llu", &a, &b, &c, &d) == 4) {
                if (c > kMaxFrame || d > kMaxFrame) break;
                auto response = std::make_unique<Response>();
                response->id = a;
                response->status = static_cast<int>(b);
                if (!ReadExact(static_cast<size_t>(c), response->head) || !ReadExact(static_cast<size_t>(d), response->body)) break;
                if (PostMessageW(window_, WM_APP_RESPONSE, 0, reinterpret_cast<LPARAM>(response.get()))) response.release();
            } else if (sscanf_s(line.c_str(), "EVT %llu", &a) == 1) {
                if (a > kMaxFrame) break;
                auto event = std::make_unique<std::string>();
                if (!ReadExact(static_cast<size_t>(a), *event)) break;
                if (PostMessageW(window_, WM_APP_EVENT, 0, reinterpret_cast<LPARAM>(event.get()))) event.release();
            } else {
                (void)kind;
                break;          // not a frame: the stream cannot be trusted any further
            }
        }
        PostMessageW(window_, WM_APP_GONE, 0, 0);
    }

    HANDLE process_ = nullptr;
    HANDLE toChild_ = nullptr;
    HANDLE fromChild_ = nullptr;
    HANDLE log_ = nullptr;
    std::wstring logPath_;
    std::mutex writeLock_;
    std::thread reader_;
    HWND window_ = nullptr;
    std::string buffer_;
    size_t start_ = 0;
};

// ---------------------------------------------------------------------------------------------------------- window

// The page's EventSource, fed by the window instead of a connection. The page's own code stays as it is.
constexpr wchar_t kEventShim[] = LR"JS((() => {
  if (!window.chrome || !window.chrome.webview) { return; }
  const sources = new Set();
  class PipeEventSource {
    constructor(url) {
      this.url = String(url);
      this.readyState = 0;
      this.withCredentials = false;
      this.onopen = null;
      this.onmessage = null;
      this.onerror = null;
      sources.add(this);
      queueMicrotask(() => {
        if (this.readyState === 2) { return; }
        this.readyState = 1;
        if (this.onopen) { this.onopen(new Event("open")); }
        window.chrome.webview.postMessage("events");
      });
    }
    close() { this.readyState = 2; sources.delete(this); }
  }
  PipeEventSource.CONNECTING = 0;
  PipeEventSource.OPEN = 1;
  PipeEventSource.CLOSED = 2;
  window.chrome.webview.addEventListener("message", (message) => {
    const data = message.data;
    if (!data || typeof data !== "object" || !("cognacEvent" in data)) { return; }
    const text = JSON.stringify(data.cognacEvent);
    for (const source of sources) {
      if (source.readyState === 1 && source.onmessage) {
        source.onmessage(new MessageEvent("message", { data: text }));
      }
    }
  });
  window.EventSource = PipeEventSource;
})();)JS";

struct Pending {
    ComPtr<ICoreWebView2WebResourceRequestedEventArgs> args;
    ComPtr<ICoreWebView2Deferral> deferral;
};

class App {
public:
    int Run(HINSTANCE instance, int show, const std::vector<std::wstring>& passed, bool devtools, bool single);

private:
    static LRESULT CALLBACK WndProc(HWND window, UINT message, WPARAM wparam, LPARAM lparam);
    LRESULT Handle(HWND window, UINT message, WPARAM wparam, LPARAM lparam);

    void CreateWebView();
    void OnController(ICoreWebView2Controller* controller);
    HRESULT OnRequest(ICoreWebView2WebResourceRequestedEventArgs* args);
    void Answer(ICoreWebView2WebResourceRequestedEventArgs* args, int status, const std::wstring& headers, std::string_view body);
    void OnResponse(std::unique_ptr<Response> response);
    void OnEvent(std::unique_ptr<std::string> event);
    void NavigateIfReady();
    void Resize();
    void Fatal(const std::wstring& text);
    void BackendFailed();
    void OfferBrowser(HRESULT result);

    HWND window_ = nullptr;
    Backend backend_;
    ComPtr<ICoreWebView2Environment> environment_;
    ComPtr<ICoreWebView2Controller> controller_;
    ComPtr<ICoreWebView2> webview_;
    std::unordered_map<unsigned long long, Pending> pending_;
    unsigned long long nextId_ = 1;
    std::string hello_;             // the stream's first event, given again to a page that (re)connects
    bool backendReady_ = false;
    bool navigated_ = false;
    bool listening_ = false;        // a page asked for events
    bool closing_ = false;
    bool devtools_ = false;
    bool failed_ = false;
    bool browser_ = false;          // the user chose the browser window instead of this one
};

void App::Fatal(const std::wstring& text) {
    if (failed_) return;
    failed_ = true;
    MessageBoxW(window_, text.c_str(), kTitle, MB_OK | MB_ICONERROR);
    if (window_) DestroyWindow(window_);
}

void App::OfferBrowser(HRESULT result) {
    if (failed_ || browser_) return;
    wchar_t code[16];
    swprintf_s(code, L"0x%08X", static_cast<unsigned>(result));
    const std::wstring text =
        Words(L"Microsoft Edge WebView2 Runtime could not be used (", L"Не удалось использовать Microsoft Edge WebView2 Runtime (") +
        code + L").\n\n" +
        Words(L"It is part of Windows 11; on Windows 10 Microsoft offers it as the \"Evergreen WebView2 Runtime\".\n\n"
              L"Open the launcher in a browser window instead? It is then served on this PC only (127.0.0.1).",
              L"В Windows 11 он есть сразу, для Windows 10 Microsoft предлагает «Evergreen WebView2 Runtime».\n\n"
              L"Открыть лаунчер в окне браузера? Тогда он будет доступен только на этом ПК (127.0.0.1).");
    if (MessageBoxW(window_, text.c_str(), kTitle, MB_YESNO | MB_ICONWARNING) == IDYES) browser_ = true;
    else failed_ = true;
    if (window_) DestroyWindow(window_);
}

void App::BackendFailed() {
    const DWORD code = backend_.ExitCode();
    std::wstring text = code == STILL_ACTIVE
                            ? Words(L"The launcher's backend does not answer", L"Внутренняя часть лаунчера не отвечает")
                            : Words(L"The launcher's backend ended with exit code ", L"Внутренняя часть лаунчера завершилась с кодом ") +
                                  std::to_wstring(code);
    text += Words(L".\n\nIts last lines:\n", L".\n\nПоследние строки её журнала:\n") + backend_.LogTail() +
            Words(L"\nThe whole output: ", L"\nВесь журнал: ") +
            (backend_.LogPath().empty() ? Words(L"(no log could be written)", L"(журнал записать не удалось)") : backend_.LogPath());
    Fatal(text);
}

void App::Resize() {
    if (!controller_) return;
    RECT bounds{};
    GetClientRect(window_, &bounds);
    controller_->put_Bounds(bounds);
}

void App::NavigateIfReady() {
    if (navigated_ || !backendReady_ || !webview_) return;
    navigated_ = true;
    KillTimer(window_, kTimerReady);
    webview_->Navigate((std::wstring(kOrigin) + L"/").c_str());
}

void App::Answer(ICoreWebView2WebResourceRequestedEventArgs* args, int status, const std::wstring& headers, std::string_view body) {
    ComPtr<IStream> stream;
    stream.Attach(SHCreateMemStream(reinterpret_cast<const BYTE*>(body.data()), static_cast<UINT>(body.size())));
    if (!stream) CreateStreamOnHGlobal(nullptr, TRUE, &stream);
    const wchar_t* reason = status == 200 ? L"OK" : status < 400 ? L"Other" : L"Error";
    ComPtr<ICoreWebView2WebResourceResponse> response;
    if (SUCCEEDED(environment_->CreateWebResourceResponse(stream.Get(), status, reason, headers.c_str(), &response))) {
        args->put_Response(response.Get());
    }
}

HRESULT App::OnRequest(ICoreWebView2WebResourceRequestedEventArgs* args) {
    ComPtr<ICoreWebView2WebResourceRequest> request;
    if (FAILED(args->get_Request(&request)) || !request) return S_OK;
    LPWSTR rawUri = nullptr, rawMethod = nullptr;
    request->get_Uri(&rawUri);
    request->get_Method(&rawMethod);
    const std::wstring uri = rawUri ? rawUri : L"";
    const std::string method = Narrow(rawMethod ? rawMethod : L"");
    CoTaskMemFree(rawUri);
    CoTaskMemFree(rawMethod);

    static const std::wstring kPlain = L"Content-Type: text/plain; charset=utf-8\r\nCache-Control: no-store";
    const std::string path = PathOfUri(uri);
    if (method != "GET" && method != "POST") { Answer(args, 405, kPlain, "only GET and POST"); return S_OK; }
    if (!PathAllowed(path)) { Answer(args, 400, kPlain, "not a path"); return S_OK; }

    std::string body;
    if (method == "POST") {
        ComPtr<IStream> content;
        if (SUCCEEDED(request->get_Content(&content)) && content) {
            char chunk[8192];
            ULONG got = 0;
            while (SUCCEEDED(content->Read(chunk, sizeof(chunk), &got)) && got > 0) {
                body.append(chunk, got);
                if (body.size() > kMaxBody) { Answer(args, 413, kPlain, "the body is too large"); return S_OK; }
            }
        }
    }

    Pending pending;
    pending.args = args;
    if (FAILED(args->GetDeferral(&pending.deferral))) { Answer(args, 500, kPlain, "no deferral"); return S_OK; }
    const unsigned long long id = nextId_++;
    char header[128];
    sprintf_s(header, "REQ %llu %s %zu %zu", id, method.c_str(), path.size(), body.size());
    pending_.emplace(id, pending);
    if (!backend_.Send(header, path, body)) {
        pending_.erase(id);
        Answer(args, 503, kPlain, "the launcher's backend is not running");
        pending.deferral->Complete();
    }
    return S_OK;
}

void App::OnResponse(std::unique_ptr<Response> response) {
    auto found = pending_.find(response->id);
    if (found == pending_.end()) return;
    Pending pending = found->second;
    pending_.erase(found);
    std::string head = response->head;
    while (!head.empty() && (head.back() == '\n' || head.back() == '\r')) head.pop_back();
    Answer(pending.args.Get(), response->status, Widen(head), response->body);
    pending.deferral->Complete();
}

void App::OnEvent(std::unique_ptr<std::string> event) {
    if (event->find("\"topic\":\"hello\"") != std::string::npos || event->find("\"topic\": \"hello\"") != std::string::npos) {
        hello_ = *event;
    }
    if (!listening_ || !webview_) return;
    webview_->PostWebMessageAsJson((L"{\"cognacEvent\":" + Widen(*event) + L"}").c_str());
}

void App::OnController(ICoreWebView2Controller* controller) {
    controller_ = controller;
    controller_->get_CoreWebView2(&webview_);
    if (!webview_) { Fatal(L"The WebView2 window could not be created."); return; }

    ComPtr<ICoreWebView2Settings> settings;
    if (SUCCEEDED(webview_->get_Settings(&settings)) && settings) {
        settings->put_AreDevToolsEnabled(devtools_ ? TRUE : FALSE);
        settings->put_IsStatusBarEnabled(FALSE);
        settings->put_IsZoomControlEnabled(TRUE);
        settings->put_AreDefaultScriptDialogsEnabled(TRUE);
        settings->put_IsWebMessageEnabled(TRUE);
    }
    ComPtr<ICoreWebView2Controller2> colored;
    if (SUCCEEDED(controller_.As(&colored)) && colored) colored->put_DefaultBackgroundColor(COREWEBVIEW2_COLOR{255, 17, 20, 25});

    const std::wstring filter = std::wstring(kOrigin) + L"/*";
    webview_->AddWebResourceRequestedFilter(filter.c_str(), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
    EventRegistrationToken token{};
    webview_->add_WebResourceRequested(
        Callback<ICoreWebView2WebResourceRequestedEventHandler>(
            [this](ICoreWebView2*, ICoreWebView2WebResourceRequestedEventArgs* args) -> HRESULT { return OnRequest(args); }).Get(),
        &token);

    // Only the launcher's own page is shown here; a link to the outside opens in the user's browser.
    webview_->add_NavigationStarting(
        Callback<ICoreWebView2NavigationStartingEventHandler>(
            [](ICoreWebView2*, ICoreWebView2NavigationStartingEventArgs* args) -> HRESULT {
                LPWSTR raw = nullptr;
                args->get_Uri(&raw);
                const std::wstring uri = raw ? raw : L"";
                CoTaskMemFree(raw);
                if (PathOfUri(uri).empty()) {
                    args->put_Cancel(TRUE);
                    if (IsWebLink(uri)) ShellExecuteW(nullptr, L"open", uri.c_str(), nullptr, nullptr, SW_SHOWNORMAL);
                }
                return S_OK;
            }).Get(),
        &token);
    webview_->add_NewWindowRequested(
        Callback<ICoreWebView2NewWindowRequestedEventHandler>(
            [](ICoreWebView2*, ICoreWebView2NewWindowRequestedEventArgs* args) -> HRESULT {
                LPWSTR raw = nullptr;
                args->get_Uri(&raw);
                const std::wstring uri = raw ? raw : L"";
                CoTaskMemFree(raw);
                args->put_Handled(TRUE);
                if (PathOfUri(uri).empty() && IsWebLink(uri)) ShellExecuteW(nullptr, L"open", uri.c_str(), nullptr, nullptr, SW_SHOWNORMAL);
                return S_OK;
            }).Get(),
        &token);
    webview_->add_WebMessageReceived(
        Callback<ICoreWebView2WebMessageReceivedEventHandler>(
            [this](ICoreWebView2*, ICoreWebView2WebMessageReceivedEventArgs* args) -> HRESULT {
                LPWSTR raw = nullptr;
                if (SUCCEEDED(args->TryGetWebMessageAsString(&raw)) && raw && wcscmp(raw, L"events") == 0) {
                    listening_ = true;
                    if (!hello_.empty()) webview_->PostWebMessageAsJson((L"{\"cognacEvent\":" + Widen(hello_) + L"}").c_str());
                }
                CoTaskMemFree(raw);
                return S_OK;
            }).Get(),
        &token);
    webview_->add_ProcessFailed(
        Callback<ICoreWebView2ProcessFailedEventHandler>(
            [this](ICoreWebView2*, ICoreWebView2ProcessFailedEventArgs*) -> HRESULT {
                // The page's process ended: its requests are gone with it. Show the page anew.
                pending_.clear();
                listening_ = false;
                if (webview_ && !closing_) webview_->Reload();
                return S_OK;
            }).Get(),
        &token);
    webview_->AddScriptToExecuteOnDocumentCreated(kEventShim, nullptr);

    controller_->put_IsVisible(TRUE);
    Resize();
    NavigateIfReady();
}

void App::CreateWebView() {
    std::wstring data = LocalAppData() + L"\\Cognac\\WebView2";
    SHCreateDirectoryExW(nullptr, data.c_str(), nullptr);
    // The window serves local resources over the pipe. Network tasks belong to the backend.
    auto options = Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
    if (options) options->put_AdditionalBrowserArguments(
        L"--disable-background-networking --disable-quic --dns-prefetch-disable --disable-sync "
        L"--disable-component-update --no-first-run");
    HRESULT started = CreateCoreWebView2EnvironmentWithOptions(
        nullptr, data.c_str(), options.Get(),
        Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(
            [this](HRESULT result, ICoreWebView2Environment* environment) -> HRESULT {
                if (FAILED(result) || !environment) {
                    OfferBrowser(result);
                    return S_OK;
                }
                environment_ = environment;
                environment_->CreateCoreWebView2Controller(
                    window_, Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
                                 [this](HRESULT made, ICoreWebView2Controller* controller) -> HRESULT {
                                     if (FAILED(made) || !controller) {
                                         // Closing the window while WebView2 starts ends here too: nothing to say then.
                                         if (made != E_ABORT && !closing_) OfferBrowser(made);
                                         return S_OK;
                                     }
                                     OnController(controller);
                                     return S_OK;
                                 }).Get());
                return S_OK;
            }).Get());
    if (FAILED(started)) OfferBrowser(started);
}

LRESULT CALLBACK App::WndProc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    App* app = reinterpret_cast<App*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (message == WM_NCCREATE) {
        app = static_cast<App*>(reinterpret_cast<CREATESTRUCTW*>(lparam)->lpCreateParams);
        app->window_ = window;
        SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(app));
    }
    return app ? app->Handle(window, message, wparam, lparam) : DefWindowProcW(window, message, wparam, lparam);
}

LRESULT App::Handle(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    if (g_showMessage && message == g_showMessage) {      // a second start: show this window instead
        closing_ = false;
        KillTimer(window, kTimerBusy);
        ShowWindow(window, IsIconic(window) ? SW_RESTORE : SW_SHOW);
        SetForegroundWindow(window);
        return 0;
    }
    switch (message) {
    case WM_SIZE:
        Resize();
        return 0;
    case WM_MOVE:
    case WM_MOVING:
        if (controller_) controller_->NotifyParentWindowPositionChanged();
        return 0;
    case WM_SETFOCUS:
        if (controller_) controller_->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        return 0;
    case WM_GETMINMAXINFO: {
        auto info = reinterpret_cast<MINMAXINFO*>(lparam);
        const UINT dpi = GetDpiForWindow(window);
        info->ptMinTrackSize.x = MulDiv(740, dpi, 96);
        info->ptMinTrackSize.y = MulDiv(500, dpi, 96);
        return 0;
    }
    case WM_APP_READY:
        backendReady_ = true;
        NavigateIfReady();
        return 0;
    case WM_APP_RESPONSE:
        OnResponse(std::unique_ptr<Response>(reinterpret_cast<Response*>(lparam)));
        return 0;
    case WM_APP_EVENT:
        OnEvent(std::unique_ptr<std::string>(reinterpret_cast<std::string*>(lparam)));
        return 0;
    case WM_APP_BUSY:
        if (!closing_) return 0;
        if (wparam) {
            // The game or a job still runs: the window goes away, the launcher stays until that ends.
            ShowWindow(window, SW_HIDE);
            SetTimer(window, kTimerBusy, 3000, nullptr);
        } else {
            DestroyWindow(window);
        }
        return 0;
    case WM_APP_EXIT:
        DestroyWindow(window);
        return 0;
    case WM_APP_GONE:
        if (!closing_ && !failed_) BackendFailed();
        else DestroyWindow(window);
        return 0;
    case WM_TIMER:
        if (wparam == kTimerBusy) {
            if (!backend_.Send("QRY busy")) DestroyWindow(window);
        } else if (wparam == kTimerReady) {
            KillTimer(window, kTimerReady);
            if (!backendReady_) BackendFailed();
        }
        return 0;
    case WM_CLOSE:
        closing_ = true;
        if (!backendReady_ || !backend_.Send("QRY busy")) DestroyWindow(window);
        return 0;
    case WM_DESTROY:
        KillTimer(window, kTimerBusy);
        KillTimer(window, kTimerReady);
        pending_.clear();
        if (controller_) controller_->Close();
        webview_.Reset();
        controller_.Reset();
        environment_.Reset();
        PostQuitMessage(0);
        return 0;
    default:
        return DefWindowProcW(window, message, wparam, lparam);
    }
}

int App::Run(HINSTANCE instance, int show, const std::vector<std::wstring>& passed, bool devtools, bool single) {
    devtools_ = devtools;
    HANDLE mutex = nullptr;
    if (single) {
        g_showMessage = RegisterWindowMessageW(L"CognacLauncher.Show");
        mutex = CreateMutexW(nullptr, TRUE, kMutexName);
        if (mutex && GetLastError() == ERROR_ALREADY_EXISTS) {
            if (HWND other = FindWindowW(kWindowClass, nullptr)) {
                DWORD process = 0;
                GetWindowThreadProcessId(other, &process);
                AllowSetForegroundWindow(process);
                PostMessageW(other, g_showMessage, 0, 0);
            }
            CloseHandle(mutex);
            return 0;
        }
    }

    WNDCLASSEXW cls{sizeof(cls)};
    cls.lpfnWndProc = WndProc;
    cls.hInstance = instance;
    cls.hIcon = LoadIconW(instance, MAKEINTRESOURCEW(IDI_COGNAC));
    cls.hIconSm = cls.hIcon;
    cls.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    cls.hbrBackground = CreateSolidBrush(RGB(17, 20, 25));
    cls.lpszClassName = kWindowClass;
    RegisterClassExW(&cls);

    const UINT dpi = GetDpiForSystem();
    RECT work{};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
    const int width = std::min<int>(MulDiv(1140, dpi, 96), work.right - work.left);
    const int height = std::min<int>(MulDiv(754, dpi, 96), work.bottom - work.top);
    const int left = work.left + (work.right - work.left - width) / 2;
    const int top = work.top + (work.bottom - work.top - height) / 2;
    if (!CreateWindowExW(0, kWindowClass, kTitle, WS_OVERLAPPEDWINDOW, left, top, width, height, nullptr, nullptr, instance, this)) {
        return 1;
    }

    // The folder with launcher\cognac\pipe.py: beside this file in a package, a few levels up in a source checkout.
    std::wstring root = ExeDir();
    for (int up = 0; up < 6 && !FileExists(root + L"\\launcher\\cognac\\pipe.py"); ++up) {
        std::wstring parent = ParentOf(root);
        if (parent.empty() || parent == root) break;
        root = parent;
    }
    if (!FileExists(root + L"\\launcher\\cognac\\pipe.py")) root = ExeDir();

    std::wstring error;
    if (!backend_.Start(root, passed, error)) {
        MessageBoxW(nullptr, error.c_str(), kTitle, MB_OK | MB_ICONERROR);
        DestroyWindow(window_);
        MSG drain;
        while (GetMessageW(&drain, nullptr, 0, 0) > 0) DispatchMessageW(&drain);
        return 2;
    }
    backend_.Listen(window_);
    SetTimer(window_, kTimerReady, 60000, nullptr);        // a backend that never says "ready" is reported
    ShowWindow(window_, show);
    UpdateWindow(window_);
    CreateWebView();

    MSG message;
    while (GetMessageW(&message, nullptr, 0, 0) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    backend_.Close();
    if (mutex) { ReleaseMutex(mutex); CloseHandle(mutex); }
    if (browser_ && !StartInBrowser(root, passed)) {
        MessageBoxW(nullptr, Words(L"The browser way did not start. Start CognacLauncher.bat by hand.",
                                   L"Запуск через браузер не удался. Запустите CognacLauncher.bat вручную.").c_str(),
                    kTitle, MB_OK | MB_ICONERROR);
        return 4;
    }
    return failed_ ? 3 : 0;
}

}  // namespace

int APIENTRY wWinMain(HINSTANCE instance, HINSTANCE, LPWSTR, int show) {
    cognac::probe::RunIfAsked();        // --probe: answers and ends here
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    if (FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED))) return 1;
    // The backend, a child of this process, asks the hardware through this program (backend\hardware.py: --probe).
    SetEnvironmentVariableW(L"COGNAC_NATIVE_HOST", ExePath().c_str());

    int count = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &count);
    std::vector<std::wstring> passed;
    bool devtools = false, single = true;
    for (int i = 1; argv && i < count; ++i) {
        const std::wstring arg = argv[i];
        if (arg == L"--devtools") { devtools = true; continue; }
        if (arg == L"--no-run" || arg == L"--settings-dir") single = false;
        passed.push_back(arg);
    }
    LocalFree(argv);
    KeepOwnName();

    int code;
    {
        App app;
        code = app.Run(instance, show, passed, devtools, single);
    }
    CoUninitialize();
    return code;
}
