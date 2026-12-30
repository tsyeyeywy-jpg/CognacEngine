"""Write the captioned screenshots: docs/screenshots/captions.html -> docs/screenshots/<id>.jpg.

    python scripts/screenshots.py            all of them
    python scripts/screenshots.py 05 07      only those whose name starts so

Needs Pillow (pip install pillow), Microsoft Edge or Chrome, and the fonts named in captions.html.
The plain screenshots are in docs/screenshots/source, which is not committed.
"""
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

PAGE = Path(__file__).resolve().parent.parent / "docs" / "screenshots" / "captions.html"
SIZE = (1920, 1080)
BROWSERS = [
    r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
    r"%ProgramFiles%\Microsoft\Edge\Application\msedge.exe",
    r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
]


def main():
    browser = next((b for b in map(os.path.expandvars, BROWSERS) if os.path.exists(b)), None)
    if not browser:
        sys.exit("Microsoft Edge or Chrome is needed")
    html = PAGE.read_text(encoding="utf-8")
    for source in re.findall(r'<img src="([^"]+)"', html):
        if not (PAGE.parent / source).exists():
            sys.exit("missing screenshot: %s" % (PAGE.parent / source))
    names = re.findall(r'<section id="([^"]+)"', html)
    wanted = [n for n in names if not sys.argv[1:] or n.startswith(tuple(sys.argv[1:]))]
    if not wanted:
        sys.exit("no such screenshot; there are: " + ", ".join(names))

    with tempfile.TemporaryDirectory() as tmp:
        for name in wanted:
            png = Path(tmp) / (name + ".png")
            # The window is taller than the picture: its frame takes some of the height.
            subprocess.run([
                browser, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run",
                "--force-device-scale-factor=1", "--user-data-dir=" + str(Path(tmp) / "profile"),
                "--window-size=%d,%d" % (SIZE[0], SIZE[1] + 300), "--virtual-time-budget=5000",
                "--screenshot=" + str(png), PAGE.as_uri() + "#" + name,
            ], check=True, stderr=subprocess.DEVNULL, stdout=subprocess.DEVNULL, timeout=120)
            # Newer Edge returns before its headless child has written the picture.
            for _ in range(600):
                if png.exists() and png.stat().st_size:
                    time.sleep(0.5)
                    break
                time.sleep(0.1)
            else:
                sys.exit("the browser wrote no picture for %s" % name)
            out = PAGE.parent / (name + ".jpg")
            with Image.open(png) as image:
                image.convert("RGB").crop((0, 0) + SIZE).save(out, quality=90, optimize=True)
            print("%s  %d KB" % (out.name, out.stat().st_size // 1024))


if __name__ == "__main__":
    main()
