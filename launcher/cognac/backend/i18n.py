#!/usr/bin/env python3
"""Cognac Launcher: the texts the user reads, in the language of the interface.

The code is written in English; launcher/cognac/i18n/<lang>.json gives the wording of another language, keyed by the
English text:

    Msg(text, n=0)     an English text made before any request (a module's constant). It is a str and stays English
                       in the code; localize() turns it into the interface's language when an answer leaves for a page.
                       n > 0 picks the n-th other wording of the same English (catalog key "text\\x04n").
    tr(text, *args)    the text in the language of the moment, with {0}, {1:.1f}... filled in (str.format). A
                       translation whose fields do not fit falls back to the English.
    pl(forms, n=0)     the three forms (one, few, many) of the counted word "singular|plural" for plural().
    plural(count, one, few, many)   the form that goes with `count`, by the rule of the language.

English is the default. The language is set at run time by set_language() (the launcher keeps the choice in its
appearance settings); COGNAC_LANG gives the first one before any choice is saved. A text a catalog lacks is shown in
English, and a catalog that is missing or does not read leaves the interface in English: the launcher still starts.

Standard library only. Under `python -I` this folder is not on sys.path: backend/common.py and tools/leonida_launcher.py
load this file by path under the one name "cognac_i18n".
"""
from __future__ import annotations

import json
import os
import re
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))           # launcher/cognac/backend
CATALOGS = os.path.join(os.path.dirname(HERE), "i18n")      # launcher/cognac/i18n
DEFAULT_LANG = "en"
# The languages the interface offers, with their own names (the picker shows them so).
LANGUAGES = {"en": "English", "ru": "Русский"}
VARIANT = "\x04"     # key suffix: the n-th other wording of the same English text
COUNTED = "\x01"     # key prefix: the forms of a counted word
_CODE = re.compile(r"[a-z]{2,3}")

LANG = DEFAULT_LANG
_catalogs: dict[str, dict] = {}
_lock = threading.Lock()


def _catalog(code: str) -> dict:
    """The catalog of `code` ({} for English, for an unknown code and for one that does not read)."""
    if code == DEFAULT_LANG or code not in LANGUAGES:
        return {}
    with _lock:
        found = _catalogs.get(code)
        if found is not None:
            return found
        path = os.path.join(CATALOGS, code + ".json")
        catalog: dict = {}
        try:
            with open(path, encoding="utf-8") as f:
                data = json.load(f)
            if isinstance(data, dict):
                catalog = {k: v for k, v in data.items() if isinstance(k, str) and isinstance(v, str)}
        except FileNotFoundError:
            pass
        except (OSError, ValueError) as err:
            print(f"cognac: the translation {os.path.basename(path)} did not read ({type(err).__name__}: {err}); "
                  "texts are in English", file=sys.stderr)
        _catalogs[code] = catalog
        return catalog


def normalise(code) -> str:
    """A language code the interface offers: "ru", "ru-RU", "RU" -> "ru"; anything else -> "en"."""
    text = str(code or "").strip().lower().replace("_", "-").split("-")[0]
    return text if _CODE.fullmatch(text) and text in LANGUAGES else DEFAULT_LANG


def language() -> str:
    """The language of the texts now ("en" by default)."""
    return LANG


def set_language(code) -> str:
    """Sets the language of the texts; an unknown code means English. Returns the language set."""
    global LANG
    LANG = normalise(code)
    _catalog(LANG)
    return LANG


def load(lang: str | None = None) -> str:
    """Sets the language from `lang`, else COGNAC_LANG, else English. Returns the language in use."""
    return set_language(lang or os.environ.get("COGNAC_LANG") or DEFAULT_LANG)


def _key(text: str, variant: int) -> str:
    return f"{text}{VARIANT}{variant}" if variant else text


class Msg(str):
    """An English text made before any request; answers carry it in the interface's language (localize())."""

    def __new__(cls, text: str, variant: int = 0):
        self = super().__new__(cls, text)
        self._i18n_key = _key(str(text), variant)
        return self


def _lookup(key: str, english: str) -> str:
    if LANG == DEFAULT_LANG:
        return english
    found = _catalog(LANG).get(key)
    if found is None and VARIANT in key:
        found = _catalog(LANG).get(english)
    return english if found is None else found


def say(value):
    """A Msg in the language of the moment; any other value as it is."""
    key = getattr(value, "_i18n_key", None)
    if key is None or LANG == DEFAULT_LANG:
        return value
    return _lookup(key, str(value))


def tr(text: str, *args, _v: int = 0) -> str:
    """`text` in the language of the moment, with `args` put in by str.format ({0}, {1:.1f}...)."""
    if LANG != DEFAULT_LANG:
        wording = _lookup(_key(text, _v), text)
        if wording is not text:
            values = tuple(say(arg) for arg in args)
            try:
                return wording.format(*values) if values else wording
            except (IndexError, KeyError, ValueError):
                pass
    return text.format(*args) if args else text


def pl(forms: str, variant: int = 0) -> tuple[str, str, str]:
    """The three forms (one, few, many) of the counted word "singular|plural" in the language of the moment."""
    if LANG != DEFAULT_LANG:
        found = _lookup(_key(COUNTED + forms, variant), COUNTED + forms)
        if found != COUNTED + forms:
            parts = found.split("|")
            if len(parts) == 3:
                return parts[0], parts[1], parts[2]
    english = forms.split("|")
    one = english[0]
    many = english[1] if len(english) > 1 else one
    return one, many, many


def plural(count, one: str, few: str, many: str) -> str:
    """The form of a word that goes with `count`, by the rule of the language of the moment (forms from pl())."""
    try:
        n = abs(int(count))
    except (TypeError, ValueError):
        return many
    if LANG != "ru":
        return one if n == 1 else many
    if n % 10 == 1 and n % 100 != 11:
        return one
    if 2 <= n % 10 <= 4 and not 12 <= n % 100 <= 14:
        return few
    return many


def localize(data):
    """`data` (anything JSON) with every Msg in it in the language of the moment; English: `data` itself."""
    if LANG == DEFAULT_LANG:
        return data
    if isinstance(data, str):
        return say(data)
    if isinstance(data, dict):
        return {key: localize(value) for key, value in data.items()}
    if isinstance(data, (list, tuple)):
        return [localize(value) for value in data]
    return data


load()
