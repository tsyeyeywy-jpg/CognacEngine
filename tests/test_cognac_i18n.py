"""The launcher's texts in the interface's language: launcher/cognac/backend/i18n.py, web/js/i18n.js, their catalogs.

    python -I tests/test_cognac_i18n.py

The code is written with the English text; launcher/cognac/i18n/ru.json (Python) and web/js/i18n/ru.js (the page)
give the Russian. These tests check that every module can reach Msg/tr/pl and t/pl (an update once shipped the calls
without the modules, and the launcher did not start), that every text of the Python code has its Russian, and that a
translation has the same {0} fields as its English. No game data.
"""
from __future__ import annotations

import ast
import glob
import importlib.util
import json
import os
import re
import shutil
import string
import subprocess
import tempfile
import unittest
import unittest.mock

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COGNAC = os.path.join(REPO, "launcher", "cognac")
WEB_JS = os.path.join(COGNAC, "web", "js")
I18N_PY = os.path.join(COGNAC, "backend", "i18n.py")
NODE = shutil.which("node")
# The Python files that call Msg/tr/pl: the server, the backend modules and the core the backend loads.
PY_FILES = sorted([os.path.join(COGNAC, "server.py"), os.path.join(REPO, "tools", "leonida_launcher.py")]
                  + glob.glob(os.path.join(COGNAC, "backend", "*.py")))
I18N_NAMES = ("Msg", "tr", "pl")


def _load_i18n(name: str = "cognac_i18n_under_test"):
    """A fresh copy of backend/i18n.py (its language and catalogs are its own, not the launcher's)."""
    spec = importlib.util.spec_from_file_location(name, I18N_PY)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _py_catalog() -> dict:
    with open(os.path.join(COGNAC, "i18n", "ru.json"), encoding="utf-8") as f:
        return json.load(f)


def _js_catalog() -> dict:
    with open(os.path.join(WEB_JS, "i18n", "ru.js"), encoding="utf-8") as f:
        text = f.read()
    return json.loads(text[text.index("export default") + len("export default"):].strip().rstrip(";"))


def _module_names(tree: ast.Module) -> set:
    """The names a module binds at its top level."""
    names = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, (ast.Import, ast.ImportFrom)):
            names.update((alias.asname or alias.name).split(".")[0] for alias in node.names)
        elif isinstance(node, (ast.Assign, ast.AnnAssign)):
            for target in node.targets if isinstance(node, ast.Assign) else [node.target]:
                for leaf in ast.walk(target):
                    if isinstance(leaf, ast.Name):
                        names.add(leaf.id)
    return names


def _calls(tree: ast.Module):
    """(function name, first argument, variant, line) of every Msg/tr/pl call with a literal text."""
    for node in ast.walk(tree):
        if (isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in I18N_NAMES
                and node.args and isinstance(node.args[0], ast.Constant) and isinstance(node.args[0].value, str)):
            variant = 0
            if node.func.id != "tr" and len(node.args) > 1 and isinstance(node.args[1], ast.Constant):
                variant = node.args[1].value
            yield node.func.id, node.args[0].value, variant, node.lineno


def _fields(text: str) -> list:
    return sorted(field for _, field, _, _ in string.Formatter().parse(text) if field is not None)


class PythonModule(unittest.TestCase):
    """backend/i18n.py itself."""

    def setUp(self):
        with unittest.mock.patch.dict(os.environ):
            os.environ.pop("COGNAC_LANG", None)     # the default, whatever this PC has set
            self.i18n = _load_i18n()
        self.catalog = _py_catalog()

    def test_english_by_default(self):
        self.assertEqual(self.i18n.LANG, "en")
        key = "RTX 3060 — sharp, stable 20 FPS"
        self.assertEqual(self.i18n.tr(key), key)
        self.assertEqual(self.i18n.localize({"a": [self.i18n.Msg(key)]}), {"a": [key]})

    def test_russian_when_chosen(self):
        self.assertEqual(self.i18n.set_language("ru"), "ru")
        key = "RTX 3060 — sharp, stable 20 FPS"
        msg = self.i18n.Msg(key)
        self.assertEqual(msg, key, "a Msg stays English in the code")
        self.assertEqual(self.i18n.localize({"a": [msg], "b": 1}), {"a": [self.catalog[key]], "b": 1})
        self.assertEqual(self.i18n.tr(key), self.catalog[key])
        self.assertEqual(self.i18n.set_language("en"), "en")
        self.assertEqual(self.i18n.localize(msg), key)

    def test_a_variant_and_its_fallback(self):
        self.i18n.set_language("ru")
        self.assertEqual(self.i18n.localize(self.i18n.Msg("Check", 1)), self.catalog["Check\x041"])
        self.assertEqual(self.i18n.tr("Check", _v=1), self.catalog["Check\x041"])
        self.assertEqual(self.i18n.tr("Check", _v=9), self.i18n.tr("Check"))
        self.assertEqual(self.i18n.tr("no such text in any catalog"), "no such text in any catalog")

    def test_tr_fills_the_translation(self):
        self.i18n.set_language("ru")
        key = 'Parameter "{0}" is longer than {1} characters.'
        self.assertEqual(self.i18n.tr(key, "name", 100), self.catalog[key].format("name", 100))
        self.assertEqual(self.i18n.tr("from {0:g} to {1:g}", 1.5, 3), self.catalog["from {0:g} to {1:g}"].format(1.5, 3))
        self.i18n.set_language("en")
        self.assertEqual(self.i18n.tr(key, "name", 100), key.format("name", 100))

    def test_a_translation_whose_fields_do_not_fit_falls_back_to_english(self):
        self.i18n.set_language("ru")
        self.i18n._catalogs["ru"] = {"A {0}": "Б {5}"}
        self.assertEqual(self.i18n.tr("A {0}", 1), "A 1")

    def test_the_forms_of_a_counted_word(self):
        self.assertEqual(self.i18n.pl("file|files"), ("file", "files", "files"))
        self.assertEqual(self.i18n.plural(1, *self.i18n.pl("file|files")), "file")
        self.assertEqual(self.i18n.plural(5, *self.i18n.pl("file|files")), "files")
        self.i18n.set_language("ru")
        forms = tuple(self.catalog["\x01file|files"].split("|"))
        self.assertEqual(self.i18n.pl("file|files"), forms)
        self.assertEqual(self.i18n.pl("pipeline|pipelines", 1),
                         tuple(self.catalog["\x01pipeline|pipelines\x041"].split("|")))
        self.assertEqual(self.i18n.pl("gizmo|gizmos"), ("gizmo", "gizmos", "gizmos"))
        self.assertEqual([self.i18n.plural(n, *forms) for n in (1, 3, 5, 11, 21)],
                         [forms[0], forms[1], forms[2], forms[2], forms[0]])

    def test_unknown_codes_mean_english(self):
        self.assertEqual(self.i18n.load("xx"), "en")
        self.assertEqual(self.i18n.load("../ru"), "en", "a code that is not a language's reads nothing")
        self.assertEqual(self.i18n.load("ru-RU"), "ru")
        with unittest.mock.patch.dict(os.environ, {"COGNAC_LANG": "ru"}):
            self.assertEqual(self.i18n.load(), "ru")
        with unittest.mock.patch.dict(os.environ, {"COGNAC_LANG": "en"}):
            self.assertEqual(self.i18n.load(), "en")

    def test_a_catalog_that_does_not_read_leaves_english(self):
        with tempfile.TemporaryDirectory() as folder:
            with open(os.path.join(folder, "ru.json"), "w", encoding="utf-8") as f:
                f.write("{ not json")
            self.i18n.CATALOGS = folder
            self.i18n._catalogs.clear()
            with unittest.mock.patch("sys.stderr"):
                self.i18n.set_language("ru")
        self.assertEqual(self.i18n.tr("Check", _v=1), "Check")


class PythonCode(unittest.TestCase):
    """The launcher's Python files and ru.json."""

    def test_every_file_that_calls_msg_tr_pl_has_them(self):
        for path in PY_FILES:
            with self.subTest(file=os.path.relpath(path, REPO)):
                with open(path, encoding="utf-8") as f:
                    tree = ast.parse(f.read())
                used = {node.id for node in ast.walk(tree)
                        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id in I18N_NAMES}
                self.assertLessEqual(used, _module_names(tree))

    def test_every_text_of_the_code_has_its_russian(self):
        catalog = _py_catalog()
        missing = []
        for path in PY_FILES:
            with open(path, encoding="utf-8") as f:
                tree = ast.parse(f.read())
            for name, text, variant, line in _calls(tree):
                key = "\x01" + text if name == "pl" else text
                if key not in catalog and f"{key}\x04{variant}" not in catalog:
                    missing.append(f"{os.path.relpath(path, REPO)}:{line}: {text[:70]}")
        self.assertEqual(missing, [], "texts without a translation in launcher/cognac/i18n/ru.json")

    def test_a_translation_has_the_fields_of_its_english(self):
        wrong = [key for key, text in _py_catalog().items() if not key.startswith("\x01") and _fields(key) != _fields(text)]
        self.assertEqual(wrong, [])


class PageCode(unittest.TestCase):
    """web/js/i18n.js, ru.js and the modules that import them."""

    def test_every_relative_import_of_the_page_is_a_file(self):
        for path in glob.glob(os.path.join(WEB_JS, "**", "*.js"), recursive=True):
            with open(path, encoding="utf-8") as f:
                text = f.read()
            code = re.sub(r"^\s*(//|/?\*).*$", "", text, flags=re.M)     # an import shown in a comment is not one
            for target in re.findall(r'(?:\bfrom|^import)\s+"(\.{1,2}/[^"]+)"', code, re.M):
                with self.subTest(module=os.path.relpath(path, WEB_JS), imports=target):
                    self.assertTrue(os.path.isfile(os.path.normpath(os.path.join(os.path.dirname(path), target))))

    def test_a_translation_has_the_fields_of_its_english(self):
        fields = lambda text: sorted(set(re.findall(r"\{\d+\}", text)))   # noqa: E731
        wrong = [key for key, text in _js_catalog().items() if not key.startswith("\x01") and fields(key) != fields(text)]
        self.assertEqual(wrong, [])

    @unittest.skipIf(NODE is None, "Node.js is not on the PATH")
    def test_t_and_pl_in_node(self):
        url = "file:///" + os.path.join(WEB_JS, "i18n.js").replace(os.sep, "/").lstrip("/")

        def run(stored):
            script = ("globalThis.localStorage = { getItem: () => %s, setItem: () => {} };\n" % json.dumps(stored)
                      + f"const {{ t, pl, lang }} = await import({json.dumps(url)});\n"
                      "const x = 3;\n"
                      "console.log(JSON.stringify([lang, t('Shaders'), t('Check', 1), t('Check', 9), t('no such text'),\n"
                      "  t`Copied: ${x}.`, t(1)`Preview mode: ${'Explorer'} would have opened`, t`no ${x} such`,\n"
                      "  pl('file|files'), pl('gizmo|gizmos')]));\n")
            done = subprocess.run([NODE, "--input-type=module", "-e", script], capture_output=True, timeout=60,
                                  check=False, encoding="utf-8")
            self.assertEqual(done.returncode, 0, done.stderr)
            return json.loads(done.stdout)

        self.assertEqual(run(None), ["en", "Shaders", "Check", "Check", "no such text", "Copied: 3.",
                                     "Preview mode: Explorer would have opened", "no 3 such",
                                     ["file", "files", "files"], ["gizmo", "gizmos", "gizmos"]])
        catalog = _js_catalog()
        self.assertEqual(run("ru"), [
            "ru", "Шейдеры", catalog["Check\x041"], catalog.get("Check", "Check"), "no such text",
            catalog["Copied: {0}."].replace("{0}", "3"),
            catalog["Preview mode: {0} would have opened\x041"].replace("{0}", "Explorer"), "no 3 such",
            catalog["\x01file|files"].split("|"), ["gizmo", "gizmos", "gizmos"]])


if __name__ == "__main__":
    unittest.main()
