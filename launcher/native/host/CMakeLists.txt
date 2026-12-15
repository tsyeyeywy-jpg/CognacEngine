# CognacLauncher.exe: the native window of the Cognac Launcher (C++20, Win32 + WebView2).
#
#   cmake -S launcher/native/host -B build/host -G "Visual Studio 17 2022" -A x64 -DWEBVIEW2_SDK=<folder with build/native>
#   cmake --build build/host --config Release
#
# WEBVIEW2_SDK is the unpacked NuGet package Microsoft.Web.WebView2 (see build.ps1 for the pinned version and hash).
# build.ps1 does the same with cl.exe directly and is what the release was checked with.
cmake_minimum_required(VERSION 3.23)
project(CognacLauncher VERSION 1.4.0 LANGUAGES CXX RC)

set(WEBVIEW2_SDK "" CACHE PATH "Unpacked Microsoft.Web.WebView2 NuGet package (the folder that holds build/native)")
if(NOT EXISTS "${WEBVIEW2_SDK}/build/native/include/WebView2.h")
  message(FATAL_ERROR "Set -DWEBVIEW2_SDK=<folder>: no build/native/include/WebView2.h under '${WEBVIEW2_SDK}'")
endif()
if(NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
  message(FATAL_ERROR "CognacLauncher is a 64-bit program: configure with -A x64")
endif()

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

add_executable(CognacLauncher WIN32 CognacLauncher.cpp probe.cpp probe_selftest.cpp CognacLauncher.rc)
target_include_directories(CognacLauncher PRIVATE "${WEBVIEW2_SDK}/build/native/include" "${CMAKE_CURRENT_SOURCE_DIR}")
target_compile_definitions(CognacLauncher PRIVATE UNICODE _UNICODE
  "COGNAC_VERSION_COMMA=${PROJECT_VERSION_MAJOR},${PROJECT_VERSION_MINOR},${PROJECT_VERSION_PATCH},0"
  "COGNAC_VERSION_TEXT=\"${PROJECT_VERSION}.0\"")
target_compile_options(CognacLauncher PRIVATE /W4 /WX /utf-8 /permissive-)
# /MANIFEST:NO: CognacLauncher.rc brings the manifest, and the linker refuses a second one.
target_link_options(CognacLauncher PRIVATE /DYNAMICBASE /NXCOMPAT /guard:cf /MANIFEST:NO)
target_link_libraries(CognacLauncher PRIVATE
  "${WEBVIEW2_SDK}/build/native/x64/WebView2LoaderStatic.lib"
  user32 gdi32 shell32 shlwapi ole32 advapi32 version)
