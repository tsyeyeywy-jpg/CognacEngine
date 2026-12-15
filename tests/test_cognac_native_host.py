#!/usr/bin/env python3
"""The native window (launcher/native/host, CognacLauncher.exe) as the user starts it.

    set COGNAC_TEST_NATIVE_HOST=<path>\\CognacLauncher.exe
    python -I tests/test_cognac_native_host.py

Skipped unless COGNAC_TEST_NATIVE_HOST names a built CognacLauncher.exe that has launcher\\cognac\\pipe.py beside
or above it: the test opens a real window (for a few seconds, in preview mode with a settings folder of its own in
the temp folder: nothing is started and nothing of the user's is read or written).

Checked: a window titled "Cognac" appears; the backend is a child of the window and was started with pipe.py; no
process of the window's tree listens on a TCP port or holds a UDP endpoint; closing the window ends the backend with
exit code 0 and leaves no process behind.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

HOST = os.environ.get("COGNAC_TEST_NATIVE_HOST", "")

_PROBE = r"""
$ErrorActionPreference = 'Stop'
$id = [int]$args[0]
function Get-Tree($parent) {
    foreach ($child in Get-CimInstance Win32_Process -Filter "ParentProcessId=$parent") { $child; Get-Tree $child.ProcessId }
}
$tree = @(Get-CimInstance Win32_Process -Filter "ProcessId=$id") + @(Get-Tree $id)
$ids = @($tree | ForEach-Object { $_.ProcessId })
$tcp = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $ids -contains $_.OwningProcess } |
         ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" })
$udp = @(Get-NetUDPEndpoint -ErrorAction SilentlyContinue | Where-Object { $ids -contains $_.OwningProcess } |
         ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" })
$process = Get-Process -Id $id
[pscustomobject]@{
    title = $process.MainWindowTitle
    processes = @($tree | ForEach-Object { [pscustomobject]@{ id = $_.ProcessId; name = $_.Name; line = [string]$_.CommandLine } })
    tcp = $tcp
    udp = $udp
} | ConvertTo-Json -Depth 4 -Compress
"""


def powershell(script: str, *args: str) -> str:
    done = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                           f"& {{ {script} }} " + " ".join(args)],
                          capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
    if done.returncode != 0:
        raise RuntimeError(done.stderr.strip() or done.stdout.strip())
    return done.stdout.strip()


@unittest.skipUnless(sys.platform == "win32" and HOST and os.path.isfile(HOST),
                     "set COGNAC_TEST_NATIVE_HOST to a built CognacLauncher.exe")
class NativeWindow(unittest.TestCase):
    def test_window_without_a_listening_port(self):
        settings = tempfile.mkdtemp(prefix="cognac-native-host-")
        process = subprocess.Popen([HOST, "--no-run", "--settings-dir", settings])
        try:
            probe = None
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline:
                time.sleep(1.5)
                self.assertIsNone(process.poll(), "the window ended by itself")
                probe = json.loads(powershell(_PROBE, str(process.pid)))
                names = [entry["name"].lower() for entry in probe["processes"]]
                if probe["title"] == "Cognac" and "msedgewebview2.exe" in names and "python.exe" in names:
                    break
            self.assertIsNotNone(probe)
            self.assertEqual(probe["title"], "Cognac")
            backend = [entry for entry in probe["processes"] if entry["name"].lower() == "python.exe"]
            self.assertEqual(len(backend), 1)
            self.assertIn("pipe.py", backend[0]["line"])
            self.assertNotIn("server.py", backend[0]["line"])
            self.assertEqual(probe["tcp"], [], "a process of the launcher listens on a TCP port")
            self.assertEqual(probe["udp"], [], "a process of the launcher holds a UDP endpoint")
            time.sleep(3.0)             # the page has loaded by now: the same must hold with it open
            probe = json.loads(powershell(_PROBE, str(process.pid)))
            self.assertEqual(probe["tcp"], [])
            self.assertEqual(probe["udp"], [])
            ids = [entry["id"] for entry in probe["processes"]]
        finally:
            if process.poll() is None:
                powershell("$p = Get-Process -Id ([int]$args[0]); [void]$p.CloseMainWindow(); [void]$p.WaitForExit(20000)",
                           str(process.pid))
            try:
                process.wait(timeout=30)
            except subprocess.TimeoutExpired:
                process.kill()
                self.fail("the window did not close")
            shutil.rmtree(settings, ignore_errors=True)
        self.assertEqual(process.returncode, 0)
        deadline = time.monotonic() + 20
        alive = ids
        while alive and time.monotonic() < deadline:
            time.sleep(1.0)
            listed = powershell("(Get-Process -Id ($args | ForEach-Object { [int]$_ }) -ErrorAction SilentlyContinue | "
                                "Where-Object { $_.Name -match 'python|msedgewebview2|CognacLauncher' }).Id -join ','",
                                *[str(i) for i in ids])
            alive = [part for part in listed.split(",") if part]
        self.assertEqual(alive, [], "processes of the launcher were left behind")


if __name__ == "__main__":
    unittest.main(verbosity=1)
