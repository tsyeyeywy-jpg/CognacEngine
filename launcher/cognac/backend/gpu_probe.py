"""What this PC can do, asked of Windows itself: run as a process of its own by backend/hardware.py
(`python -I gpu_probe.py`), it prints one JSON object and ends. Standard library only (ctypes).

Sources, each one real API call (nothing is guessed from a model name here):
- DXGI (CreateDXGIFactory1, IDXGIFactory1::EnumAdapters1, IDXGIAdapter1::GetDesc1, CheckInterfaceSupport for the
  user-mode driver version, EnumOutputs/GetDesc for the screens each card drives);
- Direct3D 12 (D3D12CreateDevice on each hardware adapter, ID3D12Device::CheckFeatureSupport: feature level, the
  highest shader model, mesh shader tier, ray tracing tier, wave lanes, resource binding and heap tiers, enhanced
  barriers, GPU upload heaps); the device is released at once and nothing is drawn;
- NVML (nvml.dll of the NVIDIA driver, when there is one: architecture, compute capability, memory bus width and
  clock, PCIe link, driver version);
- user32 EnumDisplayDevicesW / EnumDisplaySettingsW (each screen's mode and refresh rate);
- IOCTL_STORAGE_QUERY_PROPERTY on each fixed volume (bus type such as NVMe or SATA, whether it has a seek penalty,
  that is a spinning disk; the model name; never the serial number);
- kernel32 GetSystemPowerStatus (a battery: a laptop) and IsProcessorFeaturePresent (AVX2 and friends).

It runs in its own process so that a driver that crashes or hangs while a device is made cannot take the launcher
down with it (hardware.py gives it a time limit). It writes nothing and changes nothing on the PC.
"""

import ctypes
import json
import os
import sys
import time
from ctypes import wintypes

PROBE_VERSION = 1

S_OK = 0
DXGI_ERROR_NOT_FOUND = 0x887A0002
DXGI_ADAPTER_FLAG_SOFTWARE = 2

# D3D12_FEATURE values (as the Windows SDK has them; READ IN CODE: the `windows` crate 0.62, Direct3D12/mod.rs).
FEATURE_OPTIONS = 0
FEATURE_FEATURE_LEVELS = 2
FEATURE_SHADER_MODEL = 7
FEATURE_OPTIONS1 = 8
FEATURE_ARCHITECTURE1 = 16
FEATURE_OPTIONS5 = 27
FEATURE_OPTIONS6 = 30
FEATURE_OPTIONS7 = 32
FEATURE_OPTIONS12 = 41
FEATURE_OPTIONS16 = 45

FEATURE_LEVELS = (0xC200, 0xC100, 0xC000, 0xB100, 0xB000)     # 12_2, 12_1, 12_0, 11_1, 11_0
SHADER_MODELS = (0x69, 0x68, 0x67, 0x66, 0x65, 0x64, 0x63, 0x62, 0x61, 0x60, 0x51)

# STORAGE_BUS_TYPE (winioctl.h).
BUS_TYPES = {0: "unknown", 1: "scsi", 2: "atapi", 3: "ata", 4: "1394", 5: "ssa", 6: "fibre", 7: "usb", 8: "raid",
             9: "iscsi", 10: "sas", 11: "sata", 12: "sd", 13: "mmc", 14: "virtual", 15: "file-virtual",
             16: "spaces", 17: "nvme", 18: "scm", 19: "ufs"}

# NVML's nvmlDeviceArchitecture_t (nvml.h).
NVML_ARCH = {2: "kepler", 3: "maxwell", 4: "pascal", 5: "volta", 6: "turing", 7: "ampere", 8: "ada", 9: "hopper",
             10: "blackwell"}


class GUID(ctypes.Structure):
    _fields_ = [("Data1", ctypes.c_uint32), ("Data2", ctypes.c_uint16), ("Data3", ctypes.c_uint16),
                ("Data4", ctypes.c_ubyte * 8)]

    @classmethod
    def of(cls, text: str) -> "GUID":
        hexes = text.replace("-", "")
        value = cls()
        value.Data1 = int(hexes[0:8], 16)
        value.Data2 = int(hexes[8:12], 16)
        value.Data3 = int(hexes[12:16], 16)
        for i in range(8):
            value.Data4[i] = int(hexes[16 + 2 * i:18 + 2 * i], 16)
        return value


IID_IDXGIFactory1 = GUID.of("770aae78-f26f-4dba-a829-253c83d1b387")
IID_IDXGIDevice = GUID.of("54ec77fa-1377-44e6-8c32-88fd5f44c84c")
IID_ID3D12Device = GUID.of("189819f1-1db6-4b57-be54-1821339b85f7")


class LUID(ctypes.Structure):
    _fields_ = [("LowPart", wintypes.DWORD), ("HighPart", wintypes.LONG)]


class DXGI_ADAPTER_DESC1(ctypes.Structure):
    _fields_ = [("Description", ctypes.c_wchar * 128), ("VendorId", ctypes.c_uint), ("DeviceId", ctypes.c_uint),
                ("SubSysId", ctypes.c_uint), ("Revision", ctypes.c_uint), ("DedicatedVideoMemory", ctypes.c_size_t),
                ("DedicatedSystemMemory", ctypes.c_size_t), ("SharedSystemMemory", ctypes.c_size_t),
                ("AdapterLuid", LUID), ("Flags", ctypes.c_uint)]


class DXGI_OUTPUT_DESC(ctypes.Structure):
    _fields_ = [("DeviceName", ctypes.c_wchar * 32), ("DesktopCoordinates", wintypes.RECT),
                ("AttachedToDesktop", wintypes.BOOL), ("Rotation", ctypes.c_uint), ("Monitor", ctypes.c_void_p)]


class DEVMODEW(ctypes.Structure):
    _fields_ = [("dmDeviceName", ctypes.c_wchar * 32), ("dmSpecVersion", wintypes.WORD),
                ("dmDriverVersion", wintypes.WORD), ("dmSize", wintypes.WORD), ("dmDriverExtra", wintypes.WORD),
                ("dmFields", wintypes.DWORD), ("dmPositionX", wintypes.LONG), ("dmPositionY", wintypes.LONG),
                ("dmDisplayOrientation", wintypes.DWORD), ("dmDisplayFixedOutput", wintypes.DWORD),
                ("dmColor", ctypes.c_short), ("dmDuplex", ctypes.c_short), ("dmYResolution", ctypes.c_short),
                ("dmTTOption", ctypes.c_short), ("dmCollate", ctypes.c_short), ("dmFormName", ctypes.c_wchar * 32),
                ("dmLogPixels", wintypes.WORD), ("dmBitsPerPel", wintypes.DWORD), ("dmPelsWidth", wintypes.DWORD),
                ("dmPelsHeight", wintypes.DWORD), ("dmDisplayFlags", wintypes.DWORD),
                ("dmDisplayFrequency", wintypes.DWORD), ("dmICMMethod", wintypes.DWORD),
                ("dmICMIntent", wintypes.DWORD), ("dmMediaType", wintypes.DWORD), ("dmDitherType", wintypes.DWORD),
                ("dmReserved1", wintypes.DWORD), ("dmReserved2", wintypes.DWORD), ("dmPanningWidth", wintypes.DWORD),
                ("dmPanningHeight", wintypes.DWORD)]


class DISPLAY_DEVICEW(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("DeviceName", ctypes.c_wchar * 32), ("DeviceString", ctypes.c_wchar * 128),
                ("StateFlags", wintypes.DWORD), ("DeviceID", ctypes.c_wchar * 128),
                ("DeviceKey", ctypes.c_wchar * 128)]


class SYSTEM_POWER_STATUS(ctypes.Structure):
    _fields_ = [("ACLineStatus", ctypes.c_ubyte), ("BatteryFlag", ctypes.c_ubyte),
                ("BatteryLifePercent", ctypes.c_ubyte), ("SystemStatusFlag", ctypes.c_ubyte),
                ("BatteryLifeTime", wintypes.DWORD), ("BatteryFullLifeTime", wintypes.DWORD)]


class STORAGE_PROPERTY_QUERY(ctypes.Structure):
    _fields_ = [("PropertyId", ctypes.c_int), ("QueryType", ctypes.c_int), ("AdditionalParameters", ctypes.c_ubyte * 1)]


def _hr(value: int) -> int:
    return value & 0xFFFFFFFF


def _method(obj: ctypes.c_void_p, index: int, restype, *argtypes):
    """The COM method at `index` of `obj`'s vtable, callable with `obj` first."""
    vtable = ctypes.cast(obj, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
    prototype = ctypes.WINFUNCTYPE(restype, ctypes.c_void_p, *argtypes)
    return prototype(vtable[index])


def _release(obj: ctypes.c_void_p) -> None:
    if obj:
        _method(obj, 2, ctypes.c_ulong)(obj)


# ---------------------------------------------------------------- Direct3D 12

def _feature(device, feature: int, struct) -> bool:
    check = _method(device, 13, ctypes.c_long, ctypes.c_int, ctypes.c_void_p, ctypes.c_uint)
    return _hr(check(device, feature, ctypes.byref(struct), ctypes.sizeof(struct))) == S_OK


def d3d12_caps(adapter: ctypes.c_void_p) -> dict:
    """What Direct3D 12 says of one adapter; {"error": ...} when no device can be made on it."""
    try:
        d3d12 = ctypes.WinDLL("d3d12")
    except OSError as err:
        return {"error": f"d3d12.dll: {err}"}
    create = d3d12.D3D12CreateDevice
    create.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p)]
    create.restype = ctypes.c_long
    device = ctypes.c_void_p()
    hr = _hr(create(adapter, 0xB000, ctypes.byref(IID_ID3D12Device), ctypes.byref(device)))
    if hr != S_OK or not device:
        return {"error": f"D3D12CreateDevice: 0x{hr:08X}"}
    caps: dict = {}
    try:
        levels = (ctypes.c_int * len(FEATURE_LEVELS))(*FEATURE_LEVELS)

        class FeatureLevels(ctypes.Structure):
            _fields_ = [("NumFeatureLevels", ctypes.c_uint), ("pFeatureLevelsRequested", ctypes.c_void_p),
                        ("MaxSupportedFeatureLevel", ctypes.c_int)]

        data = FeatureLevels(len(FEATURE_LEVELS), ctypes.cast(levels, ctypes.c_void_p), 0)
        if _feature(device, FEATURE_FEATURE_LEVELS, data):
            level = data.MaxSupportedFeatureLevel
            caps["feature_level"] = f"{level >> 12}_{(level >> 8) & 0xF}"

        caps["shader_model"] = None
        for model in SHADER_MODELS:       # the newest the runtime knows answers; an unknown one is E_INVALIDARG
            value = ctypes.c_int(model)
            if _feature(device, FEATURE_SHADER_MODEL, value):
                caps["shader_model"] = f"{value.value >> 4}.{value.value & 0xF}"
                break

        options = (ctypes.c_uint * 15)()
        if _feature(device, FEATURE_OPTIONS, options):
            caps["resource_binding_tier"] = int(options[4])
            caps["resource_heap_tier"] = int(options[14])
        options1 = (ctypes.c_uint * 6)()
        if _feature(device, FEATURE_OPTIONS1, options1):
            caps["wave_ops"] = bool(options1[0])
            caps["wave_lanes"] = [int(options1[1]), int(options1[2])]
            caps["int64_shader_ops"] = bool(options1[5])
        options5 = (ctypes.c_uint * 3)()
        if _feature(device, FEATURE_OPTIONS5, options5):
            tier = int(options5[2])       # D3D12_RAYTRACING_TIER: 0 none, 10 = 1.0, 11 = 1.1, 12 = 1.2
            caps["raytracing_tier"] = f"{tier // 10}.{tier % 10}" if tier else None
        options6 = (ctypes.c_uint * 5)()
        if _feature(device, FEATURE_OPTIONS6, options6):
            caps["vrs_tier"] = int(options6[2])
        options7 = (ctypes.c_uint * 2)()
        if _feature(device, FEATURE_OPTIONS7, options7):
            mesh, feedback = int(options7[0]), int(options7[1])    # tiers as 10 = 1, 90 = 0.9, 100 = 1.0
            caps["mesh_shader_tier"] = f"{mesh // 10}" if mesh else None
            caps["sampler_feedback_tier"] = f"{feedback // 100}.{(feedback % 100) // 10}" if feedback else None
        else:
            caps["mesh_shader_tier"] = None
        options12 = (ctypes.c_uint * 3)()
        if _feature(device, FEATURE_OPTIONS12, options12):
            caps["enhanced_barriers"] = bool(options12[1])
        options16 = (ctypes.c_uint * 2)()
        if _feature(device, FEATURE_OPTIONS16, options16):
            caps["gpu_upload_heap"] = bool(options16[1])
        arch = (ctypes.c_uint * 5)()
        if _feature(device, FEATURE_ARCHITECTURE1, arch):
            caps["uma"] = bool(arch[2])
    finally:
        _release(device)
    return caps


# ---------------------------------------------------------------- DXGI

def _umd_version(adapter) -> str | None:
    check = _method(adapter, 9, ctypes.c_long, ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_longlong))
    value = ctypes.c_longlong(0)
    if _hr(check(adapter, ctypes.byref(IID_IDXGIDevice), ctypes.byref(value))) != S_OK:
        return None
    raw = value.value & 0xFFFFFFFFFFFFFFFF
    return ".".join(str((raw >> shift) & 0xFFFF) for shift in (48, 32, 16, 0))


def nvidia_driver_from_umd(umd: str | None) -> str | None:
    """NVIDIA's own driver number from the Windows driver version: 32.0.15.6614 -> 566.14."""
    if not umd:
        return None
    parts = umd.split(".")
    if len(parts) != 4 or not all(p.isdigit() for p in parts):
        return None
    tail = (parts[2][-1:] + parts[3].rjust(4, "0"))[-5:]
    return f"{int(tail[:3])}.{tail[3:]}"


def _outputs(adapter) -> list[dict]:
    found = []
    enum = _method(adapter, 7, ctypes.c_long, ctypes.c_uint, ctypes.POINTER(ctypes.c_void_p))
    for index in range(16):
        output = ctypes.c_void_p()
        if _hr(enum(adapter, index, ctypes.byref(output))) != S_OK or not output:
            break
        try:
            desc = DXGI_OUTPUT_DESC()
            get = _method(output, 7, ctypes.c_long, ctypes.POINTER(DXGI_OUTPUT_DESC))
            if _hr(get(output, ctypes.byref(desc))) == S_OK:
                found.append({"device": desc.DeviceName, "attached": bool(desc.AttachedToDesktop)})
        finally:
            _release(output)
    return found


def dxgi_adapters(with_d3d12: bool = True) -> dict:
    """{"adapters": [...]} or {"error": ...}."""
    try:
        dxgi = ctypes.WinDLL("dxgi")
    except OSError as err:
        return {"error": f"dxgi.dll: {err}", "adapters": []}
    create = dxgi.CreateDXGIFactory1
    create.argtypes = [ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p)]
    create.restype = ctypes.c_long
    factory = ctypes.c_void_p()
    hr = _hr(create(ctypes.byref(IID_IDXGIFactory1), ctypes.byref(factory)))
    if hr != S_OK:
        return {"error": f"CreateDXGIFactory1: 0x{hr:08X}", "adapters": []}
    adapters = []
    try:
        enum = _method(factory, 12, ctypes.c_long, ctypes.c_uint, ctypes.POINTER(ctypes.c_void_p))
        for index in range(16):
            adapter = ctypes.c_void_p()
            hr = _hr(enum(factory, index, ctypes.byref(adapter)))
            if hr == DXGI_ERROR_NOT_FOUND or not adapter:
                break
            try:
                desc = DXGI_ADAPTER_DESC1()
                get = _method(adapter, 10, ctypes.c_long, ctypes.POINTER(DXGI_ADAPTER_DESC1))
                if _hr(get(adapter, ctypes.byref(desc))) != S_OK:
                    continue
                software = bool(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)
                umd = _umd_version(adapter)
                entry = {"index": index, "name": desc.Description.strip(), "vendor_id": desc.VendorId,
                         "device_id": desc.DeviceId, "subsys_id": desc.SubSysId, "revision": desc.Revision,
                         "dedicated_vram_mb": round(desc.DedicatedVideoMemory / 1048576),
                         "shared_memory_mb": round(desc.SharedSystemMemory / 1048576),
                         "software": software, "driver_umd": umd,
                         "driver_nvidia": nvidia_driver_from_umd(umd) if desc.VendorId == 0x10DE else None,
                         "luid": f"{desc.AdapterLuid.HighPart:08X}:{desc.AdapterLuid.LowPart:08X}",
                         "outputs": _outputs(adapter)}
                if with_d3d12 and not software:
                    entry["d3d12"] = d3d12_caps(adapter)
                adapters.append(entry)
            finally:
                _release(adapter)
    finally:
        _release(factory)
    return {"adapters": adapters}


# ---------------------------------------------------------------- NVML

def nvml_devices() -> dict:
    """NVML's account of each NVIDIA card; {"error": ...} without the driver's nvml.dll."""
    places = [os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "nvml.dll"),
              os.path.join(os.environ.get("ProgramFiles", r"C:\Program Files"), "NVIDIA Corporation", "NVSMI",
                           "nvml.dll")]
    lib = None
    for place in places:
        if os.path.isfile(place):
            try:
                lib = ctypes.CDLL(place)
                break
            except OSError:
                continue
    if lib is None:
        return {"error": 'nvml.dll not found (no NVIDIA driver)', "devices": []}

    def fn(name, *argtypes):
        try:
            function = getattr(lib, name)
        except AttributeError:
            return None
        function.argtypes = list(argtypes)
        function.restype = ctypes.c_int
        return function

    init = fn("nvmlInit_v2")
    if init is None or init() != 0:
        return {"error": 'nvmlInit failed', "devices": []}
    devices = []
    try:
        text = ctypes.create_string_buffer(96)
        driver = None
        get_driver = fn("nvmlSystemGetDriverVersion", ctypes.c_char_p, ctypes.c_uint)
        if get_driver is not None and get_driver(text, 96) == 0:
            driver = text.value.decode("ascii", "replace")
        count = ctypes.c_uint(0)
        get_count = fn("nvmlDeviceGetCount_v2", ctypes.POINTER(ctypes.c_uint))
        if get_count is None or get_count(ctypes.byref(count)) != 0:
            return {"error": 'nvmlDeviceGetCount failed', "devices": [], "driver": driver}
        handle_of = fn("nvmlDeviceGetHandleByIndex_v2", ctypes.c_uint, ctypes.POINTER(ctypes.c_void_p))

        class PciInfo(ctypes.Structure):
            _fields_ = [("busIdLegacy", ctypes.c_char * 16), ("domain", ctypes.c_uint), ("bus", ctypes.c_uint),
                        ("device", ctypes.c_uint), ("pciDeviceId", ctypes.c_uint), ("pciSubSystemId", ctypes.c_uint),
                        ("busId", ctypes.c_char * 32)]

        class Memory(ctypes.Structure):
            _fields_ = [("total", ctypes.c_ulonglong), ("free", ctypes.c_ulonglong), ("used", ctypes.c_ulonglong)]

        name_of = fn("nvmlDeviceGetName", ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint)
        arch_of = fn("nvmlDeviceGetArchitecture", ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint))
        cc_of = fn("nvmlDeviceGetCudaComputeCapability", ctypes.c_void_p, ctypes.POINTER(ctypes.c_int),
                   ctypes.POINTER(ctypes.c_int))
        bus_of = fn("nvmlDeviceGetMemoryBusWidth", ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint))
        clock_of = fn("nvmlDeviceGetMaxClockInfo", ctypes.c_void_p, ctypes.c_int, ctypes.POINTER(ctypes.c_uint))
        pci_of = fn("nvmlDeviceGetPciInfo_v3", ctypes.c_void_p, ctypes.POINTER(PciInfo))
        mem_of = fn("nvmlDeviceGetMemoryInfo", ctypes.c_void_p, ctypes.POINTER(Memory))
        gen_of = fn("nvmlDeviceGetMaxPcieLinkGeneration", ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint))
        width_of = fn("nvmlDeviceGetMaxPcieLinkWidth", ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint))
        for index in range(min(count.value, 16)):
            handle = ctypes.c_void_p()
            if handle_of is None or handle_of(index, ctypes.byref(handle)) != 0:
                continue
            entry: dict = {"index": index}
            if name_of is not None and name_of(handle, text, 96) == 0:
                entry["name"] = text.value.decode("utf-8", "replace")
            value, other = ctypes.c_uint(0), ctypes.c_uint(0)
            if arch_of is not None and arch_of(handle, ctypes.byref(value)) == 0:
                entry["architecture"] = NVML_ARCH.get(value.value, f"arch-{value.value}")
            major, minor = ctypes.c_int(0), ctypes.c_int(0)
            if cc_of is not None and cc_of(handle, ctypes.byref(major), ctypes.byref(minor)) == 0:
                entry["compute_capability"] = f"{major.value}.{minor.value}"
            if bus_of is not None and bus_of(handle, ctypes.byref(value)) == 0:
                entry["memory_bus_bits"] = value.value
            if clock_of is not None and clock_of(handle, 2, ctypes.byref(other)) == 0:     # NVML_CLOCK_MEM
                entry["memory_clock_max_mhz"] = other.value
            pci = PciInfo()
            if pci_of is not None and pci_of(handle, ctypes.byref(pci)) == 0:
                entry["pci_device_id"] = pci.pciDeviceId
            memory = Memory()
            if mem_of is not None and mem_of(handle, ctypes.byref(memory)) == 0:
                entry["memory_total_mb"] = round(memory.total / 1048576)
            if gen_of is not None and gen_of(handle, ctypes.byref(value)) == 0:
                entry["pcie_gen_max"] = value.value
            if width_of is not None and width_of(handle, ctypes.byref(value)) == 0:
                entry["pcie_width_max"] = value.value
            devices.append(entry)
        return {"devices": devices, "driver": driver}
    finally:
        shutdown = fn("nvmlShutdown")
        if shutdown is not None:
            shutdown()


# ---------------------------------------------------------------- screens, drives, power, processor

def displays() -> list[dict]:
    user32 = ctypes.WinDLL("user32")
    enum_devices = user32.EnumDisplayDevicesW
    enum_devices.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, ctypes.POINTER(DISPLAY_DEVICEW), wintypes.DWORD]
    enum_devices.restype = wintypes.BOOL
    enum_settings = user32.EnumDisplaySettingsW
    enum_settings.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, ctypes.POINTER(DEVMODEW)]
    enum_settings.restype = wintypes.BOOL
    found = []
    for index in range(32):
        device = DISPLAY_DEVICEW()
        device.cb = ctypes.sizeof(device)
        if not enum_devices(None, index, ctypes.byref(device), 0):
            break
        if not device.StateFlags & 0x1:          # DISPLAY_DEVICE_ATTACHED_TO_DESKTOP
            continue
        mode = DEVMODEW()
        mode.dmSize = ctypes.sizeof(mode)
        if not enum_settings(device.DeviceName, 0xFFFFFFFF, ctypes.byref(mode)):   # ENUM_CURRENT_SETTINGS
            continue
        monitor = DISPLAY_DEVICEW()
        monitor.cb = ctypes.sizeof(monitor)
        monitor_name = None
        if enum_devices(device.DeviceName, 0, ctypes.byref(monitor), 0):
            monitor_name = monitor.DeviceString.strip() or None
        found.append({"device": device.DeviceName, "adapter": device.DeviceString.strip(), "monitor": monitor_name,
                      "width": int(mode.dmPelsWidth), "height": int(mode.dmPelsHeight),
                      "refresh_hz": int(mode.dmDisplayFrequency), "bits": int(mode.dmBitsPerPel),
                      "primary": bool(device.StateFlags & 0x4)})
    return found


def _query_property(handle, property_id: int, size: int = 1024) -> bytes | None:
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    control = kernel32.DeviceIoControl
    control.argtypes = [wintypes.HANDLE, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p,
                        wintypes.DWORD, ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p]
    control.restype = wintypes.BOOL
    query = STORAGE_PROPERTY_QUERY(property_id, 0)
    buffer = ctypes.create_string_buffer(size)
    returned = wintypes.DWORD(0)
    if not control(handle, 0x002D1400, ctypes.byref(query), ctypes.sizeof(query), buffer, size,
                   ctypes.byref(returned), None):
        return None
    return buffer.raw[:returned.value]


def parse_device_descriptor(raw: bytes) -> dict:
    """STORAGE_DEVICE_DESCRIPTOR: the bus type and the product's name (the serial number is never read)."""
    if not raw or len(raw) < 32:
        return {}
    bus = int.from_bytes(raw[28:32], "little")
    product_at = int.from_bytes(raw[16:20], "little")
    vendor_at = int.from_bytes(raw[12:16], "little")

    def text_at(offset: int) -> str | None:
        if not offset or offset >= len(raw):
            return None
        end = raw.find(b"\0", offset)
        value = raw[offset:end if end >= 0 else len(raw)].decode("ascii", "replace").strip()
        return value or None

    vendor, product = text_at(vendor_at), text_at(product_at)
    model = " ".join(part for part in (vendor, product) if part) or None
    return {"bus": BUS_TYPES.get(bus, f"bus-{bus}"), "removable": bool(raw[10]), "model": model}


def media_kind(bus: str | None, seek_penalty: bool | None) -> str:
    """nvme | ssd | hdd | unknown, from what the drive itself says."""
    if bus == "nvme":
        return "nvme"
    if seek_penalty is True:
        return "hdd"
    if seek_penalty is False:
        return "ssd"
    return "unknown"


def drives() -> list[dict]:
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.GetDriveTypeW.argtypes = [wintypes.LPCWSTR]
    kernel32.GetDriveTypeW.restype = ctypes.c_uint
    create = kernel32.CreateFileW
    create.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD,
                       wintypes.DWORD, wintypes.HANDLE]
    create.restype = wintypes.HANDLE
    close = kernel32.CloseHandle
    close.argtypes = [wintypes.HANDLE]
    invalid = wintypes.HANDLE(-1).value
    roots = os.listdrives() if hasattr(os, "listdrives") else [f"{c}:\\" for c in "CDEFGHIJKLMNOPQRSTUVWXYZ"
                                                                 if os.path.exists(f"{c}:\\")]
    found = []
    for root in roots:
        if kernel32.GetDriveTypeW(root) != 3:       # DRIVE_FIXED
            continue
        letter = root[:2].upper()
        entry: dict = {"drive": letter, "bus": None, "model": None, "seek_penalty": None}
        try:
            usage = __import__("shutil").disk_usage(root)
            entry["total_gb"] = round(usage.total / 1024 ** 3, 1)
            entry["free_gb"] = round(usage.free / 1024 ** 3, 1)
        except OSError:
            entry["total_gb"] = entry["free_gb"] = None
        handle = create("\\\\.\\" + letter, 0, 3, None, 3, 0, None)      # no access: queries only
        if handle and handle != invalid:
            try:
                device = _query_property(handle, 0)
                if device:
                    entry.update(parse_device_descriptor(device))
                seek = _query_property(handle, 7, 64)
                if seek and len(seek) >= 9:
                    entry["seek_penalty"] = bool(seek[8])
            finally:
                close(handle)
        entry["kind"] = media_kind(entry.get("bus"), entry.get("seek_penalty"))
        found.append(entry)
    return found


def power() -> dict:
    status = SYSTEM_POWER_STATUS()
    if not ctypes.WinDLL("kernel32").GetSystemPowerStatus(ctypes.byref(status)):
        return {"battery": None}
    flag = status.BatteryFlag
    battery = None if flag == 255 else not bool(flag & 128)
    return {"battery": battery, "on_ac": None if status.ACLineStatus == 255 else bool(status.ACLineStatus)}


def processor_features() -> dict:
    present = ctypes.WinDLL("kernel32").IsProcessorFeaturePresent
    present.argtypes = [wintypes.DWORD]
    present.restype = wintypes.BOOL
    names = {"sse4_2": 38, "avx": 39, "avx2": 40, "avx512f": 41}
    return {name: bool(present(code)) for name, code in names.items()}


def probe(with_d3d12: bool = True) -> dict:
    """Everything above, each part on its own: a part that fails says why and the others still answer."""
    result: dict = {"probe_version": PROBE_VERSION, "read_at": time.time(), "errors": {}}
    parts = (("dxgi", lambda: dxgi_adapters(with_d3d12)), ("nvml", nvml_devices), ("displays", displays),
             ("drives", drives), ("power", power), ("cpu_features", processor_features))
    for name, part in parts:
        try:
            result[name] = part()
        except Exception as err:      # one source that fails must not hide the others
            result[name] = None
            result["errors"][name] = f"{type(err).__name__}: {err}"
    return result


def main(argv: list[str]) -> int:
    if os.name != "nt":
        print(json.dumps({"probe_version": PROBE_VERSION, "error": 'Windows only'}))
        return 0
    # A broken driver DLL must return an error instead of opening a modal OS dialog in the worker.
    kernel = ctypes.WinDLL("kernel32")
    kernel.SetErrorMode(kernel.GetErrorMode() | 0x0001 | 0x0002 | 0x8000)
    data = probe(with_d3d12="--no-d3d12" not in argv)
    # ASCII only: a pipe has the system's code page (cp1251), and a monitor's name may not be in it.
    sys.stdout.write(json.dumps(data))
    sys.stdout.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
