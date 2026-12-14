"""The brand art of the Cognac Launcher (launcher/cognac/web/img, web/favicon.svg, tools/make_icon.py).

What is held here:

- every SVG is well-formed XML with a viewBox, carries no raster picture, no script, no font and no text set in
  one, and points at nothing outside itself (the launcher makes no network request, and its Content-Security-Policy
  would refuse one);
- nothing in the art names another company, product or game: the brand is COGNAC and its art is its own;
- the emblem (a C with amber liquid in its counter) is the same drawing in logo.svg, icon.svg, favicon.svg and
  make_icon.py, and the two wordmarks are the same letters;
- the banner has its beach, and the parasol, the deck chair and the cask with the cognac stand right of the text;
- cognac.ico holds the seven sizes as PNG entries that decode, cognac-256.png is its largest entry, and both are
  byte for byte what make_icon.py writes, run after run.

Standard library only; no game data, no GPU, no network:

    python -I tests/test_cognac_art.py
"""
import importlib.util
import os
import re
import struct
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
COGNAC = os.path.join(ROOT, "launcher", "cognac")
WEB = os.path.join(COGNAC, "web")
IMG = os.path.join(WEB, "img")
MAKE_ICON = os.path.join(COGNAC, "tools", "make_icon.py")

SVG = "{http://www.w3.org/2000/svg}"
XLINK = "{http://www.w3.org/1999/xlink}"
NAMESPACES = ('xmlns="http://www.w3.org/2000/svg"', 'xmlns:xlink="http://www.w3.org/1999/xlink"')

# The files the launcher's pages and the documentation name.
EXPECTED = ("logo.svg", "wordmark.svg", "wordmark-mono.svg", "icon.svg", "banner.svg", "nav-glow.svg")
BRAND = ("#ffd27a", "#f59e3b", "#c2532d")       # honey, amber, copper
SIZES = (16, 24, 32, 48, 64, 128, 256)

# Elements that would bring in a picture, a program, a font or another document.
FORBIDDEN_ELEMENTS = ("image", "script", "foreignObject", "iframe", "style", "font", "font-face", "text", "tspan",
                      "textPath", "a", "animate", "set", "animateTransform", "animateMotion", "feImage")
# Other companies, their products and the game: none of them belongs in the art, as a word in a title, a comment
# or an id. Whole words, either case.
FORBIDDEN_NAMES = ("rockstar", "take-two", "take two", "grand theft", "gta", "gta6", "gtavi", "vice city", "leonida",
                   "xbox", "microsoft", "nvidia", "geforce", "rtx", "dlss", "amd", "radeon", "fidelityfx", "intel",
                   "playstation", "sony", "dualsense", "ubisoft", "nintendo")


def svg_files():
    """Every SVG of the launcher's art, as absolute paths: web/img/*.svg and web/favicon.svg."""
    found = [os.path.join(IMG, name) for name in sorted(os.listdir(IMG)) if name.lower().endswith(".svg")]
    return found + [os.path.join(WEB, "favicon.svg")]


def read_text(path):
    with open(path, "rb") as f:
        return f.read()


def parse(path):
    """The root element of an SVG of ours. A file with a document type or an entity is refused before the parser
    sees it: the art needs neither, and they are what an XML parser can be made to misbehave with."""
    data = read_text(path)
    for needle in (b"<!DOCTYPE", b"<!ENTITY"):
        if needle in data:
            raise AssertionError(f"{os.path.basename(path)}: {needle.decode()} is not allowed in the art")
    return ET.fromstring(data)


def local(tag):
    return tag.split("}", 1)[1] if tag.startswith("{") else tag


def polygon(d):
    """The corners of a path made of M, L, H, V and Z with absolute coordinates, as [(x, y)]."""
    points, x, y = [], 0.0, 0.0
    for command, numbers in re.findall(r"([MLHVZ])([^MLHVZ]*)", d):
        values = [float(v) for v in re.findall(r"-?\d+(?:\.\d+)?", numbers)]
        if command in "ML":
            for i in range(0, len(values), 2):
                x, y = values[i], values[i + 1]
                points.append((x, y))
        elif command == "H":
            x = values[-1]
            points.append((x, y))
        elif command == "V":
            y = values[-1]
            points.append((x, y))
    return points


def load_make_icon():
    spec = importlib.util.spec_from_file_location("cognac_make_icon", MAKE_ICON)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def png_pixels(data):
    """(width, height, RGBA bytes) of an 8-bit RGBA PNG without interlacing; every chunk's checksum is checked."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG file")
    at, header, packed, ended = 8, None, b"", False
    while at < len(data):
        length, tag = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        (crc,) = struct.unpack(">I", data[at + 8 + length:at + 12 + length])
        if zlib.crc32(tag + body) != crc:
            raise ValueError(f"chunk {tag!r}: wrong checksum")
        if tag == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif tag == b"IDAT":
            packed += body
        elif tag == b"IEND":
            ended = True
        at += 12 + length
    if header is None or not ended or at != len(data):
        raise ValueError("no IHDR, no IEND or bytes after the end")
    width, height, depth, kind, _, _, interlace = header
    if (depth, kind, interlace) != (8, 6, 0):
        raise ValueError(f"not 8-bit RGBA without interlacing: {header}")
    raw = zlib.decompress(packed)
    stride = width * 4
    if len(raw) != height * (stride + 1):
        raise ValueError("the picture data has the wrong length")
    out = bytearray()
    above = bytes(stride)
    for row in range(height):
        start = row * (stride + 1)
        method, line = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        for i in range(stride):
            left = line[i - 4] if i >= 4 else 0
            up = above[i]
            corner = above[i - 4] if i >= 4 else 0
            if method == 1:
                line[i] = (line[i] + left) & 0xFF
            elif method == 2:
                line[i] = (line[i] + up) & 0xFF
            elif method == 3:
                line[i] = (line[i] + (left + up) // 2) & 0xFF
            elif method == 4:
                p = left + up - corner
                pa, pb, pc = abs(p - left), abs(p - up), abs(p - corner)
                line[i] = (line[i] + (left if pa <= pb and pa <= pc else up if pb <= pc else corner)) & 0xFF
            elif method != 0:
                raise ValueError(f"row {row}: filter {method}")
        out += line
        above = bytes(line)
    return width, height, bytes(out)


def ico_entries(data):
    """[(width, height, planes, bits, bytes of the entry)] of an ICO file."""
    reserved, kind, count = struct.unpack("<HHH", data[:6])
    if (reserved, kind) != (0, 1):
        raise ValueError("not an ICO file")
    entries = []
    for i in range(count):
        width, height, colours, zero, planes, bits, size, offset = struct.unpack("<BBBBHHII", data[6 + 16 * i:22 + 16 * i])
        if offset + size > len(data):
            raise ValueError(f"entry {i} runs past the end of the file")
        entries.append((width or 256, height or 256, planes, bits, data[offset:offset + size]))
    return entries


class SvgFiles(unittest.TestCase):
    def test_the_named_files_are_there(self):
        for name in EXPECTED:
            self.assertTrue(os.path.isfile(os.path.join(IMG, name)), f"launcher/cognac/web/img/{name} is missing")
        self.assertTrue(os.path.isfile(os.path.join(WEB, "favicon.svg")), "launcher/cognac/web/favicon.svg is missing")

    def test_each_is_well_formed_with_a_view_box(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                root = parse(path)
                self.assertEqual(root.tag, SVG + "svg")
                box = root.get("viewBox", "").split()
                self.assertEqual(len(box), 4, "viewBox must be four numbers")
                x, y, width, height = (float(v) for v in box)
                self.assertEqual((x, y), (0.0, 0.0))
                self.assertGreater(width, 0)
                self.assertGreater(height, 0)

    def test_utf8_with_unix_line_ends(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                data = read_text(path)
                data.decode("utf-8")
                self.assertFalse(data.startswith(b"\xef\xbb\xbf"), "byte order mark")
                self.assertNotIn(b"\r", data)
                self.assertTrue(data.endswith(b"\n"))

    def test_no_picture_script_font_or_text(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                root = parse(path)
                for element in root.iter():
                    self.assertNotIn(local(element.tag), FORBIDDEN_ELEMENTS, f"<{local(element.tag)}>")
                    for name in element.attrib:
                        self.assertFalse(local(name).lower().startswith("on"), f"event handler {name}")
                        self.assertNotIn(local(name), ("style", "font-family"), f"attribute {name}")

    def test_nothing_points_outside_the_file(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                text = read_text(path).decode("utf-8")
                root = parse(path)
                ids = {element.get("id") for element in root.iter() if element.get("id")}
                for element in root.iter():
                    for name, value in element.attrib.items():
                        if name in ("href", XLINK + "href"):
                            self.assertTrue(value.startswith("#"), f"{local(element.tag)} href={value!r}")
                            self.assertIn(value[1:], ids)
                        for target in re.findall(r"url\(([^)]*)\)", value):
                            target = target.strip("'\" ")
                            self.assertTrue(target.startswith("#"), f"{name}={value!r}")
                            self.assertIn(target[1:], ids, f"{name}={value!r} names no element")
                rest = text
                for namespace in NAMESPACES:
                    rest = rest.replace(namespace, "")
                for needle in ("http:", "https:", "//", "data:", "file:", "@import", "<!DOCTYPE", "<!ENTITY", "<?xml-stylesheet"):
                    self.assertNotIn(needle, rest)

    def test_ids_are_unique(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                ids = [e.get("id") for e in parse(path).iter() if e.get("id")]
                self.assertEqual(len(ids), len(set(ids)))

    def test_no_other_company_or_game_is_named(self):
        pattern = re.compile(r"(?<![a-z0-9])(" + "|".join(re.escape(name) for name in FORBIDDEN_NAMES) + r")(?![a-z0-9])")
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                text = read_text(path).decode("utf-8").lower()
                # Path data is letters and numbers too ("...a34 36.5..."): look at everything but the d attributes.
                text = re.sub(r'\sd="[^"]*"', " ", text)
                found = pattern.search(text)
                self.assertIsNone(found, f"names {found.group(1)!r}" if found else "")

    def test_numbers_are_kept_short(self):
        for path in svg_files():
            with self.subTest(os.path.basename(path)):
                text = read_text(path).decode("utf-8")
                self.assertIsNone(re.search(r"\d\.\d{4,}", text), "a number with more than three decimals")


class Emblem(unittest.TestCase):
    def test_one_drawing_in_every_file(self):
        """logo.svg, icon.svg and favicon.svg carry the C, the liquid and its surface word for word as make_icon.py
        gives them, and no other path."""
        parts = load_make_icon().svg_paths()
        self.assertEqual(sorted(parts), ["liquid", "ring", "surface"])
        for path in (os.path.join(IMG, "logo.svg"), os.path.join(IMG, "icon.svg"), os.path.join(WEB, "favicon.svg")):
            with self.subTest(os.path.basename(path)):
                drawn = [e.get("d") for e in parse(path).iter(SVG + "path")]
                for part, d in parts.items():
                    self.assertIn(d, drawn, part)
                self.assertEqual(len(drawn), len(parts))

    def test_the_c_is_open_and_the_liquid_is_inside_it(self):
        e = load_make_icon().EMBLEM
        cx, cy = e["centre"]
        self.assertLess(e["inner"], e["outer"])
        self.assertLess(e["cut"] - cx, e["inner"], "the cut reaches the counter: the C is open")
        self.assertAlmostEqual((e["cut"] - cx) / e["outer"], 28.5 / 51.5, places=2, msg="cut as the wordmark's C")
        self.assertLessEqual(e["liquid"], e["inner"] - 8, "a gap between the liquid and the C")
        self.assertGreater(e["level"], cy, "the liquid stands below the middle")
        self.assertLess(e["level"] + e["surface"], cy + e["liquid"])

    def test_the_brand_gradient(self):
        for path in (os.path.join(IMG, "logo.svg"), os.path.join(IMG, "icon.svg"), os.path.join(WEB, "favicon.svg"),
                     os.path.join(IMG, "wordmark.svg"), os.path.join(IMG, "nav-glow.svg")):
            with self.subTest(os.path.basename(path)):
                text = read_text(path).decode("utf-8").lower()
                for colour in BRAND:
                    self.assertIn(colour, text)

    def test_the_icon_puts_the_emblem_on_a_rounded_tile(self):
        root = parse(os.path.join(IMG, "icon.svg"))
        tile = root.find(SVG + "rect")
        self.assertIsNotNone(tile)
        self.assertEqual((tile.get("width"), tile.get("height")), ("256", "256"))
        self.assertGreater(float(tile.get("rx")), 0)
        module = load_make_icon()
        self.assertEqual(float(tile.get("rx")), module.TILE_RADIUS)
        scale, dx, dy = module.emblem_placement(256)
        group = root.find(SVG + "g")
        self.assertEqual(group.get("transform"), f"translate({dx:g} {dy:g}) scale({scale:g})")


class Wordmark(unittest.TestCase):
    def letters(self, name):
        root = parse(os.path.join(IMG, name))
        return [e.get("d") for e in root.iter(SVG + "path")]

    def test_six_letters_drawn_as_outlines(self):
        root = parse(os.path.join(IMG, "wordmark.svg"))
        groups = {g.get("id"): g for g in root.iter(SVG + "g")}
        self.assertEqual(len(groups["vw-cognac"].findall(SVG + "path")), len("COGNAC"))
        self.assertNotIn("vw-engine", groups, "the former name's second line")
        self.assertEqual(len(groups["vw-rules"].findall(SVG + "path")), 1)
        self.assertIsNone(root.find(SVG + "text"), "no font")

    def test_the_one_colour_copy_is_the_same_drawing_in_current_colour(self):
        self.assertEqual(self.letters("wordmark.svg"), self.letters("wordmark-mono.svg"))
        text = read_text(os.path.join(IMG, "wordmark-mono.svg")).decode("utf-8")
        self.assertIn('fill="currentColor"', text)
        self.assertNotIn("Gradient", text)
        self.assertIsNone(re.search(r"#[0-9a-fA-F]{3,8}\b", re.sub(r"<!--.*?-->", "", text, flags=re.S)), "a fixed colour")


class Banner(unittest.TestCase):
    def setUp(self):
        self.path = os.path.join(IMG, "banner.svg")
        self.root = parse(self.path)

    def test_size_and_fit(self):
        self.assertEqual(self.root.get("viewBox"), "0 0 2400 900")
        self.assertIn("slice", self.root.get("preserveAspectRatio", ""))
        self.assertLess(os.path.getsize(self.path), 120 * 1024)

    def test_the_parts_of_the_picture(self):
        ids = {e.get("id") for e in self.root.iter() if e.get("id")}
        for part in ("vb-sky", "vb-stars", "vb-sun-glow", "vb-sun-disc", "vb-sun-cut", "vb-city", "vb-helicopter",
                     "vb-water-shape", "vb-reflection", "vb-scrim", "vb-foreground", "vb-beach", "vb-sand-shape",
                     "vb-surf", "vb-beach-things", "vb-parasol", "vb-deck-chair", "vb-cognac", "vb-cask", "vb-bottle",
                     "vb-glass"):
            self.assertIn(part, ids)

    def test_the_bright_things_are_on_the_right(self):
        """The left 55 % (x < 1320) is left for text: the sun, its reflection and the helicopter are right of it."""
        sun = next(e for e in self.root.iter(SVG + "circle") if e.get("id") == "vb-sun-disc")
        self.assertGreater(float(sun.get("cx")) - float(sun.get("r")), 1320)
        reflection = next(e for e in self.root.iter(SVG + "g") if e.get("id") == "vb-reflection")
        sunlit = [g for g in reflection.findall(SVG + "g") if g.get("fill") in ("#ffd08a", "#ffc96e", "#ffb85e")]
        self.assertTrue(sunlit)
        for group in sunlit:
            for streak in group.findall(SVG + "rect"):
                self.assertGreater(float(streak.get("x")), 1320)
        helicopter = next(e for e in self.root.iter(SVG + "g") if e.get("id") == "vb-helicopter")
        x = float(re.match(r"translate\((-?[\d.]+)", helicopter.get("transform")).group(1))
        self.assertGreater(x - 40, 1260)
        scrim = next(e for e in self.root.iter(SVG + "linearGradient") if e.get("id") == "vb-scrim")
        stops = [(float(s.get("offset")), float(s.get("stop-opacity", "1"))) for s in scrim.findall(SVG + "stop")]
        self.assertGreaterEqual(stops[0][1], 0.6, "the scrim is dark at the left edge")
        self.assertEqual(stops[-1][1], 0.0, "and gone before the right edge")
        self.assertGreaterEqual(max(offset for offset, alpha in stops if alpha >= 0.4), 0.5)


    def test_the_beach_things_stand_right_of_the_text_and_in_a_narrow_window(self):
        """The parasol, the deck chair and the cask with the cognac are right of x = 1320 and left of x = 1900: a
        window as narrow as 16:10 shows x 520 to 1880 of the picture ("slice")."""
        things = next(e for e in self.root.iter(SVG + "g") if e.get("id") == "vb-beach-things")
        xs = [float(e.get("cx")) for e in things.iter() if e.get("cx")]
        for path in things.iter(SVG + "path"):
            xs += [float(x) for x in re.findall(r"[MLHQC](-?[\d.]+)", path.get("d"))]
        self.assertGreater(len(xs), 20)
        self.assertGreater(min(xs), 1320)
        self.assertLess(max(xs), 1900)

    def test_the_glass_holds_cognac(self):
        glass = next(e for e in self.root.iter(SVG + "g") if e.get("id") == "vb-glass")
        self.assertIn("url(#vb-drink)", [e.get("fill") for e in glass.iter()])
        drink = next(e for e in self.root.iter(SVG + "linearGradient") if e.get("id") == "vb-drink")
        self.assertIn("#f59e3b", [s.get("stop-color") for s in drink.findall(SVG + "stop")])


class IconFiles(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_make_icon()
        cls.ico = read_text(os.path.join(IMG, "cognac.ico"))
        cls.png = read_text(os.path.join(IMG, "cognac-256.png"))
        cls.entries = ico_entries(cls.ico)

    def test_the_seven_sizes(self):
        self.assertEqual([(w, h) for w, h, _, _, _ in self.entries], [(size, size) for size in SIZES])
        self.assertEqual(self.module.SIZES, SIZES)
        for width, height, planes, bits, data in self.entries:
            with self.subTest(width):
                self.assertEqual((planes, bits), (1, 32))
                w, h, pixels = png_pixels(data)
                self.assertEqual((w, h), (width, height))
                self.assertEqual(len(pixels), width * height * 4)

    def test_the_png_is_the_largest_entry(self):
        self.assertEqual(self.png, self.entries[-1][4])

    def test_what_is_drawn(self):
        """A rounded tile with clear corners, and on it the C: amber on its ring, open on its right, the counter dark
        above the liquid and the liquid amber."""
        e = self.module.EMBLEM
        cx, cy = e["centre"]
        middle = (e["outer"] + e["inner"]) / 2
        for width, _, _, _, data in self.entries:
            with self.subTest(width):
                _, _, pixels = png_pixels(data)
                scale, dx, dy = self.module.emblem_placement(width)

                def at(x, y):                       # a fraction of the icon
                    i = (int(y * width) * width + int(x * width)) * 4
                    return pixels[i:i + 4]

                def emblem(x, y):                   # a point of the emblem's grid
                    return at((x * scale + dx) / 256, (y * scale + dy) / 256)

                for corner in ((0.0, 0.0), (0.999, 0.0), (0.0, 0.999), (0.999, 0.999)):
                    self.assertEqual(at(*corner)[3], 0, "the tile's corners are clear")
                self.assertEqual(at(0.5, 0.06)[3], 255, "the tile is solid")
                self.assertEqual(at(0.5, 0.94)[3], 255)
                self.assertLess(max(at(0.5, 0.06)[:3]), 110, "the tile is dark")
                for name, point in (("left", (cx - middle, cy)), ("top", (cx, cy - middle))):
                    r, g, b, _ = emblem(*point)
                    self.assertGreater(r, 180, f"the C's {name} side is amber")
                    self.assertGreater(r - b, 60, f"the C's {name} side is amber")
                r, g, b, _ = emblem(cx, (e["level"] + e["surface"] + cy + e["liquid"]) / 2)
                self.assertGreater(r, 150, "the liquid is amber")
                self.assertGreater(r - b, 60, "the liquid is amber")
                self.assertLess(max(emblem(cx + middle, cy)[:3]), 110, "the C is open on its right")
                self.assertLess(max(emblem(cx, cy - e["inner"] / 2)[:3]), 110, "the counter is dark above the liquid")

    def test_the_packer_reads_back(self):
        module = self.module
        for data in (b"", b"a", b"abcabcabcabc" * 50, bytes(range(256)) * 9, bytes(5000)):
            self.assertEqual(zlib.decompress(module.zlib_stream(data)), data)

    def test_two_runs_give_the_same_bytes(self):
        first = self.module.build()
        second = load_make_icon().build()
        self.assertEqual(first, second)
        self.assertEqual(sorted(first), ["cognac-256.png", "cognac.ico"])
        self.assertEqual(first["cognac.ico"], self.ico, "cognac.ico is stale: run launcher/cognac/tools/make_icon.py")
        self.assertEqual(first["cognac-256.png"], self.png, "cognac-256.png is stale: run make_icon.py")

    def test_the_script_writes_the_same_files_each_time(self):
        with tempfile.TemporaryDirectory() as one, tempfile.TemporaryDirectory() as two:
            for folder in (one, two):
                done = subprocess.run([sys.executable, "-I", MAKE_ICON, "--out", folder], capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)
            for name in ("cognac.ico", "cognac-256.png"):
                self.assertEqual(read_text(os.path.join(one, name)), read_text(os.path.join(two, name)), name)
            self.assertEqual(read_text(os.path.join(one, "cognac.ico")), self.ico)
            with open(os.path.join(two, "cognac.ico"), "ab") as f:
                f.write(b"\0")
            stale = subprocess.run([sys.executable, "-I", MAKE_ICON, "--out", two, "--check"], capture_output=True, text=True)
            self.assertEqual(stale.returncode, 1)
            self.assertIn("cognac.ico", stale.stderr)
        fresh = subprocess.run([sys.executable, "-I", MAKE_ICON, "--check"], capture_output=True, text=True)
        self.assertEqual(fresh.returncode, 0, fresh.stderr)

    def test_the_script_uses_nothing_that_varies(self):
        """No clock, no random numbers, no zlib.compress (its bytes differ between zlib and zlib-ng) and no
        trigonometry (its last bit differs between C libraries)."""
        with open(MAKE_ICON, encoding="utf-8") as f:
            source = f.read()
        code = re.sub(r'""".*?"""', "", source, flags=re.S)
        code = "\n".join(line.split("#", 1)[0] for line in code.splitlines())
        for needle in ("import random", "import time", "datetime", "zlib.compress", "math.sin", "math.cos", "math.atan",
                       "os.urandom", "import PIL", "import numpy"):
            self.assertNotIn(needle, code)


if __name__ == "__main__":
    unittest.main()
