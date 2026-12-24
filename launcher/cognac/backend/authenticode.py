"""Cognac Launcher backend: what Windows itself says of a program file, without loading or running it. Not a module
of common.MODULES: backend/components.py loads it by path.

    signature(path) -> {"state": "valid" | "unsigned" | "invalid" | "unavailable", "signer": str, "detail": str}
        The file's EMBEDDED Authenticode signature as WinVerifyTrust (wintrust.dll) judges it, the way
        runtime-next\\crates\\larp-gpu\\src\\streamline.rs does: no window (WTD_UI_NONE), no revocation check
        (WTD_REVOKE_NONE, WTD_REVOCATION_CHECK_NONE) and nothing fetched (WTD_CACHE_ONLY_URL_RETRIEVAL), so the check
        never leaves this PC. `signer` is the simple display name of the certificate the file was signed with (the
        name Explorer shows under "Digital Signatures"), "" when there is none or it cannot be read. The state of the
        verification is closed on every path.
          valid        Windows trusts the signature and the file is as it was signed
          unsigned     there is no signature (or the file is of no kind that can carry one)
          invalid      there is one and Windows does not accept it: `detail` says why (a changed file, an untrusted
                       or expired certificate, a chain that cannot be built offline)
          unavailable  not checked: not Windows, no such file, or the Windows libraries did not answer
    described(path) -> {"machine": "x64" | "x86" | "arm64" | "0x...." | "", "dll": bool | None, "names": {...}}
        The PE header's machine type and DLL flag (read as bytes) and the version resource's OriginalFilename,
        InternalName, FileDescription, ProductName and FileVersion (version.dll, which maps the file as data).
        "" / None / {} for what the file does not have or what cannot be read here.

The texts are Russian, as the Cognac pages are. Standard library only.
"""
from __future__ import annotations

import ctypes
import os
import struct
import sys

WINDOWS = sys.platform == "win32"
# WinVerifyTrust's answers that mean "nothing to judge": no signature, or a file of no kind that can carry one.
NO_SIGNATURE = (0x800B0100, 0x800B0003, 0x800B0001)     # TRUST_E_NOSIGNATURE, _SUBJECT_FORM_UNKNOWN, _PROVIDER_UNKNOWN
REASONS = {
    0x80096010: "File changed after signing (TRUST_E_BAD_DIGEST)",
    0x800B0109: "The root certificate is not included in the trusted (CERT_E_UNTRUSTEDROOT)",
    0x800B010A: "Certificate chain is not built without a network (CERT_E_CHAINING)",
    0x800B0101: "Certificate expiration date (CERT_E_EXPIRED)",
    0x800B010C: "certificate revoked (CERT_E_REVOKED)",
    0x800B0111: "Certificate is clearly prohibited on this PC (TRUST_E_EXPLICIT_DISTRUST)",
    0x800B0004: "publisher not trusted (TRUST_E_SUBJECT_NOT_TRUSTED)",
    0x800B0110: "Certificate is not intended for signing programs (CERT_E_WRONG_USAGE)",
    0x80092026: "prohibited by security settings Windows (CRYPT_E_SECURITY_SETTINGS)",
}
MACHINES = {0x8664: "x64", 0x014C: "x86", 0xAA64: "arm64"}
NAMES = ("OriginalFilename", "InternalName", "FileDescription", "ProductName", "FileVersion")


class _Guid(ctypes.Structure):
    _fields_ = [("a", ctypes.c_uint32), ("b", ctypes.c_uint16), ("c", ctypes.c_uint16), ("d", ctypes.c_ubyte * 8)]


class _FileInfo(ctypes.Structure):          # WINTRUST_FILE_INFO
    _fields_ = [("size", ctypes.c_uint32), ("path", ctypes.c_wchar_p), ("file", ctypes.c_void_p),
                ("subject", ctypes.c_void_p)]


class _TrustData(ctypes.Structure):         # WINTRUST_DATA
    _fields_ = [("size", ctypes.c_uint32), ("policy_callback_data", ctypes.c_void_p),
                ("sip_client_data", ctypes.c_void_p), ("ui_choice", ctypes.c_uint32),
                ("revocation_checks", ctypes.c_uint32), ("union_choice", ctypes.c_uint32),
                ("file", ctypes.POINTER(_FileInfo)), ("state_action", ctypes.c_uint32),
                ("state_data", ctypes.c_void_p), ("url_reference", ctypes.c_wchar_p),
                ("provider_flags", ctypes.c_uint32), ("ui_context", ctypes.c_uint32),
                ("signature_settings", ctypes.c_void_p)]


class _ProviderCert(ctypes.Structure):      # the start of CRYPT_PROVIDER_CERT: what is read of it
    _fields_ = [("size", ctypes.c_uint32), ("cert", ctypes.c_void_p)]


GENERIC_VERIFY_V2 = _Guid(0x00AAC56B, 0xCD44, 0x11D0, (ctypes.c_ubyte * 8)(0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE))
WTD_UI_NONE, WTD_REVOKE_NONE, WTD_CHOICE_FILE = 2, 0, 1
WTD_STATEACTION_VERIFY, WTD_STATEACTION_CLOSE = 1, 2
WTD_REVOCATION_CHECK_NONE, WTD_CACHE_ONLY_URL_RETRIEVAL = 0x10, 0x1000
CERT_NAME_SIMPLE_DISPLAY_TYPE = 4
_api = None


def _libraries():
    """(wintrust, crypt32) with their functions typed; made once."""
    global _api
    if _api is None:
        wintrust, crypt32 = ctypes.WinDLL("wintrust"), ctypes.WinDLL("crypt32")
        wintrust.WinVerifyTrust.argtypes = [ctypes.c_void_p, ctypes.POINTER(_Guid), ctypes.POINTER(_TrustData)]
        wintrust.WinVerifyTrust.restype = ctypes.c_long
        wintrust.WTHelperProvDataFromStateData.argtypes = [ctypes.c_void_p]
        wintrust.WTHelperProvDataFromStateData.restype = ctypes.c_void_p
        wintrust.WTHelperGetProvSignerFromChain.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int,
                                                            ctypes.c_uint32]
        wintrust.WTHelperGetProvSignerFromChain.restype = ctypes.c_void_p
        wintrust.WTHelperGetProvCertFromChain.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
        wintrust.WTHelperGetProvCertFromChain.restype = ctypes.POINTER(_ProviderCert)
        crypt32.CertGetNameStringW.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
                                               ctypes.c_wchar_p, ctypes.c_uint32]
        crypt32.CertGetNameStringW.restype = ctypes.c_uint32
        _api = (wintrust, crypt32)
    return _api


def _answer(state: str, signer: str = "", detail: str = "") -> dict:
    return {"state": state, "signer": signer, "detail": detail}


def _signer(wintrust, crypt32, state_data) -> str:
    """The simple display name of the certificate the first signer signed with; "" when it cannot be read. Only
    while the verification's state is open."""
    provider = wintrust.WTHelperProvDataFromStateData(state_data) if state_data else None
    first = wintrust.WTHelperGetProvSignerFromChain(provider, 0, 0, 0) if provider else None
    cert = wintrust.WTHelperGetProvCertFromChain(first, 0) if first else None
    if not cert or not cert.contents.cert:
        return ""
    name = ctypes.create_unicode_buffer(256)
    length = crypt32.CertGetNameStringW(cert.contents.cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, name, len(name))
    return name.value if length > 1 else ""         # the count includes the terminating null: 1 is no name


def signature(path) -> dict:
    """The embedded Authenticode signature of `path` as Windows judges it, offline (the module's head)."""
    if not WINDOWS:
        return _answer("unavailable", detail="signature Authenticode check out Windows")
    path = os.path.abspath(os.fspath(path))
    if not os.path.isfile(path):
        return _answer("unavailable", detail="file not found")
    try:
        wintrust, crypt32 = _libraries()
    except (OSError, AttributeError) as err:
        return _answer("unavailable", detail=f"signature-checking library Windows not loaded ({err})")
    file = _FileInfo(ctypes.sizeof(_FileInfo), path, None, None)
    data = _TrustData(size=ctypes.sizeof(_TrustData), ui_choice=WTD_UI_NONE, revocation_checks=WTD_REVOKE_NONE,
                      union_choice=WTD_CHOICE_FILE, file=ctypes.pointer(file), state_action=WTD_STATEACTION_VERIFY,
                      provider_flags=WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE)
    signer = ""
    try:
        status = wintrust.WinVerifyTrust(None, ctypes.byref(GENERIC_VERIFY_V2), ctypes.byref(data)) & 0xFFFFFFFF
        if status not in NO_SIGNATURE:
            signer = _signer(wintrust, crypt32, data.state_data)
    except OSError as err:      # a fault inside the Windows call, as ctypes reports it: nothing is known of the file
        return _answer("unavailable", detail=f"signature-check Windows didn’t answer ({err})")
    finally:                    # on every path, the one above included
        data.state_action = WTD_STATEACTION_CLOSE
        try:
            wintrust.WinVerifyTrust(None, ctypes.byref(GENERIC_VERIFY_V2), ctypes.byref(data))
        except OSError:
            pass
    if status == 0:
        return _answer("valid", signer, "signature is valid" + (f", sign up {signer}" if signer else ""))
    if status in NO_SIGNATURE:
        return _answer("unsigned", detail="missing Authenticode signature")
    return _answer("invalid", signer, "signature not accepted Windows: "
                   + REASONS.get(status, f"WinVerifyTrust 0x{status:08X}"))


def _header(path) -> tuple[str, bool | None]:
    """(machine, is a DLL) from the PE header; ("", None) when the file is no PE image."""
    try:
        with open(path, "rb") as f:
            head = f.read(64)
            if len(head) < 64 or head[:2] != b"MZ":
                return "", None
            f.seek(struct.unpack_from("<I", head, 0x3C)[0])
            pe = f.read(24)
    except (OSError, struct.error, OverflowError, ValueError):
        return "", None
    if len(pe) < 24 or pe[:4] != b"PE\0\0":
        return "", None
    machine, characteristics = struct.unpack_from("<H", pe, 4)[0], struct.unpack_from("<H", pe, 22)[0]
    return MACHINES.get(machine, f"0x{machine:04x}"), bool(characteristics & 0x2000)     # IMAGE_FILE_DLL


def _names(path) -> dict:
    """The strings of the version resource (NAMES) that the file has; {} without one or outside Windows."""
    if not WINDOWS:
        return {}
    try:
        api = ctypes.WinDLL("version")
        api.GetFileVersionInfoSizeW.argtypes = [ctypes.c_wchar_p, ctypes.c_void_p]
        api.GetFileVersionInfoSizeW.restype = ctypes.c_uint32
        api.GetFileVersionInfoW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
        api.GetFileVersionInfoW.restype = ctypes.c_int
        api.VerQueryValueW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p, ctypes.POINTER(ctypes.c_void_p),
                                       ctypes.POINTER(ctypes.c_uint32)]
        api.VerQueryValueW.restype = ctypes.c_int
        size = api.GetFileVersionInfoSizeW(path, None)
        block = ctypes.create_string_buffer(size) if size else None
        if not size or not api.GetFileVersionInfoW(path, 0, size, block):
            return {}
        value, length = ctypes.c_void_p(), ctypes.c_uint32()
        pairs = []
        if api.VerQueryValueW(block, "\\VarFileInfo\\Translation", ctypes.byref(value), ctypes.byref(length)):
            raw = ctypes.string_at(value, length.value)
            pairs = [struct.unpack_from("<HH", raw, at) for at in range(0, len(raw) - 3, 4)]
        found = {}
        for language, page in pairs + [(0x0409, 0x04B0), (0x0409, 0x04E4), (0x0000, 0x04B0)]:
            for name in NAMES:
                query = f"\\StringFileInfo\\{language:04x}{page:04x}\\{name}"
                if name not in found and api.VerQueryValueW(block, query, ctypes.byref(value), ctypes.byref(length)) \
                        and value.value and length.value:
                    text = ctypes.wstring_at(value.value, length.value).split("\0")[0].strip()
                    if text:
                        found[name] = text[:200]
        return found
    except (OSError, AttributeError, ValueError, struct.error):
        return {}


def described(path) -> dict:
    """What kind of program file `path` is, read without loading it (the module's head)."""
    path = os.path.abspath(os.fspath(path))
    machine, dll = _header(path)
    return {"machine": machine, "dll": dll, "names": _names(path) if machine else {}}
