"""Cognac Launcher backend: this PC as ONE account, read by every page (settings, "Подбор настроек", auto-detect,
"Настройка ПК", "Компоненты"). Not a module of common.MODULES: backend/hardware.py loads it by path and serves it
(GET /api/hardware/pc), backend/runtimes.py, tuning.py and components.py call it, so that no page makes up a
recommendation of its own.

    adapters_of(raw, facts)   every adapter Windows reports (gpu_probe.py's DXGI list; the registry's when the probe
                              has not answered): the model as Windows names it, its OWN memory (DXGI
                              DedicatedVideoMemory, NVML's total for an NVIDIA card) and the SHARED memory apart,
                              the driver, vendor/device/subsystem ids, the LUID, integrated or discrete. Each has
                              an id made of vendor:device:subsystem and its place among equal ones, never of its
                              name: two cards of one model, or two cards at all, are never mixed up.
    parse_log(text)           what the runtime's own log header says of its last session: the adapter Cognac.exe
                              really used, the switches it was started with, which upscalers and frame generators
                              it found. Shown apart from what was detected.
    checks(...)               GPU present, Direct3D 12, and DLSS, FSR, XeSS, Reflex and frame generation IN THE
                              ACTIVE RUNTIME, each "yes", "no" or "unknown" with the reason (an unknown one offers
                              the manual choice).
    recommend(...)            the one recommendation: f(adapter class, the adapter's own memory, RAM, target
                              resolution, the runtime's features). Only the RTX 3060 12 GB has measurements (the
                              owner's reference); every other card gets values sized for its memory and says so;
                              an unknown adapter gets a general conservative profile and is asked to name the
                              configuration by hand.
    build(...)                all of it as one dict (the shape of GET /api/hardware/pc).

Nothing here starts a program or changes the PC. The texts are Russian, as the Cognac pages are.
"""
from __future__ import annotations

import importlib.util
import os
import re
import sys

VENDOR_IDS = {0x10DE: "nvidia", 0x1002: "amd", 0x1022: "amd", 0x8086: "intel"}
VENDOR_NAMES = {"nvidia": "NVIDIA", "amd": "AMD", "intel": "Intel", "other": "другой производитель"}
# NVML's architecture -> the class a recommendation is made for (the architecture, not the model number alone).
ARCH_CLASS = {"turing": "rtx20", "ampere": "rtx30", "ada": "rtx40", "blackwell": "rtx50"}
CC_ARCH = {"7.5": "turing", "8.6": "ampere", "8.7": "ampere", "8.9": "ada", "10.0": "blackwell", "12.0": "blackwell"}
CLASS_NAMES = {"rtx50": "GeForce RTX 50", "rtx40": "GeForce RTX 40", "rtx30": "GeForce RTX 30",
               "rtx20": "GeForce RTX 20", "rtx": "GeForce RTX (поколение не определено)",
               "nvidia": "NVIDIA без RTX", "radeon": "AMD Radeon", "arc": "Intel Arc",
               "integrated": "Встроенная графика", "software": "Программный адаптер", "unknown": "Неизвестный адаптер"}
ARCH_NAMES = {"turing": "Turing", "ampere": "Ampere", "ada": "Ada Lovelace", "blackwell": "Blackwell"}
RTX_CLASSES = ("rtx20", "rtx30", "rtx40", "rtx50", "rtx")
KIND_NAMES = {"discrete": "дискретная", "integrated": "встроенная", "software": "программная", "unknown": "тип не определён"}
UNKNOWN = "неизвестно"

# The outputs and render scales the Cognac runtime takes (backend/runtimes.py _VE_ALLOWED has the same lists; a test
# holds them together).
OUTPUTS = {"1080p": "1920x1080", "1440p": "2560x1440", "4k": "3840x2160"}
OUTPUT_NAMES = {"1920x1080": "1080p", "2560x1440": "1440p", "3840x2160": "4K", "1600x900": "900p"}
# A size the launch script takes and no Cognac runtime has (it passes over such a COGNAC_RESOLUTION, and the title
# keeps its own size): {size: the nearest one there is}. The pages offer it no more; a settings file of before that
# holds it still starts, and the player is told.
NEAREST_OUTPUT = {"1600x900": "1920x1080"}
SCALES = ("0.333", "0.375", "0.42", "0.45", "0.5", "0.58", "0.60", "0.667", "0.75", "1")
# The steps between the qualities a goal picks from. 0.60 belongs to the profile «RTX 3060 — 1440p RT».
GOAL_SCALES = tuple(scale for scale in SCALES if scale != "0.60")
CAPS = (25, 30, 40, 60, 120)
GOALS = ("smooth", "balance", "quality")
GOAL_NAMES = {"smooth": "Плавность", "balance": "Баланс", "quality": "Качество"}
# How many steps of GOAL_SCALES a goal takes off the quality value.
GOAL_STEPS = {"quality": 0, "balance": 1, "smooth": 2}

# The reference: the owner's RTX 3060 12 GB (D:\CognacEngine-3060, measured runs of December 2026). Nothing else has
# measurements; nothing else is ever called by this card's name.
REFERENCE_NAME = "RTX 3060 12 ГБ"
REFERENCE = {
    "1920x1080": {"profile": "clear", "scale": "0.667", "mips": "2048"},
    "2560x1440": {"profile": "metro", "scale": "0.667", "mips": "2560"},
}
# Sized by the card's OWN memory, quality goal: (profile, render scale, kept mips MiB, texture detail) for each
# output. Starting points, not measurements: the pages say so.
TIERS = (
    (15.0, "16+", {"1920x1080": ("clear", "0.667", "2560", "0"), "2560x1440": ("metro", "0.667", "2560", "0"),
                   "3840x2160": ("metro", "0.5", "2560", "0")}),
    (11.0, "12", {"1920x1080": ("clear", "0.667", "2048", "0"), "2560x1440": ("metro", "0.667", "2560", "0"),
                  "3840x2160": ("metro", "0.5", "2048", "0")}),
    (7.4, "8", {"1920x1080": ("clear", "0.667", "1536", "0"), "2560x1440": ("metro", "0.58", "1536", "0"),
                "3840x2160": ("balanced", "0.5", "1024", "1")}),
    (5.4, "6", {"1920x1080": ("balanced", "0.58", "1024", "0"), "2560x1440": ("balanced", "0.5", "1024", "1"),
                "3840x2160": ("performance", "0.333", "512", "1")}),
    (0.0, "4", {"1920x1080": ("performance", "0.5", "512", "1"), "2560x1440": ("performance", "0.42", "512", "1"),
                "3840x2160": ("performance", "0.333", "512", "2")}),
)
# The general conservative profile of an adapter nothing is known of.
GENERAL = {"1920x1080": ("performance", "0.5", "512", "1"), "2560x1440": ("performance", "0.42", "512", "1"),
           "3840x2160": ("performance", "0.333", "512", "2")}
PROFILE_NAMES = {"console": "По профилю консоли", "series-x-performance": "Series X Performance", "1440p-balanced": "1440p Balanced",
                 "1440p-quality": "1440p Quality", "rtx3060-1440p-rt": "RTX 3060 — 1440p RT",
                 "city-stable-20": "RTX 3060 — City Stable 20", "city-quality": "RTX 3060 — City Quality",
                 "city-performance": "RTX 3060 — City Performance", "city-smooth-40": "RTX 3060 — City Smooth 40",
                 "city-smooth-60": "RTX 3060 — City Smooth 60", "city-stable-25": "RTX 3060 — City Stable 25",
                 "rtx3060-1440p": "RTX 3060 Optimized 1440p", "rtx3060-1440p-quality": "RTX 3060 Optimized 1440p — Quality RT",
                 "street": "Город · 7 ГиБ", "metro": "Город · Metro", "clear": "City Clear", "quality": "Качество", "balanced": "Баланс",
                 "performance": "Производительность", "stable25": "Стабильные 25 FPS", "city": "City (прежний)",
                 "classic": "Classic (прежний)"}
TEXTURE_NAMES = {"0": "полные", "1": "на уровень ниже", "2": "на два уровня ниже"}
# What the card's memory holds at an output, roughly, before streamed textures (the play set of the title and the
# render targets): used only to say "short of memory" and propose coarser textures, never as a measurement.
NEED_VRAM_GB = {"1920x1080": 6.0, "2560x1440": 7.5, "3840x2160": 10.0}
NEED_RAM_GB = 16.0          # under this Series S swaps: said, never hidden
SERIES_S_COMMIT_GB = 27.0   # backend/hardware.py NEED_COMMIT_GB


# ---------------------------------------------------------------- small helpers

def _number(value: object) -> float | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return float(value) if value == value and abs(value) != float("inf") else None


def _int(value: object) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def _dict(value: object) -> dict:
    return value if isinstance(value, dict) else {}


def _list(value: object) -> list:
    return value if isinstance(value, list) else []


def vendor_of(vendor_id: object, name: str = "") -> str:
    """nvidia | amd | intel | other: from the PCI vendor id; from the name only when Windows gave no id."""
    if vendor_id in VENDOR_IDS:
        return VENDOR_IDS[vendor_id]
    if isinstance(vendor_id, int) and vendor_id:
        return "other"
    low = name.casefold()
    if "nvidia" in low or "geforce" in low or "quadro" in low:
        return "nvidia"
    if "amd" in low or "radeon" in low or low.startswith("ati "):
        return "amd"
    return "intel" if "intel" in low else "other"


def short_name(name: str) -> str:
    """The model as a label says it: "NVIDIA GeForce RTX 4060 Laptop GPU" -> "RTX 4060 Laptop GPU"."""
    text = re.sub(r"\((?:R|TM|C)\)", "", str(name or ""), flags=re.I)
    text = re.sub(r"^\s*(?:NVIDIA|AMD|ATI|Intel)\s+", "", text, flags=re.I)
    text = re.sub(r"^\s*GeForce\s+", "", text, flags=re.I)
    return re.sub(r"\s+", " ", text).strip()


def memory_gb(megabytes: object) -> int | float | None:
    """A card's memory as its box says it: 8188 MB -> 8, 12113 MB -> 12; under 1.5 GB to a tenth."""
    value = _number(megabytes)
    if value is None or value <= 0:
        return None
    return round(value / 1024) if value >= 1536 else round(value / 1024, 1)


def gb_text(value: object) -> str:
    number = _number(value)
    if number is None:
        return "—"
    return (f"{number:.0f}" if float(number).is_integer() else f"{number:.1f}".replace(".", ","))


def adapter_kind(name: str, vendor: str, dedicated_mb: float | None, shared_mb: float | None, uma: object,
                 software: bool) -> str:
    """discrete | integrated | software | unknown. Direct3D 12 says it itself (D3D12_FEATURE_ARCHITECTURE1.UMA: the
    adapter has no memory of its own); without that answer the vendor, the model's words and the memory sizes."""
    if software:
        return "software"
    if uma is True:
        return "integrated"
    if uma is False:
        return "discrete"
    low = name.casefold()
    if vendor == "nvidia":
        return "discrete"
    if vendor == "intel":
        return "discrete" if re.search(r"\barc\b.*\b[ab]\d{3}", low) else "integrated"
    if vendor == "amd":
        if re.search(r"\brx\s?\d{3,4}", low) or "radeon pro w" in low or "firepro" in low:
            return "discrete"
        if re.search(r"\b\d{3}m\b", low) or re.search(r"radeon\s*(?:\(tm\)\s*)?(?:rx\s*)?(?:vega\s*\d*\s*)?graphics", low):
            return "integrated"
    if dedicated_mb is not None:
        if dedicated_mb < 1024 and (shared_mb or 0) > dedicated_mb:
            return "integrated"
        if dedicated_mb >= 2048:
            return "discrete"
    return "unknown"


def gpu_class(vendor: str, name: str, kind: str, architecture: str | None) -> tuple[str, str]:
    """(class, how it was told): the class a recommendation is made for. An NVIDIA card's generation is its NVML
    architecture; its model number only when NVML did not answer ("name")."""
    if kind in ("software", "integrated"):
        return kind, "dxgi"
    if vendor == "nvidia":
        if re.search(r"\bRTX\b", name, re.I) is None:
            return "nvidia", "name"
        if architecture in ARCH_CLASS:
            return ARCH_CLASS[architecture], "nvml"
        match = re.search(r"\bRTX\s*A?(\d)0\d\d", name, re.I)
        found = {"2": "rtx20", "3": "rtx30", "4": "rtx40", "5": "rtx50"}.get(match.group(1)) if match else None
        return found or "rtx", "name"
    if vendor == "amd":
        return "radeon", "vendor"
    if vendor == "intel":
        return "arc", "vendor"
    return "unknown", "none"


def is_reference(adapter: dict | None) -> bool:
    """The one card with measurements: a desktop GeForce RTX 3060 with its 12 GB."""
    if not adapter or adapter.get("class") != "rtx30" or adapter.get("laptop"):
        return False
    vram = _number(adapter.get("vram_gb"))
    return (re.search(r"\bRTX\s*3060\b(?!\s*Ti)", str(adapter.get("name") or ""), re.I) is not None
            and vram is not None and vram >= 11)


# ---------------------------------------------------------------- the adapters

def adapter_id(vendor_id: object, device_id: object, subsys_id: object, ordinal: int) -> str:
    """vendor:device:subsystem and the place among adapters of that same triple (a LUID lasts one Windows session,
    so it is kept as a field, not as the key a choice is remembered by)."""
    return "pci-%04x-%04x-%08x-%d" % (_int(vendor_id) or 0, _int(device_id) or 0, _int(subsys_id) or 0, ordinal)


def _nvml_for(vendor_id: object, device_id: object, name: str, devices: list, taken: set) -> dict:
    want = ((_int(device_id) or 0) << 16) | (_int(vendor_id) or 0)
    for index, device in enumerate(devices):
        if index not in taken and isinstance(device, dict) and device.get("pci_device_id") == want and want:
            taken.add(index)
            return device
    low = name.casefold()
    for index, device in enumerate(devices):
        if (index not in taken and isinstance(device, dict) and device.get("pci_device_id") is None
                and str(device.get("name") or "").casefold() == low):
            taken.add(index)
            return device
    return {}


def adapters_of(raw: dict | None, facts: dict | None = None) -> list[dict]:
    """Every adapter of this PC, hardware ones first as Windows lists them. From the probe's DXGI answer; from the
    registry's list (facts["gpus"]) while there is none: then nothing is known of shared memory or ids, and it is
    said (source "registry")."""
    raw, facts = _dict(raw), _dict(facts)
    dxgi, nvml, power = _dict(raw.get("dxgi")), _dict(raw.get("nvml")), _dict(raw.get("power"))
    entries = [a for a in _list(dxgi.get("adapters")) if isinstance(a, dict)]
    devices = [d for d in _list(nvml.get("devices")) if isinstance(d, dict)]
    battery = power.get("battery")
    found, seen, taken = [], {}, set()
    for position, entry in enumerate(entries):
        name = str(entry.get("name") or "").strip()
        software = bool(entry.get("software"))
        triple = (_int(entry.get("vendor_id")) or 0, _int(entry.get("device_id")) or 0, _int(entry.get("subsys_id")) or 0)
        ordinal = seen.get(triple, 0)
        seen[triple] = ordinal + 1
        vendor = vendor_of(entry.get("vendor_id"), name)
        d3d = _dict(entry.get("d3d12"))
        device = _nvml_for(entry.get("vendor_id"), entry.get("device_id"), name, devices, taken) if vendor == "nvidia" else {}
        dedicated, shared = _number(entry.get("dedicated_vram_mb")), _number(entry.get("shared_memory_mb"))
        kind = adapter_kind(name, vendor, dedicated, shared, d3d.get("uma"), software)
        architecture = device.get("architecture") or CC_ARCH.get(str(device.get("compute_capability") or ""))
        cls, cls_source = gpu_class(vendor, name, kind, architecture)
        # The card's OWN memory: NVML's total for an NVIDIA card, else DXGI's DedicatedVideoMemory. Never the shared.
        own_mb = _number(device.get("memory_total_mb")) or dedicated
        laptop_name = re.search(r"\blaptop\b|\bmobile\b|\bmax-q\b", name, re.I) is not None
        found.append({
            "id": adapter_id(*triple, ordinal), "index": _int(entry.get("index")) if _int(entry.get("index")) is not None else position,
            "luid": entry.get("luid") if isinstance(entry.get("luid"), str) else None,
            "name": name, "model": short_name(name), "vendor": vendor, "vendor_name": VENDOR_NAMES[vendor],
            "vendor_id": _int(entry.get("vendor_id")), "device_id": _int(entry.get("device_id")),
            "subsys_id": _int(entry.get("subsys_id")), "revision": _int(entry.get("revision")),
            "kind": kind, "kind_name": KIND_NAMES[kind], "class": cls, "class_name": CLASS_NAMES[cls],
            "class_source": cls_source,
            "dedicated_mb": int(dedicated) if dedicated is not None else None,
            "shared_mb": int(shared) if shared is not None else None,
            "vram_mb": int(own_mb) if own_mb else None, "vram_gb": memory_gb(own_mb),
            "vram_source": "nvml" if device.get("memory_total_mb") else ("dxgi" if dedicated is not None else None),
            "driver": entry.get("driver_nvidia") or (nvml.get("driver") if vendor == "nvidia" else None)
            or entry.get("driver_umd"),
            "driver_windows": entry.get("driver_umd"),
            "architecture": architecture, "architecture_name": ARCH_NAMES.get(architecture),
            "laptop": True if laptop_name or battery is True else (False if battery is False else None),
            "outputs": len(_list(entry.get("outputs"))),
            "d3d12": {"feature_level": d3d.get("feature_level"), "shader_model": d3d.get("shader_model"),
                      "mesh_shaders": d3d.get("mesh_shader_tier"), "raytracing_tier": d3d.get("raytracing_tier"),
                      "error": d3d.get("error")} if d3d else None,
            "source": "dxgi",
        })
    if not entries:
        for position, card in enumerate(c for c in _list(facts.get("gpus")) if isinstance(c, dict)):
            name = str(card.get("name") or "").strip()
            if not name:
                continue
            vendor = vendor_of(None, name)
            kind = adapter_kind(name, vendor, None, None, None, "basic render" in name.casefold())
            cls, cls_source = gpu_class(vendor, name, kind, None)
            size = _number(card.get("vram_gb"))
            # The registry's size of an integrated adapter is what its driver wrote there, not memory of its own.
            own_mb = size * 1024 if size and kind != "integrated" else None
            found.append({
                "id": "reg-%d" % position, "index": position, "luid": None, "name": name, "model": short_name(name),
                "vendor": vendor, "vendor_name": VENDOR_NAMES[vendor], "vendor_id": None, "device_id": None,
                "subsys_id": None, "revision": None, "kind": kind, "kind_name": KIND_NAMES[kind], "class": cls,
                "class_name": CLASS_NAMES[cls], "class_source": cls_source,
                "dedicated_mb": int(own_mb) if own_mb else None, "shared_mb": None,
                "vram_mb": int(own_mb) if own_mb else None, "vram_gb": memory_gb(own_mb),
                "vram_source": "registry" if own_mb else None,
                "driver": card.get("driver_nvidia") or card.get("driver") or None, "driver_windows": card.get("driver") or None,
                "architecture": None, "architecture_name": None,
                "laptop": True if re.search(r"\blaptop\b|\bmobile\b|\bmax-q\b", name, re.I) else None,
                "outputs": None, "d3d12": None, "source": "registry",
            })
    return found


def hardware_adapters(adapters: list[dict]) -> list[dict]:
    return [a for a in adapters if a.get("kind") != "software"]


def default_adapter(adapters: list[dict]) -> dict | None:
    """The adapter a calculation starts from when the player chose none: a discrete one before an integrated one, an
    RTX card first, then the most memory of its own. (The runtime itself asks Windows for the high-performance
    adapter: EnumAdapterByGpuPreference; which one it took is read from its log.)"""
    cards = hardware_adapters(adapters)
    if not cards:
        return None

    def rank(card: dict):
        return (card.get("kind") == "discrete", card.get("class") in RTX_CLASSES, card.get("vram_mb") or 0,
                -(card.get("index") or 0))
    return max(cards, key=rank)


def find_adapter(adapters: list[dict], wanted: object) -> dict | None:
    return next((a for a in adapters if wanted and a.get("id") == wanted and a.get("kind") != "software"), None)


# ---------------------------------------------------------------- a configuration named by hand

# For "Подбор настроек" when the player's card is not the one detected, or is not detected at all: (name, class, the
# sizes of its own memory it was sold with, GB; the first is the usual one). The class and the memory are what the
# calculation takes; the list only saves looking them up. A card that is not here is named by class and memory.
MANUAL_CARDS = (
    ("NVIDIA GeForce RTX 5090", "rtx50", (32,)), ("NVIDIA GeForce RTX 5080", "rtx50", (16,)),
    ("NVIDIA GeForce RTX 5070 Ti", "rtx50", (16,)), ("NVIDIA GeForce RTX 5070", "rtx50", (12,)),
    ("NVIDIA GeForce RTX 5060 Ti", "rtx50", (16, 8)), ("NVIDIA GeForce RTX 5060", "rtx50", (8,)),
    ("NVIDIA GeForce RTX 4090", "rtx40", (24,)), ("NVIDIA GeForce RTX 4080 SUPER", "rtx40", (16,)),
    ("NVIDIA GeForce RTX 4080", "rtx40", (16,)), ("NVIDIA GeForce RTX 4070 Ti SUPER", "rtx40", (16,)),
    ("NVIDIA GeForce RTX 4070 Ti", "rtx40", (12,)), ("NVIDIA GeForce RTX 4070 SUPER", "rtx40", (12,)),
    ("NVIDIA GeForce RTX 4070", "rtx40", (12,)), ("NVIDIA GeForce RTX 4060 Ti", "rtx40", (8, 16)),
    ("NVIDIA GeForce RTX 4060", "rtx40", (8,)),
    ("NVIDIA GeForce RTX 3090", "rtx30", (24,)), ("NVIDIA GeForce RTX 3080 Ti", "rtx30", (12,)),
    ("NVIDIA GeForce RTX 3080", "rtx30", (10, 12)), ("NVIDIA GeForce RTX 3070 Ti", "rtx30", (8,)),
    ("NVIDIA GeForce RTX 3070", "rtx30", (8,)), ("NVIDIA GeForce RTX 3060 Ti", "rtx30", (8,)),
    ("NVIDIA GeForce RTX 3060", "rtx30", (12, 8)), ("NVIDIA GeForce RTX 3050", "rtx30", (8, 6)),
    ("NVIDIA GeForce RTX 2080 Ti", "rtx20", (11,)), ("NVIDIA GeForce RTX 2080 SUPER", "rtx20", (8,)),
    ("NVIDIA GeForce RTX 2070 SUPER", "rtx20", (8,)), ("NVIDIA GeForce RTX 2060 SUPER", "rtx20", (8,)),
    ("NVIDIA GeForce RTX 2060", "rtx20", (6, 12)),
    ("NVIDIA GeForce GTX 1660 SUPER", "nvidia", (6,)), ("NVIDIA GeForce GTX 1080 Ti", "nvidia", (11,)),
    ("AMD Radeon RX 7900 XTX", "radeon", (24,)), ("AMD Radeon RX 7900 XT", "radeon", (20,)),
    ("AMD Radeon RX 7800 XT", "radeon", (16,)), ("AMD Radeon RX 7700 XT", "radeon", (12,)),
    ("AMD Radeon RX 7600 XT", "radeon", (16,)), ("AMD Radeon RX 7600", "radeon", (8,)),
    ("AMD Radeon RX 6800 XT", "radeon", (16,)), ("AMD Radeon RX 6700 XT", "radeon", (12,)),
    ("AMD Radeon RX 6600 XT", "radeon", (8,)), ("AMD Radeon RX 6600", "radeon", (8,)),
    ("Intel Arc B580", "arc", (12,)), ("Intel Arc B570", "arc", (10,)), ("Intel Arc A770", "arc", (16, 8)),
    ("Intel Arc A750", "arc", (8,)),
)
MANUAL_CLASSES = ("rtx50", "rtx40", "rtx30", "rtx20", "nvidia", "radeon", "arc", "integrated", "unknown")
MANUAL_VRAM = (2, 3, 4, 6, 8, 10, 11, 12, 16, 20, 24, 32)
MANUAL_RAM = (8, 12, 16, 24, 32, 48, 64)
MANUAL_CPUS = ((4, 4), (4, 8), (6, 6), (6, 12), (8, 8), (8, 16), (10, 16), (12, 24), (16, 32))     # cores, threads
CLASS_VENDOR = {"rtx50": "nvidia", "rtx40": "nvidia", "rtx30": "nvidia", "rtx20": "nvidia", "rtx": "nvidia",
                "nvidia": "nvidia", "radeon": "amd", "arc": "intel", "integrated": "other", "unknown": "other"}


def manual_adapter(card: object = None, cls: object = None, vram_gb: object = None) -> dict:
    """An adapter as the player names it by hand, in the shape adapters_of gives: `card` one of MANUAL_CARDS' names,
    or («Моей модели нет») `cls` one of MANUAL_CLASSES; `vram_gb` its own memory. Marked source "manual": the pages
    keep showing the detected hardware beside it."""
    known = {name: (card_class, sizes) for name, card_class, sizes in MANUAL_CARDS}
    if card in known:
        cls, sizes = known[card]
        name = str(card)
        memory = _number(vram_gb) if _number(vram_gb) in sizes else float(sizes[0])
    else:
        cls = cls if cls in MANUAL_CLASSES else "unknown"
        name = {"integrated": "Встроенная графика", "unknown": "Неизвестная видеокарта"}.get(cls, CLASS_NAMES[cls])
        memory = _number(vram_gb) if _number(vram_gb) in MANUAL_VRAM else None
    kind = "integrated" if cls == "integrated" else ("unknown" if cls == "unknown" else "discrete")
    if kind != "discrete":
        memory = None
    vendor = CLASS_VENDOR[cls]
    return {"id": "manual", "index": None, "luid": None, "name": name, "model": short_name(name), "vendor": vendor,
            "vendor_name": VENDOR_NAMES[vendor], "vendor_id": None, "device_id": None, "subsys_id": None,
            "revision": None, "kind": kind, "kind_name": KIND_NAMES[kind], "class": cls, "class_name": CLASS_NAMES[cls],
            "class_source": "manual", "dedicated_mb": int(memory * 1024) if memory else None, "shared_mb": None,
            "vram_mb": int(memory * 1024) if memory else None, "vram_gb": int(memory) if memory else None,
            "vram_source": "manual" if memory else None, "driver": None, "driver_windows": None,
            "architecture": None, "architecture_name": None, "laptop": None, "outputs": None, "d3d12": None,
            "source": "manual"}


# ---------------------------------------------------------------- the runtime's own log

_ANSI = re.compile(r"\x1b\[[0-9;]*m")
_GPU_LINE = re.compile(r"^gpu\s+(?P<name>.+?) \(vendor 0x(?P<vendor>[0-9a-f]+), device 0x(?P<device>[0-9a-f]+)\)"
                       r"(?:, driver (?P<driver>[^,(]+?)(?: \(NVIDIA (?P<nvidia>[\d.]+)\))?)?"
                       r"(?:, (?P<mb>\d+) MB of its own memory)?(?:,|$)", re.I | re.M)
_FG_LINE = re.compile(r"^dlss\s+frame generation by (?P<who>\w+) (?P<state>available|not there)(?::\s*(?P<why>.*))?$",
                      re.I | re.M)
_UP_LINE = re.compile(r"^dlss\s+(?P<who>DLSS|FSR|XeSS|DittoSR)(?P<gone> not there)?:\s*(?P<why>.*)$", re.M)
# Further down, once the title makes its picture: which upscaler it was given and the first frame it upscaled.
_UP_MADE = re.compile(r"upscaler: the title made its FidelityFX context upscaler=\"(?P<name>[^\"]*)\".*?"
                      r"max_render=(?P<render>\d+x\d+) max_upscale=(?P<upscale>\d+x\d+)")
_UP_FIRST = re.compile(r"upscaler: the title's first upscaler dispatch render=(?P<render>\d+x\d+) "
                       r"upscale=(?P<upscale>\d+x\d+).*?upscaler=\"(?P<name>[^\"]*)\"")


# The first words of the lines Cognac Next writes for Frame Warp and Neural Rendering (`frame warp ...`,
# `neural ...`): "switched off" is no fault (the feature was not asked for), "refused" is one (asked for, not run).
FEATURE_WORDS = (("not there: switched off", "off"), ("not there: refused", "refused"),
                 ("available: asked for", "asked"), ("available: initialised", "initialised"),
                 ("available: working", "working"))
FEATURE_NAMES = {"frame-warp": "Reflex 2 Frame Warp", "neural-rendering": "DLSS 5 Neural Rendering"}


def parse_log(text: str | None) -> dict | None:
    """What the header of the runtime's log says of that session; None when it is not such a log. {build, gpu: {name,
    vendor_id, device_id, driver, vram_mb} | None, switches: {NAME: value}, console, resolution, upscalers:
    {dlss|fsr|xess|dittosr: {available, text}}, frame_generation: {dlss|fsr|mvfg|...: {available, max, text}},
    features: {name: text} (the runtime's own line for frame warp and for neural rendering, the LAST one of each:
    Cognac Next writes several as a session goes on, and the last is the final state), feature_states: {name:
    {state ("off" | "refused" | "asked" | "initialised" | "working" | "other"), text}} (FEATURE_WORDS),
    upscaler: {made: {name, render, upscale} | None, first: {name, render, upscale} | None} (the upscaler the title
    was given and the first frame it upscaled: no `first` in a session that reached the game means the picture was
    not upscaled by DLSS or FSR), lines}."""
    if not text:
        return None
    text = _ANSI.sub("", text)
    if "Cognac build" not in text and re.search(r"^gpu\s", text, re.M) is None:
        return None
    out: dict = {"build": None, "gpu": None, "switches": {}, "console": None, "resolution": None, "upscalers": {},
                 "frame_generation": {}, "features": {}, "upscaler": {"made": None, "first": None},
                 "lines": text.count("\n")}
    for key, pattern in (("made", _UP_MADE), ("first", _UP_FIRST)):
        found = pattern.search(text)
        if found:
            out["upscaler"][key] = {"name": found.group("name"), "render": found.group("render"),
                                    "upscale": found.group("upscale")}
    build = re.search(r"^Cognac build\s+(\S+)", text, re.M)
    out["build"] = build.group(1) if build else None
    gpu = _GPU_LINE.search(text)
    if gpu:
        out["gpu"] = {"name": gpu.group("name").strip(), "vendor_id": int(gpu.group("vendor"), 16),
                      "device_id": int(gpu.group("device"), 16),
                      "driver": gpu.group("nvidia") or (gpu.group("driver") or "").strip() or None,
                      "driver_windows": (gpu.group("driver") or "").strip() or None,
                      "vram_mb": int(gpu.group("mb")) if gpu.group("mb") else None}
    launch = re.search(r"^launch\s+(.*)$", text, re.M)
    if launch:
        out["switches"] = dict(re.findall(r"\b(COGNAC_[A-Z0-9_]+)=(\S*)", launch.group(1)))
        console = re.search(r"--console (series-[sx])", launch.group(1))
        out["console"] = console.group(1) if console else "series-x"
    size = re.search(r"^resolution\s+.*?(\d{3,5}x\d{3,5})", text, re.M)
    out["resolution"] = size.group(1) if size else None
    for match in _UP_LINE.finditer(text):
        out["upscalers"][match.group("who").lower()] = {"available": not match.group("gone"),
                                                         "text": match.group("why").strip()[:300]}
    for match in _FG_LINE.finditer(text):
        why = (match.group("why") or "").strip()
        most = re.search(r"\((\d)x\)", why)
        out["frame_generation"][match.group("who").lower()] = {
            "available": match.group("state").lower() == "available", "max": int(most.group(1)) if most else None,
            "text": why[:300]}
    events = re.findall(r"^city-dlss-fg[ \t]+(presented-extra|no-extra)[ \t]*\r?$", text, re.M)
    if events:
        out["frame_generation"]["streamline"] = {
            "presented": events[-1] == "presented-extra", "available": events[-1] == "presented-extra",
            "max": None, "text": events[-1]}
    out["feature_states"] = {}
    for name, pattern in (("frame-warp", r"^(?:frame warp|warp)\s+(.*)$"), ("neural-rendering", r"^(?:neural|dlss nr)\s+(.*)$")):
        lines = re.findall(pattern, text, re.I | re.M)
        if lines:
            last = lines[-1].strip()[:300]
            out["features"][name] = last
            state = next((word for start, word in FEATURE_WORDS if last.casefold().startswith(start)), "other")
            out["feature_states"][name] = {"state": state, "text": last}
    return out


def read_log_head(path: str, limit: int = 2 * 1024 * 1024) -> str | None:
    try:
        with open(path, "rb") as f:
            return f.read(limit).decode("utf-8", "replace")
    except OSError:
        return None


def used_adapter(log: dict | None, adapters: list[dict], log_path: str | None = None, when: float | None = None) -> dict:
    """The adapter Cognac.exe really used in its last session, apart from the detected ones. `known` False when no
    log says it: the page then shows "неизвестно"."""
    gpu = _dict(_dict(log).get("gpu"))
    if not gpu:
        return {"known": False, "text": UNKNOWN,
                "why": "журнала последнего запуска нет или в нём нет строки об адаптере" if not log
                else "в журнале последнего запуска нет строки об адаптере",
                "log": log_path, "when": when}
    same = [a for a in adapters if a.get("vendor_id") == gpu["vendor_id"] and a.get("device_id") == gpu["device_id"]]
    if not same:
        same = [a for a in adapters if a.get("vendor_id") is None and a.get("name", "").casefold() == gpu["name"].casefold()]
    return {"known": True, "name": gpu["name"], "model": short_name(gpu["name"]), "vendor_id": gpu["vendor_id"],
            "device_id": gpu["device_id"], "driver": gpu.get("driver"), "vram_mb": gpu.get("vram_mb"),
            "vram_gb": memory_gb(gpu.get("vram_mb")), "matches": [a["id"] for a in same],
            "text": gpu["name"], "log": log_path, "when": when, "build": _dict(log).get("build")}


# ---------------------------------------------------------------- the screen and the drives

def pick_display(displays: list, wanted: object = None) -> dict | None:
    """The selected monitor: the one asked for by its device name, else the primary one, else the first."""
    screens = [d for d in _list(displays) if isinstance(d, dict) and d.get("width") and d.get("height")]
    if not screens:
        return None
    chosen = next((d for d in screens if wanted and d.get("device") == wanted), None)
    chosen = chosen or next((d for d in screens if d.get("primary")), screens[0])
    return {"device": chosen.get("device"), "monitor": chosen.get("monitor"), "width": chosen.get("width"),
            "height": chosen.get("height"), "refresh_hz": chosen.get("refresh_hz"), "primary": bool(chosen.get("primary")),
            "selected": bool(wanted and chosen.get("device") == wanted)}


def output_for(display: dict | None) -> str | None:
    """The runtime's output size that fits the monitor: the largest of 1080p, 1440p and 4K not above it."""
    if not display:
        return None
    width, height = _number(display.get("width")) or 0, _number(display.get("height")) or 0
    if width < height:
        width, height = height, width
    best = None
    for output in ("1920x1080", "2560x1440", "3840x2160"):
        w, h = (int(part) for part in output.split("x"))
        if w <= width and h <= height:
            best = output
    return best or "1920x1080"


def normal_output(target: object) -> str | None:
    text = str(target or "").strip().lower().replace("×", "x")
    return OUTPUTS.get(text) or (text if text in OUTPUT_NAMES else None)


def output_missing(output: object) -> str | None:
    """What a page says of an output no runtime has (NEAREST_OUTPUT), with the nearest one; None for any other."""
    nearest = NEAREST_OUTPUT.get(str(output or ""))
    if nearest is None:
        return None
    return (f"Размера вывода {str(output).replace('x', '×')} нет ни у одного рантайма Cognac: игра запустится со своим "
            f"размером. Ближайший из доступных — {nearest.replace('x', '×')}.")


def cap_for(wanted: object, refresh: object = None) -> int:
    """The runtime's frame cap for a wish: the nearest of its own (25, 30, 40, 60, 120) not above it; 60 without a
    wish, or the largest not above the monitor's refresh rate when that is lower."""
    want = _number(wanted)
    hz = _number(refresh)
    if want is None:
        want = 60.0 if not hz or hz >= 60 else hz
    fits = [cap for cap in CAPS if cap <= want]
    return max(fits) if fits else CAPS[0]


# ---------------------------------------------------------------- the capability checks

def _check(ident: str, label: str, state: str, text: str, source: str = "") -> dict:
    return {"id": ident, "label": label, "state": state, "text": text, "source": source,
            "state_text": {"yes": "есть", "no": "недоступно", "unknown": UNKNOWN}[state],
            "manual": state == "unknown"}


def checks(adapter: dict | None, runtime: dict | None, log: dict | None, used: dict | None = None) -> list[dict]:
    """The capability checks, each apart: a GPU, Direct3D 12, and DLSS, FSR, XeSS, Reflex and frame generation IN THE
    ACTIVE RUNTIME. "unknown" is said as unknown (and the manual choice is offered), never guessed."""
    runtime, log = _dict(runtime), _dict(log)
    rows = []
    if adapter:
        rows.append(_check("gpu", "Видеокарта", "yes", f"{adapter['name']} · {adapter['kind_name']}", adapter["source"]))
    else:
        rows.append(_check("gpu", "Видеокарта", "no", "Windows не сообщила ни об одном аппаратном адаптере.", "dxgi"))
    d3d = _dict((adapter or {}).get("d3d12"))
    if d3d.get("feature_level"):
        rows.append(_check("d3d12", "Direct3D 12", "yes",
                           f"уровень {str(d3d['feature_level']).replace('_', '.')}"
                           + (f", шейдерная модель {d3d['shader_model']}" if d3d.get("shader_model") else ""), "d3d12"))
    elif d3d.get("error"):
        rows.append(_check("d3d12", "Direct3D 12", "no", f"устройство не создаётся: {d3d['error']}", "d3d12"))
    else:
        rows.append(_check("d3d12", "Direct3D 12", "unknown",
                           "адаптер не опрошен через Direct3D 12 (данные из реестра): нажмите «Обновить данные»"
                           if adapter else "нет адаптера", "d3d12"))
    if not runtime.get("active"):
        why = "активный рантайм не Cognac: его возможности лаунчер не читает, выберите вручную"
        rows += [_check(i, n, "unknown", why, "runtime") for i, n in (
            ("dlss", "DLSS"), ("fsr", "FSR"), ("xess", "XeSS"), ("reflex", "Reflex"), ("fg", "Генерация кадров"))]
        return rows
    files, upscalers, declared = _dict(runtime.get("files")), _list(runtime.get("upscalers")), _list(runtime.get("features"))
    seen = _dict(log.get("upscalers"))
    same_card = bool(used and used.get("known") and adapter and adapter["id"] in (used.get("matches") or []))
    cls = (adapter or {}).get("class")

    # DLSS: the runtime's mode, its library, an RTX card; the last session's own word when it ran on this card.
    if "dlss" not in upscalers:
        rows.append(_check("dlss", "DLSS", "no", "в активном рантайме нет режима DLSS", "runtime"))
    elif adapter and cls not in RTX_CLASSES:
        rows.append(_check("dlss", "DLSS", "no", f"нужна видеокарта GeForce RTX, выбрана {adapter['model']}", "adapter"))
    elif not files.get("dlss"):
        rows.append(_check("dlss", "DLSS", "no", "в рантайме нет bin\\dlss\\nvngx_dlss.dll: установите на странице «Компоненты»", "files"))
    elif same_card and "dlss" in seen:
        rows.append(_check("dlss", "DLSS", "yes" if seen["dlss"]["available"] else "no",
                           ("последний запуск: " + seen["dlss"]["text"])[:220], "log"))
    elif adapter:
        rows.append(_check("dlss", "DLSS", "yes", "режим рантайма, библиотека и карта RTX на месте; запуском на этой карте не проверено", "files"))
    else:
        rows.append(_check("dlss", "DLSS", "unknown", "видеокарта не определена", "adapter"))

    if "fsr" not in upscalers:
        rows.append(_check("fsr", "FSR", "no", "в активном рантайме нет режима FSR", "runtime"))
    elif not files.get("fsr"):
        rows.append(_check("fsr", "FSR", "no", "в рантайме нет bin\\fsr\\amd_fidelityfx_loader_dx12.dll: установите на странице «Компоненты»", "files"))
    elif same_card and "fsr" in seen:
        rows.append(_check("fsr", "FSR", "yes" if seen["fsr"]["available"] else "no",
                           ("последний запуск: " + seen["fsr"]["text"])[:220], "log"))
    else:
        rows.append(_check("fsr", "FSR", "yes", "режим рантайма и библиотеки на месте; работает на любой карте Direct3D 12", "files"))

    if "xess" in upscalers or "xess" in declared:
        rows.append(_check("xess", "XeSS", "yes" if files.get("xess") else "no",
                           "режим рантайма и библиотека на месте" if files.get("xess") else "нет bin\\xess\\libxess.dll", "files"))
    else:
        rows.append(_check("xess", "XeSS", "no",
                           "в активном рантайме нет режима XeSS (масштабирование: "
                           + ", ".join(u.upper() for u in upscalers if u != "off") + ")", "runtime"))

    if not runtime.get("reflex"):
        rows.append(_check("reflex", "Reflex", "no", "в активном рантайме нет параметра Reflex", "runtime"))
    elif adapter and adapter["vendor"] != "nvidia":
        rows.append(_check("reflex", "Reflex", "no", f"NVIDIA Reflex работает только на картах NVIDIA, выбрана {adapter['model']}", "adapter"))
    elif adapter:
        rows.append(_check("reflex", "Reflex", "yes",
                           "параметр reflex рантайма (файл пресета): сейчас " + str(runtime["reflex"]), "runtime"))
    else:
        rows.append(_check("reflex", "Reflex", "unknown", "видеокарта не определена", "adapter"))

    multipliers = [m for m in _list(runtime.get("fg")) if m != "off"]
    made = _dict(log.get("frame_generation"))
    if not multipliers:
        rows.append(_check("fg", "Генерация кадров", "no", "в активном рантайме нет генерации кадров", "runtime"))
    else:
        text = "множители рантайма: " + ", ".join(m.replace("x", "×") for m in multipliers)
        if same_card and made:
            text += "; последний запуск: " + ", ".join(
                f"{who.upper()} — {'до ' + str(info['max']) + '×' if info['available'] and info.get('max') else ('есть' if info['available'] else 'нет')}"
                for who, info in sorted(made.items()))
        else:
            text += "; запуском на этой карте не проверено"
        rows.append(_check("fg", "Генерация кадров", "yes", text, "log" if same_card and made else "runtime"))
    return rows


# ---------------------------------------------------------------- the one recommendation

def tier_of(vram_gb: object) -> tuple[str, dict] | None:
    value = _number(vram_gb)
    if value is None:
        return None
    for least, name, table in TIERS:
        if value >= least:
            return name, table
    return None


def _step_down(scale: str, steps: int) -> str:
    index = GOAL_SCALES.index(scale) if scale in GOAL_SCALES else GOAL_SCALES.index("0.5")
    return GOAL_SCALES[max(0, index - steps)]


def recommend(adapter: dict | None, ram_gb: object = None, target: object = None, runtime: dict | None = None,
              goal: str = "quality", fps_cap: object = None, display: dict | None = None,
              cpu_threads: object = None) -> dict:
    """The recommendation for one adapter: {label, basis ("reference" | "memory" | "general"), measured, adapter,
    class, vram_gb, output, values (the Cognac settings to set), reasons [{key, text, tone}], warnings, prompt,
    legacy_profile}. A pure function of the adapter's class, its OWN memory, the RAM, the target output and what the
    active runtime has; `goal` and `fps_cap` are the player's wishes on the "Подбор настроек" page. The frame cap is
    a target, never a measurement."""
    runtime = _dict(runtime)
    goal = goal if goal in GOALS else "quality"
    output = normal_output(target) or output_for(display) or "1920x1080"
    outputs = _list(runtime.get("outputs")) or list(OUTPUT_NAMES)
    unknown = output_missing(output)
    output = NEAREST_OUTPUT.get(output, output)
    if output not in outputs:
        output = "1920x1080"
    upscalers = _list(runtime.get("upscalers")) or ["dlss", "fsr", "off"]
    profiles = _list(runtime.get("profiles")) or list(PROFILE_NAMES)
    reasons: list[dict] = []
    warnings: list[str] = []
    prompt = None

    def say(key: str, text: str, tone: str | None = None) -> None:
        reasons.append({"key": key, "text": text, "tone": tone})

    if unknown:
        say("output", unknown, "warn")
    cls = (adapter or {}).get("class")
    vram = _number((adapter or {}).get("vram_gb"))
    kind = (adapter or {}).get("kind")
    model = (adapter or {}).get("model") or ""
    known = bool(adapter) and cls not in (None, "unknown", "software") and kind in ("discrete", "integrated")
    if is_reference(adapter) and output in REFERENCE:
        basis = "reference"
        entry = REFERENCE[output]
        profile, scale, mips, textures = entry["profile"], entry["scale"], entry["mips"], "0"
        label = f"Рекомендуется для {model} · {gb_text(vram)} ГБ"
        say("basis", f"Эталон {REFERENCE_NAME}: значения измерены на ПК владельца при {OUTPUT_NAMES[output]}.", "ok")
    elif known and kind == "discrete" and vram is not None:
        basis = "memory"
        tier_name, table = tier_of(vram)
        profile, scale, mips, textures = table[output]
        label = f"Рекомендуется для {model} · {gb_text(vram)} ГБ"
        if is_reference(adapter):
            say("basis", f"Для {REFERENCE_NAME} измерены 1080p и 1440p; для {OUTPUT_NAMES[output]} замеров нет: значения "
                         f"подобраны по объёму памяти ({gb_text(vram)} ГБ), это отправная точка.", "warn")
        else:
            say("basis", f"Значения подобраны по классу карты ({CLASS_NAMES[cls]}) и её собственной памяти "
                         f"({gb_text(vram)} ГБ) для {OUTPUT_NAMES[output]}. Замеров для этой карты нет: это отправная точка.",
                "warn")
    elif known and kind == "integrated":
        basis = "memory"
        profile, scale, mips, textures = GENERAL[output]
        label = f"Рекомендуется для {model} · встроенная графика"
        say("basis", "Встроенная графика не имеет собственной видеопамяти: общая память системы не считается "
                     "видеопамятью, выбран самый лёгкий набор.", "warn")
        warnings.append("Игра рассчитана на дискретную видеокарту: на встроенной графике она может не запуститься "
                        "или работать очень медленно.")
    else:
        basis = "general"
        profile, scale, mips, textures = GENERAL[output]
        label = "Общий осторожный профиль"
        prompt = ("Видеокарта не распознана или объём её памяти неизвестен. Укажите конфигурацию вручную "
                  "(видеокарта, память, процессор, ОЗУ) на вкладке «Подбор настроек»: расчёт станет точнее.")
        say("basis", "Адаптер неизвестен: выбран общий осторожный набор, который подходит слабой карте.", "warn")

    # The player's goal: a lower render scale for balance and smoothness (never a smaller or larger output).
    steps = GOAL_STEPS[goal]
    if steps:
        lower = _step_down(scale, steps)
        if lower != scale:
            say("scale", f"Цель «{GOAL_NAMES[goal]}»: масштаб рендера {scale.replace('.', ',')} → {lower.replace('.', ',')} "
                         f"(меньше нагрузка на видеокарту, разрешение вывода то же).")
            scale = lower
    if goal == "smooth" and profile in ("clear", "quality"):
        profile = "balanced"
        say("profile", "Цель «Плавность»: набор эффектов «Баланс» вместо City Clear (легче тени, вода и свет).")
    if profile not in profiles:
        fallback = next((p for p in ("clear", "balanced", "performance", "quality") if p in profiles), profiles[0])
        say("profile", f"Профиля «{PROFILE_NAMES.get(profile, profile)}» нет в активном рантайме: выбран "
                       f"«{PROFILE_NAMES.get(fallback, fallback)}».", "warn")
        profile = fallback

    # The upscaler: DLSS on an RTX card when the runtime has it, else FSR (any card), else the title's own.
    if cls in RTX_CLASSES and "dlss" in upscalers:
        upscaler = "dlss"
        say("upscaler", "DLSS: видеокарта GeForce RTX и режим DLSS в рантайме.")
    elif "fsr" in upscalers:
        upscaler = "fsr"
        say("upscaler", "FSR: работает на любой карте Direct3D 12" + ("" if cls in RTX_CLASSES else "; DLSS нужен GeForce RTX") + ".")
    else:
        upscaler = "off"
        say("upscaler", "Масштабирование игры: в рантайме нет DLSS и FSR.", "warn")

    # Memory of the card against what the output takes: proposed, with the reason; the player decides.
    need = NEED_VRAM_GB[output]
    if basis == "memory" and kind == "discrete" and vram is not None and vram < need:
        say("textures", f"Видеопамяти {gb_text(vram)} ГБ, а при {OUTPUT_NAMES[output]} набор игры и цели рендера занимают "
                        f"около {gb_text(need)} ГБ до текстур: предложены текстуры «{TEXTURE_NAMES[textures]}» и кэш "
                        f"текстур {mips} МиБ. Это оценка, не замер.", "warn")
    elif textures != "0":
        say("textures", f"Текстуры «{TEXTURE_NAMES[textures]}»: меньше памяти на карте.", "warn")
    af = "8x" if (vram is not None and vram < 5.4) or basis == "general" or kind == "integrated" else "16x"
    ram = _number(ram_gb)
    console = "series-s"
    if ram is None:
        say("ram", "Объём ОЗУ неизвестен: выбран Series S (ему нужно меньше памяти).", "warn")
    elif ram < NEED_RAM_GB:
        warnings.append(f"ОЗУ {gb_text(round(ram))} ГБ: Series S занимает около {gb_text(SERIES_S_COMMIT_GB)} ГБ "
                        "выделяемой памяти (ОЗУ и файл подкачки). Закройте лишние программы; файл подкачки лаунчер не меняет.")
        say("ram", f"ОЗУ {gb_text(round(ram))} ГБ: только Series S.", "warn")
        if int(mips) > 1024:
            say("mips", f"ОЗУ {gb_text(round(ram))} ГБ: кэш текстур не больше 1024 МиБ вместо {mips}.", "warn")
            mips = "1024"
    else:
        say("ram", f"ОЗУ {gb_text(round(ram))} ГБ: Series S (Series X требует больше памяти и не измерен).")
    threads = _number(cpu_threads)
    if threads is not None and threads < 8:
        warnings.append(f"Процессор: {int(threads)} потоков. Кадр игры упирается в один поток процессора, а рантайму "
                        "нужны ещё потоки для записи команд и подгрузки: возможны рывки. Закройте фоновые программы.")
        say("cpu", f"Процессор: {int(threads)} потоков — на значения графики не влияет, но ограничит FPS.", "warn")
    elif threads is not None:
        say("cpu", f"Процессор: {int(threads)} потоков — на значения графики не влияет.")
    cap = cap_for(fps_cap, (display or {}).get("refresh_hz"))
    refresh = _number((display or {}).get("refresh_hz"))
    if refresh and cap and int(refresh) % cap:
        warnings.append(f"Лимит {cap} FPS ложится на {int(refresh)} Гц неравномерно: возможны рывки. "
                        "Выберите делитель частоты монитора или включите равномерную подачу кадров.")
    values = {"profile": profile, "console": console, "output": output, "scale": scale, "upscaler": upscaler,
              "preset": "K", "sharp": "0.4", "af": af, "fg": "off", "cap": str(cap), "mips": mips,
              "texture_detail": textures}
    if upscaler != "dlss":
        values.pop("preset")
    # Only what the active runtime takes.
    allowed = _dict(runtime.get("choices"))
    if allowed:
        for key in list(values):
            if key not in allowed or values[key] not in allowed[key]:
                if key in allowed and key == "mips":
                    values[key] = min(allowed[key], key=lambda v: abs(int(v) - int(mips)))
                else:
                    values.pop(key)
    return {"label": label, "basis": basis, "measured": basis == "reference",
            "adapter": (adapter or {}).get("id"), "model": model or None, "class": cls, "vram_gb": vram,
            "kind": kind, "output": output, "output_name": OUTPUT_NAMES[output], "goal": goal,
            "goal_name": GOAL_NAMES[goal], "values": values, "reasons": reasons, "warnings": warnings,
            "prompt": prompt, "legacy_profile": legacy_profile(adapter, ram),
            "fps_cap": {"value": cap, "text": f"Цель: не больше {cap} кадров/с. Это ограничение, а не результат замера."},
            "summary": summary(values)}


def summary(values: dict) -> str:
    """The values in one line, as a confirm dialog says them."""
    parts = []
    if values.get("console"):
        parts.append({"series-s": "Series S", "ps5-pro": "PS5 Pro"}.get(values["console"], "Series X"))
    if values.get("output"):
        parts.append(OUTPUT_NAMES.get(values["output"], values["output"]))
    if values.get("profile"):
        parts.append(PROFILE_NAMES.get(values["profile"], values["profile"]))
    if values.get("upscaler") and values.get("scale"):
        try:
            w, h = (int(p) for p in values["output"].split("x"))
            render = " × ".join(str(round(side * float(values["scale"]) / 16) * 16) for side in (w, h))
        except (KeyError, ValueError):
            render = ""
        name = {"dlss": "DLSS", "fsr": "FSR", "off": "масштабирование игры"}.get(values["upscaler"], values["upscaler"])
        parts.append(f"{name} {values['scale'].replace('.', ',')}" + (f" ({render})" if render else ""))
    if values.get("af"):
        parts.append("фильтрация " + values["af"].replace("x", "×"))
    if values.get("mips"):
        parts.append(f"кэш текстур {values['mips']} МиБ")
    if values.get("cap"):
        parts.append(f"лимит {values['cap']} FPS")
    return ", ".join(parts)


def legacy_profile(adapter: dict | None, ram_gb: float | None) -> str:
    """The profile of the script runtime (backend/config.py PROFILES) for this adapter: its RTX 3060 profile only
    for that card; every other card by its own memory."""
    if not adapter or adapter.get("kind") != "discrete":
        return "performance"
    vram = _number(adapter.get("vram_gb"))
    if vram is None or vram < 6:
        return "performance"
    if vram < 10 or (ram_gb is not None and ram_gb < 30):
        return "lite"
    if is_reference(adapter):
        return "rtx3060"
    return "balanced"


# ---------------------------------------------------------------- what must be said before and after a start

UPSCALER_NAMES = {"dlss": "DLSS", "fsr": "FSR"}
WORLD_DRAWS, WORLD_FRAMES = 3000, 300       # frames of the world (as tools/analyze_frames.py counts them), about 10 s
_signed: dict = {}                          # {(path, size, time): what own_library found}: Windows hashes the whole file
_world: dict = {}                           # {(path, size, time): whether that frames.csv has the world in it}


def _token(path: str) -> tuple | None:
    try:
        found = os.stat(path)
    except OSError:
        return None
    return path, found.st_size, found.st_mtime_ns


def own_library(path: str) -> dict | None:
    """{version, key} of a library the player put in place of the catalog's own when it is NVIDIA's: a 64-bit DLL
    whose embedded signature Windows takes for valid and NVIDIA's (backend/authenticode.py; nothing is fetched).
    None for any other file. `key` names that very file: a note about it can be put away until the file changes."""
    token = _token(path)
    if token is None:
        return None
    if token not in _signed:
        judge = sys.modules.get("cognac_authenticode")
        if judge is None:
            here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "authenticode.py")
            spec = importlib.util.spec_from_file_location("cognac_authenticode", here)
            judge = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(judge)
            sys.modules["cognac_authenticode"] = judge
        kind, mark = judge.described(path), judge.signature(path)
        good = (kind["machine"] == "x64" and kind["dll"] and mark["state"] == "valid"
                and mark["signer"].casefold().startswith("nvidia"))
        _signed.clear()
        _signed[token] = {"version": kind["names"].get("FileVersion", "").replace(",", ".").replace(" ", ""),
                          "key": f"{token[1]}-{token[2]}"} if good else None
    return _signed[token]


def reached_world(log_path: str | None) -> bool:
    """Whether the session of that log drew the world: its frames.csv, beside the log, has WORLD_FRAMES frames with
    WORLD_DRAWS draws. False without the file: then nobody knows."""
    path = os.path.join(os.path.dirname(log_path), "frames.csv") if log_path else ""
    token = _token(path) if path else None
    if token is None:
        return False
    if token not in _world:
        count = 0
        try:
            with open(path, encoding="utf-8", errors="replace") as f:
                at = f.readline().lstrip("\ufeff").strip().split(",").index("draws")
                for line in f:
                    cells = line.split(",", at + 1)
                    if len(cells) > at and cells[at].strip().isdigit() and int(cells[at]) >= WORLD_DRAWS:
                        count += 1
                        if count >= WORLD_FRAMES:
                            break
        except (OSError, ValueError):
            return False
        _world.clear()
        _world[token] = count >= WORLD_FRAMES
    return _world[token]


def session_runs(root: str | None) -> bool:
    """Whether a start of that package runs now: its script holds logs\\runtime.lock for itself alone until the
    session is saved."""
    try:
        with open(os.path.join(root or "", "logs", "runtime.lock"), "rb"):
            return False
    except PermissionError:
        return True
    except OSError:
        return False


def alerts(adapter: dict | None, runtime: dict | None, log: dict | None, used: dict | None = None,
           log_path: str | None = None) -> list[dict]:
    """What a page must say prominently: [{id, level ("bad" | "warn" | "info"), when ("before" | "after"), text,
    action, key (only of a note the player may put away)}].
    Before a start: an output no runtime has (the title would keep its own); the upscaler the settings name whose
    library is not installed, did not pass its SHA-256 check, or cannot work on the selected card: the game would
    start with the title's own scaling, soft and without sharpening. After a run: the runtime's own log saying the upscaler was not found, or never upscaled a frame."""
    runtime, log = _dict(runtime), _dict(log)
    out: list[dict] = []
    if not runtime.get("active"):
        return out
    chosen = _dict(runtime.get("values")).get("upscaler")
    name = UPSCALER_NAMES.get(chosen)
    to_components = {"page": "components", "label": "Компоненты"}
    unknown = output_missing(_dict(runtime.get("values")).get("output"))
    if unknown:
        out.append({"id": "output-unknown", "level": "warn", "when": "before", "text": unknown,
                    "action": {"page": "graphics", "label": "Графика"}})
    if name:
        state = _dict(runtime.get("files_state")).get(chosen) or ("ok" if _dict(runtime.get("files")).get(chosen) else "missing")
        own = (own_library(os.path.join(runtime["root"], "bin", "dlss", "nvngx_dlss.dll"))
               if state == "changed" and chosen == "dlss" and runtime.get("root") else None)
        if state == "missing":
            out.append({"id": "upscaler-missing", "level": "bad", "when": "before", "action": to_components,
                        "text": f"{name} выбран, но библиотека не установлена — игра запустится со встроенным "
                                "масштабированием и без резкости."})
        elif state == "changed" and own:
            out.append({"id": "upscaler-own", "level": "info", "when": "before", "action": None,
                        "key": "upscaler-own-" + own["key"],
                        "text": f"В рантайме своя библиотека DLSS{' ' + own['version'] if own['version'] else ''} с "
                                "действительной подписью NVIDIA, а не та, что в каталоге «Компонентов»: игра возьмёт "
                                "её. Делать ничего не нужно."})
        elif state == "changed":
            out.append({"id": "upscaler-unverified", "level": "bad", "when": "before", "action": to_components,
                        "text": f"{name} выбран, но его библиотека не прошла проверку SHA-256 (другая версия или "
                                "повреждённый файл) — игра может запуститься со встроенным масштабированием и без "
                                "резкости. Замените файл на странице «Компоненты»."})
        elif chosen == "dlss" and adapter and adapter.get("class") not in RTX_CLASSES:
            out.append({"id": "upscaler-card", "level": "bad", "when": "before", "action": None,
                        "text": f"DLSS выбран, но видеокарта {adapter['model']} — не GeForce RTX: игра запустится со "
                                "встроенным масштабированием и без резкости. Выберите FSR."})
    # After a run: only what the log itself says, and only of a session that asked for an upscaler.
    asked = _dict(log.get("switches")).get("COGNAC_UPSCALER")
    asked_name = UPSCALER_NAMES.get(asked)
    if asked_name:
        seen = _dict(log.get("upscalers")).get(asked)
        first = _dict(log.get("upscaler")).get("first")
        if seen and seen.get("available") is False:
            out.append({"id": "upscaler-not-found", "level": "bad", "when": "after", "action": to_components,
                        "text": f"В последнем запуске был выбран {asked_name}, но рантайм его не нашёл: "
                                f"{seen.get('text') or 'причина не названа'}. Картинка шла со встроенным "
                                "масштабированием и без резкости."})
        elif first is None and reached_world(log_path) and not session_runs(runtime.get("root")):
            # (Never from the length of the log: the first frame is upscaled minutes after the menus, so a session
            # ended there, or one still on its way, says nothing of it.)
            out.append({"id": "upscaler-no-dispatch", "level": "warn", "when": "after", "action": to_components,
                        "text": f"Последний запуск дошёл до игры, но в его журнале нет записи о работе {asked_name} "
                                "(first upscaler dispatch): масштабирование не работало, картинка была мягкой. "
                                "Проверьте библиотеку на странице «Компоненты»."})
    # An experimental feature that was asked for and that the runtime itself says it did not run (its own words,
    # the last line it wrote of the feature). "switched off" is not said: nothing was asked for.
    for feature, found in _dict(log.get("feature_states")).items():
        if _dict(found).get("state") == "refused":
            why = re.sub(r"^not there: refused:?\s*", "", str(found.get("text") or ""), flags=re.I) or "причина не названа"
            out.append({"id": feature + "-refused", "level": "warn", "when": "after", "action": to_components,
                        "text": f"В последнем запуске была включена функция {FEATURE_NAMES.get(feature, feature)}, но "
                                f"рантайм её не запустил: {why}. Игра шла без неё."})
    return out


# ---------------------------------------------------------------- everything as one answer

def build(raw: dict | None, facts: dict | None, *, selected: object = None, display: object = None,
          runtime: dict | None = None, log: dict | None = None, log_path: str | None = None,
          log_when: float | None = None, drives: dict | None = None, target: object = None,
          fixture: dict | None = None, error: str | None = None, read_at: float | None = None) -> dict:
    """GET /api/hardware/pc: {adapters, selected, selected_by ("player" | "auto"), adapter, used, cpu, ram, display,
    displays, drives {game, cache}, checks, alerts, recommendation, runtime, log, source, fixture, error, read_at}.
    The recommendation is made for `target` (1080p, 1440p, 4k); without one for the output the active runtime's
    settings hold now (a recommendation never changes the player's output by itself), else for the monitor's."""
    raw, facts = _dict(raw), _dict(facts)
    adapters = adapters_of(raw, facts)
    cards = hardware_adapters(adapters)
    chosen = find_adapter(cards, selected)
    by = "player" if chosen else "auto"
    chosen = chosen or default_adapter(cards)
    screens = [d for d in _list(raw.get("displays")) if isinstance(d, dict)]
    screen = pick_display(screens, display)
    used = used_adapter(log, cards, log_path, log_when)
    ram_total = _number(facts.get("ram_gb"))
    ram = {"total_gb": ram_total, "free_gb": _number(facts.get("ram_free_gb")),
           "installed_gb": round(ram_total) if ram_total else None}
    cpu = {"name": facts.get("cpu") or None, "cores": facts.get("cores"), "threads": facts.get("threads")}
    # The output and the frame cap are the player's: without a wish the recommendation keeps what the settings hold.
    held = _dict(_dict(runtime).get("values"))
    current_output = held.get("output")
    current_cap = int(held["cap"]) if str(held.get("cap", "")).isdigit() else None
    recommendation = recommend(chosen, ram_total, target or current_output, runtime, display=screen,
                               cpu_threads=facts.get("threads"), fps_cap=current_cap)
    notes = []
    if used.get("known") and chosen and chosen["id"] not in used["matches"]:
        notes.append(f"Последний запуск шёл на другой карте ({used['name']}), а расчёт сделан для {chosen['name']}. "
                     "Рантайм берёт адаптер, который Windows считает высокопроизводительным (Параметры → Дисплей → Графика).")
    if len([c for c in cards if c["kind"] == "discrete"]) + len([c for c in cards if c["kind"] == "integrated"]) > 1:
        notes.append("В системе несколько видеоадаптеров: выберите, для какого подбирать настройки.")
    return {"adapters": cards, "software_adapters": [a["name"] for a in adapters if a["kind"] == "software"],
            "selected": chosen["id"] if chosen else None, "selected_by": by if chosen else None, "adapter": chosen,
            "used": used, "cpu": cpu, "ram": ram, "display": screen, "displays": screens,
            "drives": drives or {"game": None, "cache": None},
            "checks": checks(chosen, runtime, log, used), "alerts": alerts(chosen, runtime, log, used, log_path),
            "recommendation": recommendation,
            "runtime": runtime or {"active": False}, "notes": notes,
            "log": ({"path": log_path, "when": log_when, **{key: log.get(key) for key in (
                "build", "resolution", "console", "switches", "upscalers", "frame_generation", "features",
                "feature_states", "upscaler")}} if log else None),
            "source": "fixture" if fixture else ("dxgi" if _list(_dict(raw.get("dxgi")).get("adapters")) else
                                                 ("registry" if cards else "none")),
            "fixture": fixture, "error": error, "read_at": read_at}


def drive_of(path: str | None, usage=None) -> dict | None:
    """{path, drive, free_gb, total_gb} of the drive a folder is on; None without a folder."""
    if not path:
        return None
    found = usage(path) if usage else None
    drive = os.path.splitdrive(os.path.abspath(path))[0].upper() or None
    if not found:
        return {"path": path, "drive": drive, "free_gb": None, "total_gb": None}
    return {"path": path, "drive": drive, "free_gb": round(found["free_mb"] / 1024, 1),
            "total_gb": round(found["total_mb"] / 1024, 1)}
