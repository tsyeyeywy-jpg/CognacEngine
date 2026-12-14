"""Cognac Launcher backend: what a runtime package's own starter would run, read without running it.

A runtime package (a fork of the VIctory family, for example) is started by its own files: a .cmd or .bat the user
double-clicks, often calling a PowerShell script. This module reads those files as text and works out, statically,
the command they would run: the program, its arguments in their order and with their own names, the environment
variables they set or clear, the folder they start in, the files they read (an options file, a game-folder file) and
the folders they would create. Nothing is executed: no cmd, no PowerShell, no program. A statement this reader does
not understand and that could change the command is named in `unknown`; a check of the script that would stop it now
is named in `fails`.

What is understood:

    cmd/bat     set "X=..." and set X=... (any variable: cmd hands them all to the program), %VAR%, %~dp0, %*;
                if [not] defined/exist; cd /d, pushd; call of another .cmd; powershell|pwsh -File <ps1> <switches>;
                a direct call of the runtime executable; rem, ::, echo, pause, setlocal and other harmless lines.
    PowerShell  param() switches and values; $x = ..., $x += ..., $a, $b = ...; $env:X = ...; $PSScriptRoot,
                $PSCommandPath; Join-Path, Split-Path (-Parent, -Leaf), Get-Content (read only, inside the package),
                Test-Path, Resolve-Path; "..." with $var, ${var}, $env:X and $(...); @(...), @{...}, $h['k'];
                -eq -ne -in -notin -match -notmatch -like -notlike -contains -not ! -and -or -replace -split;
                if/elseif/else; throw and exit; .Trim() and friends; Set-Location; New-Item -ItemType Directory;
                Get-ChildItem env:P_* | ... Remove-Item (the variables cleared); Remove-Item env:X;
                [Environment]::SetEnvironmentVariable; Start-Process -FilePath ... -ArgumentList ... (its arguments
                joined with spaces, then split the way a Windows program splits its command line); & <exe> @args;
                a foreach over Get-Content <file> that fills a hashtable (an options file of "key = value" lines).

No game data is involved: only the package's own text files are read, each one bounded in size.
"""
from __future__ import annotations

import ntpath
import os
import re

GAME_EXE = "game_scarlett_master.exe"
# The launcher's game folder, standing in for the starter's own while a starter is read before the folder is known.
# "<" and ">" cannot be in a Windows path, so it never meets a real one.
GAME_TOKEN = "<COGNAC_GAME_DIR>"
MAX_TEXT = 256 * 1024             # a starter or a file it reads is a few KB; a larger one is not read
MAX_DEPTH = 4                     # cmd -> cmd -> ps1 ...
STEPS = 20000                     # statements evaluated in one script at most (loops are not unrolled)
STARTER_EXTS = (".cmd", ".bat")
# The file a package's configure step writes the game's folder into (game-dir.txt, game_path.txt, gamedir.txt...).
GAME_DIR_FILE_RX = re.compile(r"game[-_ .]?(?:dir|directory|folder|path|root|location)?")
GAME_DIR_FILE_EXTS = ("", ".txt", ".cfg", ".path", ".dir")

# Environment variables a script may read that are the same for the launcher's start and the user's own start.
KNOWN_ENV = ("LOCALAPPDATA", "APPDATA", "USERPROFILE", "TEMP", "TMP", "PROGRAMFILES", "PROGRAMFILES(X86)",
             "PROGRAMW6432", "PROGRAMDATA", "SYSTEMROOT", "WINDIR", "HOMEDRIVE", "HOMEPATH", "USERNAME",
             "COMPUTERNAME", "PUBLIC", "SYSTEMDRIVE", "COMMONPROGRAMFILES", "OS", "PROCESSOR_ARCHITECTURE")


class Unknown:
    """A value the script computes in a way this reader does not follow."""

    def __init__(self, why: str):
        self.why = why

    def __repr__(self) -> str:
        return f"Unknown({self.why!r})"

    def __bool__(self) -> bool:      # never decides a branch by accident
        raise TypeError("an Unknown value decides nothing")


def is_unknown(value) -> bool:
    if isinstance(value, Unknown):
        return True
    if isinstance(value, list):
        return any(is_unknown(v) for v in value)
    return False


def read_text(path: str, limit: int = MAX_TEXT) -> str | None:
    """A small text file (UTF-8 with or without BOM, else the ANSI page), None when missing or too big."""
    try:
        if os.path.getsize(path) > limit:
            return None
        with open(path, "rb") as f:
            raw = f.read(limit + 1)
    except OSError:
        return None
    for enc in ("utf-8-sig", "utf-16") if raw[:2] in (b"\xff\xfe", b"\xfe\xff") else ("utf-8-sig", "mbcs", "latin-1"):
        try:
            return raw.decode(enc)
        except (UnicodeDecodeError, LookupError):
            continue
    return raw.decode("latin-1")


def same_file(a: str, b: str) -> bool:
    if not a or not b:
        return False
    try:
        if os.path.exists(a) and os.path.exists(b):
            return os.path.samefile(a, b)
    except OSError:
        pass
    return os.path.normcase(os.path.normpath(a)) == os.path.normcase(os.path.normpath(b))


def is_game_path(path) -> bool:
    return isinstance(path, str) and path.startswith(GAME_TOKEN)


def inside(path: str, root: str) -> bool:
    try:
        rel = os.path.relpath(os.path.normpath(path), os.path.normpath(root))
    except ValueError:              # another drive
        return False
    return not (rel == ".." or rel.startswith(".." + os.sep) or os.path.isabs(rel))


# ---------------------------------------------------------------- Windows command lines

def split_command_line(text: str) -> list[str]:
    """The arguments a Windows program (the Microsoft C runtime, Rust's std::env::args) reads from `text`:
    whitespace separates, "..." groups, 2n backslashes before a quote are n backslashes, 2n+1 are n and a quote,
    "" inside quotes is a quote."""
    args, current, in_quotes, have, i, n = [], [], False, False, 0, len(text)
    while i < n:
        c = text[i]
        if c == "\\":
            j = i
            while j < n and text[j] == "\\":
                j += 1
            count = j - i
            if j < n and text[j] == '"':
                current.append("\\" * (count // 2))
                if count % 2:
                    current.append('"')
                    i = j + 1
                else:
                    i = j
                have = True
                continue
            current.append("\\" * count)
            have = True
            i = j
            continue
        if c == '"':
            if in_quotes and i + 1 < n and text[i + 1] == '"':
                current.append('"')
                i += 2
                have = True
                continue
            in_quotes = not in_quotes
            have = True
            i += 1
            continue
        if c in " \t" and not in_quotes:
            if have:
                args.append("".join(current))
                current, have = [], False
            i += 1
            continue
        current.append(c)
        have = True
        i += 1
    if have:
        args.append("".join(current))
    return args


# ---------------------------------------------------------------- PowerShell: tokens

_OPS = {"eq", "ne", "gt", "ge", "lt", "le", "in", "notin", "match", "notmatch", "like", "notlike", "contains",
        "notcontains", "and", "or", "not", "replace", "split", "join", "is", "isnot", "ieq", "ine", "ceq", "cne",
        "imatch", "inotmatch", "ireplace", "ilike", "inotlike", "xor", "f"}


class Tok:
    __slots__ = ("kind", "value", "pos", "space")

    def __init__(self, kind, value, pos, space=False):
        self.kind, self.value, self.pos, self.space = kind, value, pos, space

    def __repr__(self) -> str:
        return f"{self.kind}:{self.value!r}"


def _dq_parts(raw: str) -> list:
    """A double-quoted string's parts: literal text and ("var", name) / ("sub", code) to expand."""
    parts, buf, i, n = [], [], 0, len(raw)
    escapes = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "a": "\a", "b": "\b"}
    while i < n:
        c = raw[i]
        if c == "`" and i + 1 < n:
            buf.append(escapes.get(raw[i + 1], raw[i + 1]))
            i += 2
            continue
        if c == '"' and i + 1 < n and raw[i + 1] == '"':
            buf.append('"')
            i += 2
            continue
        if c == "$" and i + 1 < n:
            nxt = raw[i + 1]
            if nxt == "(":
                depth, j = 1, i + 2
                while j < n and depth:
                    if raw[j] == "(":
                        depth += 1
                    elif raw[j] == ")":
                        depth -= 1
                    j += 1
                if buf:
                    parts.append("".join(buf))
                    buf = []
                parts.append(("sub", raw[i + 2:j - 1]))
                i = j
                continue
            if nxt == "{":
                j = raw.find("}", i + 2)
                if j > 0:
                    if buf:
                        parts.append("".join(buf))
                        buf = []
                    parts.append(("var", raw[i + 2:j]))
                    i = j + 1
                    continue
            m = re.match(r"(?:env:|script:|global:|local:)?[A-Za-z_][A-Za-z0-9_]*", raw[i + 1:])
            if m:
                if buf:
                    parts.append("".join(buf))
                    buf = []
                parts.append(("var", m.group(0)))
                i += 1 + len(m.group(0))
                continue
        buf.append(c)
        i += 1
    if buf:
        parts.append("".join(buf))
    return parts


def tokenize(code: str) -> list[Tok]:
    toks: list[Tok] = []
    i, n = 0, len(code)
    space = True
    while i < n:
        c = code[i]
        if c in " \t\f﻿":
            i += 1
            space = True
            continue
        if c == "`" and i + 1 < n and code[i + 1] in "\r\n":
            i += 2
            if i < n and code[i - 1] == "\r" and code[i] == "\n":
                i += 1
            space = True
            continue
        if c in "\r\n;":
            if not toks or toks[-1].kind != "nl":
                toks.append(Tok("nl", c, i))
            i += 1
            space = True
            continue
        if c == "<" and code.startswith("<#", i):
            j = code.find("#>", i + 2)
            i = n if j < 0 else j + 2
            space = True
            continue
        if c == "#":
            while i < n and code[i] not in "\r\n":
                i += 1
            continue
        start = i
        if c == "'":
            buf = []
            i += 1
            while i < n:
                if code[i] == "'":
                    if i + 1 < n and code[i + 1] == "'":
                        buf.append("'")
                        i += 2
                        continue
                    i += 1
                    break
                buf.append(code[i])
                i += 1
            toks.append(Tok("str", "".join(buf), start, space))
        elif c == '"':
            i += 1
            j = i
            while j < n:
                if code[j] == "`":
                    j += 2
                    continue
                if code[j] == '"':
                    if j + 1 < n and code[j + 1] == '"':
                        j += 2
                        continue
                    break
                if code[j] == "$" and j + 1 < n and code[j + 1] == "(":
                    depth, j = 1, j + 2
                    while j < n and depth:
                        if code[j] == "(":
                            depth += 1
                        elif code[j] == ")":
                            depth -= 1
                        j += 1
                    continue
                j += 1
            toks.append(Tok("dq", _dq_parts(code[i:j]), start, space))
            i = j + 1
        elif c == "@" and i + 1 < n and code[i + 1] in "({":
            toks.append(Tok("punct", "@" + code[i + 1], start, space))
            i += 2
        elif c == "@" and i + 1 < n and (code[i + 1].isalpha() or code[i + 1] == "_"):
            m = re.match(r"@([A-Za-z_][A-Za-z0-9_]*)", code[i:])
            toks.append(Tok("splat", m.group(1), start, space))
            i += len(m.group(0))
        elif c == "$":
            if i + 1 < n and code[i + 1] == "(":
                toks.append(Tok("punct", "$(", start, space))
                i += 2
            elif i + 1 < n and code[i + 1] == "{":
                j = code.find("}", i + 2)
                toks.append(Tok("var", code[i + 2:j], start, space))
                i = j + 1
            else:
                m = re.match(r"\$((?:env:|script:|global:|local:|using:)?[A-Za-z_][A-Za-z0-9_]*|_|\?)", code[i:])
                if not m:
                    toks.append(Tok("word", "$", start, space))
                    i += 1
                else:
                    toks.append(Tok("var", m.group(1), start, space))
                    i += len(m.group(0))
        elif c == "-" and i + 1 < n and (code[i + 1].isalpha()):
            m = re.match(r"-([A-Za-z][A-Za-z0-9_]*)(:?)", code[i:])
            toks.append(Tok("dash", m.group(1), start, space))
            i += len(m.group(0))
        elif c.isdigit() and (space or not toks or toks[-1].kind in ("punct", "op")):
            m = re.match(r"\d+(?:\.\d+)?(?:[kKmMgG][bB])?(?![A-Za-z_\\:])", code[i:])
            if m:
                toks.append(Tok("num", m.group(0), start, space))
                i += len(m.group(0))
            else:
                m = re.match(r"[^\s(){}\[\],;|=]+", code[i:])
                toks.append(Tok("word", m.group(0), start, space))
                i += len(m.group(0))
        elif code.startswith("+=", i) or code.startswith("-=", i):
            toks.append(Tok("punct", code[i:i + 2], start, space))
            i += 2
        elif code.startswith("::", i):
            toks.append(Tok("punct", "::", start, space))
            i += 2
        elif c in "(){}[],=|&!.+":
            # [type] where an expression starts (after a space, "(", ",", "=", an operator...); right after a value
            # ($x[0], $(...)[1], 'a'[0]) it is an index.
            if c == "[" and re.match(r"\[[A-Za-z_][A-Za-z0-9_.]*(?:\[\])?\]", code[i:]) and (
                    space or not toks or toks[-1].kind in ("nl", "dash", "redir")
                    or (toks[-1].kind == "punct" and toks[-1].value not in (")", "]", "}"))):
                m = re.match(r"\[([A-Za-z_][A-Za-z0-9_.]*(?:\[\])?)\]", code[i:])
                toks.append(Tok("type", m.group(1), start, space))
                i += len(m.group(0))
            else:
                toks.append(Tok("punct", c, start, space))
                i += 1
        elif c in "><" and not code.startswith("<#", i):
            m = re.match(r"\d?>>?(?:&\d)?|<", code[i:])
            toks.append(Tok("redir", m.group(0), start, space))
            i += len(m.group(0))
        else:
            m = re.match(r"[^\s(){}\[\],;|=&!\"'$]+", code[i:])
            if not m:
                i += 1
                continue
            toks.append(Tok("word", m.group(0), start, space))
            i += len(m.group(0))
        space = False
    toks.append(Tok("nl", "", n))
    toks.append(Tok("eof", "", n))
    return toks


# ---------------------------------------------------------------- PowerShell: parse

class Node:
    __slots__ = ("kind", "a", "b", "c", "text")

    def __init__(self, kind, a=None, b=None, c=None, text=""):
        self.kind, self.a, self.b, self.c, self.text = kind, a, b, c, text

    def __repr__(self) -> str:
        return f"Node({self.kind}, {self.a!r}, {self.b!r}, {self.c!r})"


class ParseError(Exception):
    pass


class Parser:
    def __init__(self, code: str):
        self.code = code
        self.toks = tokenize(code)
        self.i = 0

    # -- helpers
    def peek(self, k: int = 0) -> Tok:
        return self.toks[min(self.i + k, len(self.toks) - 1)]

    def take(self) -> Tok:
        tok = self.toks[self.i]
        self.i = min(self.i + 1, len(self.toks) - 1)
        return tok

    def at(self, kind, value=None) -> bool:
        tok = self.peek()
        return tok.kind == kind and (value is None or (tok.value.lower() if isinstance(tok.value, str) else tok.value) == value)

    def expect(self, kind, value=None) -> Tok:
        if not self.at(kind, value):
            raise ParseError(f"expected {value or kind} at {self.peek().pos}")
        return self.take()

    def skip_nl(self) -> None:
        while self.at("nl"):
            self.take()

    def text_from(self, start_tok: int) -> str:
        a = self.toks[start_tok].pos
        b = self.toks[self.i].pos if self.i < len(self.toks) else len(self.code)
        return self.code[a:b].strip()

    # -- statements
    def script(self) -> list:
        out = []
        while not self.at("eof"):
            self.skip_nl()
            if self.at("eof"):
                break
            out.append(self.statement())
        return out

    def block(self) -> list:
        self.skip_nl()
        self.expect("punct", "{")
        out = []
        while True:
            self.skip_nl()
            if self.at("punct", "}"):
                self.take()
                return out
            if self.at("eof"):
                raise ParseError("unclosed block")
            out.append(self.statement())

    def statement(self) -> Node:
        start = self.i
        try:
            node = self._statement()
        except ParseError:
            # Skip to the end of this statement (balanced braces), keep its text as an unknown one.
            self.i = start
            depth = 0
            while not self.at("eof"):
                tok = self.peek()
                if tok.kind == "punct" and tok.value in ("{", "(", "@(", "@{", "$("):
                    depth += 1
                elif tok.kind == "punct" and tok.value in ("}", ")"):
                    if depth == 0:
                        break
                    depth -= 1
                elif tok.kind == "nl" and depth == 0:
                    break
                self.take()
            return Node("unknown", text=self.text_from(start))
        node.text = self.text_from(start)
        if node.kind == "pipe" and not node.a.text:
            node.a.text = node.text         # a command or pipeline is named by its statement
        elif node.kind == "assign" and not node.c.text:
            node.c.text = node.text
        return node

    def _statement(self) -> Node:
        tok = self.peek()
        word = tok.value.lower() if tok.kind == "word" else ""
        if word == "param" and self.peek(1).kind == "punct" and self.peek(1).value == "(":
            self.take()
            return Node("param", self.param_block())
        if tok.kind == "type" and self.peek(1).kind == "word" and self.peek(1).value.lower() == "param":
            self.take()
            self.take()
            return Node("param", self.param_block())
        if word == "if":
            self.take()
            branches = []
            self.expect("punct", "(")
            cond = self.pipeline()
            self.expect("punct", ")")
            branches.append((cond, self.block()))
            other = None
            while True:
                save = self.i
                self.skip_nl()
                nxt = self.peek()
                if nxt.kind == "word" and nxt.value.lower() == "elseif":
                    self.take()
                    self.expect("punct", "(")
                    cond = self.pipeline()
                    self.expect("punct", ")")
                    branches.append((cond, self.block()))
                    continue
                if nxt.kind == "word" and nxt.value.lower() == "else":
                    self.take()
                    other = self.block()
                    break
                self.i = save
                break
            return Node("if", branches, other)
        if word == "foreach":
            self.take()
            self.expect("punct", "(")
            var = self.expect("var").value
            if not (self.at("word") and self.peek().value.lower() == "in"):
                raise ParseError("foreach without in")
            self.take()
            source = self.pipeline()
            self.expect("punct", ")")
            return Node("foreach", var, source, self.block())
        if word in ("while", "do", "for", "switch", "function", "filter", "try", "trap", "begin", "process", "end"):
            raise ParseError(word)
        if word in ("throw", "exit", "return", "break", "continue"):
            self.take()
            value = None
            if not (self.at("nl") or self.at("punct", "}") or self.at("eof")):
                value = self.pipeline()
            return Node(word, value)
        # assignment?
        save = self.i
        targets = self.assign_targets()
        if targets is not None:
            op = self.take().value
            self.skip_nl()
            if self.at("word") and self.peek().value.lower() == "if":
                raise ParseError("if as a value")
            value = self.pipeline()
            return Node("assign", targets, op, value)
        self.i = save
        return Node("pipe", self.pipeline())

    def assign_targets(self):
        targets = []
        while True:
            if not self.at("var"):
                return None
            name = self.take().value
            index = None
            if self.at("punct", "[") and not self.peek().space:
                self.take()
                index = self.expr()
                self.expect("punct", "]")
            targets.append((name, index))
            if self.at("punct", ","):
                self.take()
                continue
            if self.at("punct", "=") or self.at("punct", "+="):
                return targets
            return None

    def param_block(self) -> list:
        self.expect("punct", "(")
        params = []
        depth = 1
        attrs = []
        while depth and not self.at("eof"):
            tok = self.take()
            if tok.kind == "punct" and tok.value in ("(", "@(", "$(", "@{"):
                depth += 1
            elif tok.kind == "punct" and tok.value == ")":
                depth -= 1
            elif tok.kind == "type":
                attrs.append(tok.value.lower())
            elif tok.kind == "var" and depth == 1:
                default = None
                if self.at("punct", "="):
                    self.take()
                    default = self.expr()
                params.append((tok.value, "switch" in attrs, default))
                attrs = []
        return params

    # -- pipelines and commands
    def pipeline(self) -> Node:
        stages = [self.command_or_expr()]
        while self.at("punct", "|"):
            self.take()
            self.skip_nl()
            stages.append(self.command_or_expr())
        return stages[0] if len(stages) == 1 else Node("pipeline", stages)

    def command_or_expr(self) -> Node:
        tok = self.peek()
        if tok.kind == "punct" and tok.value == "&":
            self.take()
            target = self.primary()
            return Node("call", target, self.command_args())
        if tok.kind == "word" and tok.value.lower() not in ("if", "else", "elseif") and not self._is_number_word(tok):
            name = self.take().value
            return Node("cmd", name, self.command_args())
        return self.expr()

    @staticmethod
    def _is_number_word(tok) -> bool:
        return bool(re.fullmatch(r"\d+", tok.value))

    def command_args(self) -> list:
        args = []
        while True:
            tok = self.peek()
            if tok.kind in ("nl", "eof") or (tok.kind == "punct" and tok.value in ("|", ")", "}", "]")):
                return args
            if tok.kind == "redir":
                self.take()
                target = None
                if not tok.value.endswith(("&1", "&2")):
                    target = self.arg_value()
                args.append(("redir", tok.value, target))
                continue
            if tok.kind == "dash":
                self.take()
                name = tok.value
                # -Name:value
                if self.code[tok.pos:tok.pos + len(name) + 2].endswith(":") and not self.peek().space:
                    args.append(("param", name, self.arg_value()))
                else:
                    args.append(("param", name, None))
                continue
            if tok.kind == "punct" and tok.value == ",":
                self.take()
                args.append(("comma", None, None))
                continue
            if tok.kind == "splat":
                self.take()
                args.append(("splat", tok.value, None))
                continue
            args.append(("value", None, self.arg_value()))

    def arg_value(self) -> Node:
        tok = self.peek()
        if tok.kind == "word":
            self.take()
            parts = [tok.value]
            # a bare word may run on: bin\x.exe, or $var glued to text
            while not self.peek().space and self.peek().kind in ("word", "var", "dq", "str") and self.peek().kind != "eof":
                nxt = self.take()
                parts.append(nxt.value if nxt.kind == "word" else Node("var", nxt.value) if nxt.kind == "var"
                             else Node("dq", nxt.value) if nxt.kind == "dq" else nxt.value)
            if len(parts) == 1:
                return Node("bare", tok.value)
            return Node("concat", parts)
        return self.postfix()

    # -- expressions
    def expr(self) -> Node:
        return self.logic()

    def logic(self) -> Node:
        left = self.comparison()
        while self.at("dash") and self.peek().value.lower() in ("and", "or", "xor"):
            op = self.take().value.lower()
            self.skip_nl()
            left = Node("bin", op, left, self.comparison())
        return left

    def comparison(self) -> Node:
        left = self.array_expr()
        while self.at("dash") and self.peek().value.lower() in _OPS - {"and", "or", "xor", "not", "f"}:
            op = self.take().value.lower()
            right = self.array_expr()
            left = Node("bin", op, left, right)
        return left

    def array_expr(self) -> Node:
        first = self.unary()
        if not self.at("punct", ","):
            return first
        items = [first]
        while self.at("punct", ","):
            self.take()
            self.skip_nl()
            items.append(self.unary())
        return Node("array", items)

    def unary(self) -> Node:
        if self.at("dash") and self.peek().value.lower() == "not":
            self.take()
            return Node("not", self.unary())
        if self.at("punct", "!"):
            self.take()
            return Node("not", self.unary())
        if self.at("dash") and self.peek().value.lower() in ("split", "join"):
            op = self.take().value.lower()
            return Node("un" + op, self.unary())
        return self.postfix()

    def postfix(self) -> Node:
        node = self.primary()
        while True:
            if self.at("punct", ".") and not self.peek().space:
                self.take()
                name = self.take()
                if name.kind not in ("word", "var"):
                    raise ParseError("member")
                member = str(name.value)
                if self.at("punct", "(") and not self.peek().space:
                    self.take()
                    args = []
                    self.skip_nl()
                    while not self.at("punct", ")"):
                        args.append(self.unary())
                        self.skip_nl()
                        if self.at("punct", ","):
                            self.take()
                            self.skip_nl()
                    self.expect("punct", ")")
                    node = Node("method", node, member, args)
                else:
                    node = Node("member", node, member)
                continue
            if self.at("punct", "[") and not self.peek().space:
                self.take()
                index = self.expr()
                self.expect("punct", "]")
                node = Node("index", node, index)
                continue
            return node

    def primary(self) -> Node:
        tok = self.peek()
        if tok.kind == "str":
            self.take()
            return Node("lit", tok.value)
        if tok.kind == "dq":
            self.take()
            return Node("dq", tok.value)
        if tok.kind == "num":
            self.take()
            return Node("lit", tok.value)
        if tok.kind == "var":
            self.take()
            return Node("var", tok.value)
        if tok.kind == "type":
            self.take()
            if self.at("punct", "::"):
                self.take()
                name = self.expect("word").value
                args = []
                if self.at("punct", "("):
                    self.take()
                    self.skip_nl()
                    while not self.at("punct", ")"):
                        args.append(self.unary())
                        self.skip_nl()
                        if self.at("punct", ","):
                            self.take()
                            self.skip_nl()
                    self.expect("punct", ")")
                return Node("static", tok.value, name, args)
            return Node("cast", tok.value, self.unary())
        if tok.kind == "punct" and tok.value in ("(", "$(", "@("):
            self.take()
            self.skip_nl()
            if tok.value == "@(" and self.at("punct", ")"):
                self.take()
                return Node("array", [])
            inner = self.pipeline()
            self.skip_nl()
            self.expect("punct", ")")
            return Node("array", [inner], "force") if tok.value == "@(" else Node("group", inner)
        if tok.kind == "punct" and tok.value == "@{":
            self.take()
            pairs = []
            while True:
                self.skip_nl()
                if self.at("punct", "}"):
                    self.take()
                    break
                key = self.take()
                if key.kind not in ("word", "str", "dq", "num"):
                    raise ParseError("hashtable key")
                keyname = key.value if key.kind != "dq" else "".join(p for p in key.value if isinstance(p, str))
                self.expect("punct", "=")
                pairs.append((str(keyname), self.expr()))
            return Node("hash", pairs)
        if tok.kind == "word" and tok.value.lower() in ("$true", "$false", "$null"):
            self.take()
            return Node("lit", {"$true": True, "$false": False, "$null": None}[tok.value.lower()])
        if tok.kind == "punct" and tok.value == "{":
            # a script block: kept as code (ForEach-Object { ... })
            start = self.i
            depth = 0
            while not self.at("eof"):
                t = self.take()
                if t.kind == "punct" and t.value in ("{", "@{"):
                    depth += 1
                elif t.kind == "punct" and t.value == "}":
                    depth -= 1
                    if depth == 0:
                        break
            return Node("scriptblock", self.code[self.toks[start].pos:self.toks[self.i - 1].pos + 1])
        if tok.kind == "word":
            self.take()
            return Node("bare", tok.value)
        raise ParseError(f"unexpected {tok!r}")


# ---------------------------------------------------------------- PowerShell: evaluate

class Stop(Exception):
    """throw / exit reached: the script ends there."""

    def __init__(self, kind: str, text: str):
        super().__init__(text)
        self.kind, self.text = kind, text


def _flat(value) -> list:
    if isinstance(value, list):
        out = []
        for v in value:
            out.extend(_flat(v)) if isinstance(v, list) else out.append(v)
        return out
    if value is None:
        return []
    return [value]


def _text(value) -> str:
    if isinstance(value, bool):
        return "True" if value else "False"
    if isinstance(value, list):
        return " ".join(_text(v) for v in value)
    if isinstance(value, dict):
        return "System.Collections.Hashtable"
    return "" if value is None else str(value)


def _truth(value) -> bool:
    if isinstance(value, Unknown):
        raise TypeError
    if isinstance(value, list):
        if len(value) == 1:
            return _truth(value[0])
        return bool(value)
    if isinstance(value, str):
        return value != ""
    return bool(value)


def _eq(a, b) -> bool:
    if isinstance(a, (int, float)) and isinstance(b, str):
        try:
            return float(b) == a
        except ValueError:
            return False
    if isinstance(a, str) and isinstance(b, (int, float)):
        try:
            return float(a) == b
        except ValueError:
            return False
    if isinstance(a, str) and isinstance(b, str):
        return a.lower() == b.lower()
    if isinstance(a, bool) or isinstance(b, bool):
        return _truth(a) == _truth(b)
    return a == b


def _ps_wildcard(pattern: str) -> re.Pattern:
    out = []
    for c in pattern:
        out.append(".*" if c == "*" else "." if c == "?" else re.escape(c))
    return re.compile("^" + "".join(out) + "$", re.I | re.S)


class Script:
    """One PowerShell script, evaluated statically with the switches and values it is given."""

    def __init__(self, reader: "StarterReader", path: str, args: dict, env: dict, depth: int):
        self.reader = reader
        self.path = path
        self.dir = os.path.dirname(path)
        self.args = {k.lower(): v for k, v in args.items()}
        self.env = env                       # shared with the caller: what the script sets is the program's
        self.vars: dict = {}
        self.depth = depth
        self.steps = 0
        self.params: list = []

    def run(self) -> None:
        text = read_text(self.path)
        if text is None:
            self.reader.unknown(f"{self.reader.rel(self.path)} cannot be read")
            return
        try:
            tree = Parser(text).script()
        except (ParseError, IndexError, AttributeError) as err:
            self.reader.unknown(f"{self.reader.rel(self.path)} cannot be read as PowerShell ({err})")
            return
        try:
            self.block(tree)
        except Stop as stop:
            if stop.kind == "started":
                raise
            if stop.kind == "throw":
                self.reader.fails.append(f"{self.reader.rel(self.path)}: {stop.text}")

    # -- variables
    def get(self, name: str):
        low = name.lower()
        for scope in ("script:", "global:", "local:", "using:"):
            if low.startswith(scope):
                low = low[len(scope):]
        if low.startswith("env:"):
            return self.reader.env_value(low[4:], self.env)
        if low == "psscriptroot":
            return self.dir
        if low == "pscommandpath":
            return self.path
        if low in ("true", "false", "null"):
            return {"true": True, "false": False, "null": None}[low]
        if low == "args":
            return []
        if low in self.vars:
            return self.vars[low]
        if low in ("erroractionpreference", "progresspreference", "verbosepreference", "warningpreference"):
            return "Continue"
        return Unknown(f"${name} is not set by the script")

    def set(self, name: str, index, value, op: str, text: str) -> None:
        low = name.lower()
        if low.startswith("env:"):
            key = name[4:]
            if index is not None:
                raise Stop("unknown", text)
            if op == "+=":
                old = self.reader.env_value(key.lower(), self.env)
                value = Unknown("appended") if is_unknown(old) or is_unknown(value) else _text(old) + _text(value)
            self.reader.set_env(self.env, key, value, text)
            return
        for scope in ("script:", "global:", "local:"):
            if low.startswith(scope):
                low = low[len(scope):]
        if index is not None:
            table = self.vars.get(low)
            if not isinstance(table, dict):
                self.vars[low] = Unknown(text)
                return
            key = self.compute(index)
            if is_unknown(key):
                for k in list(table):
                    table[k] = Unknown(text)
                return
            table[_text(key).lower()] = value
            return
        if op == "+=":
            old = self.vars.get(low)
            if isinstance(old, list):
                value = old + (value if isinstance(value, list) else [value])
            elif isinstance(old, (int, float)) and isinstance(value, (int, float)):
                value = old + value
            elif isinstance(old, str):
                value = Unknown(text) if is_unknown(value) else old + _text(value)
            else:
                value = Unknown(text)
        self.vars[low] = value

    # -- statements
    def block(self, nodes: list) -> None:
        for node in nodes:
            self.steps += 1
            if self.steps > STEPS:
                self.reader.unknown(f"{self.reader.rel(self.path)} is too long to follow")
                raise Stop("exit", "too long")
            self.statement(node)

    def statement(self, node: Node) -> None:
        kind = node.kind
        if kind == "param":
            self.params = node.a
            for name, switch, default in node.a:
                low = name.lower()
                if low in self.args:
                    given = self.args[low]
                    self.vars[low] = True if (switch and given is True) else given
                elif switch:
                    self.vars[low] = False
                elif default is not None:
                    self.vars[low] = self.compute(default)
                else:
                    self.vars[low] = None
            return
        if kind == "assign":
            value = self.compute(node.c)
            targets = node.a
            if len(targets) == 1:
                name, index = targets[0]
                self.set(name, index, value, node.b, node.text)
            else:
                items = _flat(value) if not is_unknown(value) else []
                for i, (name, index) in enumerate(targets):
                    if is_unknown(value):
                        part = Unknown(node.text)
                    elif i < len(targets) - 1:
                        part = items[i] if i < len(items) else None
                    else:
                        rest = items[i:]
                        part = rest[0] if len(rest) == 1 else (rest or None)
                    self.set(name, index, part, "=", node.text)
            return
        if kind == "if":
            for cond, body in node.a:
                try:
                    value = self.compute(cond)
                    taken = _truth(value)
                except TypeError:
                    self.undecided(node, cond)
                    return
                if taken:
                    self.block(body)
                    return
            if node.b:
                self.block(node.b)
            return
        if kind == "foreach":
            self.foreach(node)
            return
        if kind == "throw":
            text = _text(self.compute(node.a)) if node.a is not None else "throw"
            raise Stop("throw", text)
        if kind in ("exit", "return"):
            raise Stop("exit", node.text)
        if kind in ("break", "continue"):
            raise Stop("exit", node.text)
        if kind == "pipe":
            self.compute(node.a, statement=True)
            return
        if kind == "unknown":
            self.reader.consider_unknown(node.text, self.path)
            return

    def undecided(self, node: Node, cond: Node) -> None:
        """A condition the reader cannot decide: what its branches would change is named."""
        writes = node.text
        if self.reader.matters(writes):
            self.reader.unknown(f"{self.reader.rel(self.path)} decides at run time: "
                                f"{self.reader.snippet(node.text.splitlines()[0])}")

    def foreach(self, node: Node) -> None:
        """The one loop that is followed: options read from a file of "key = value" lines into a hashtable."""
        source = node.b
        body_text = node.text
        file_node = None
        if source.kind == "cmd" and source.a.lower() in ("get-content", "gc", "cat", "type"):
            file_node = source
        elif source.kind == "group" and source.a.kind == "cmd" and source.a.a.lower() in ("get-content", "gc", "cat"):
            file_node = source.a
        assigned = re.search(r"\$([A-Za-z_][A-Za-z0-9_]*)\s*\[\s*\$[A-Za-z_][A-Za-z0-9_]*\s*\]\s*=", body_text)
        if file_node is not None and assigned:
            table_name = assigned.group(1).lower()
            table = self.vars.get(table_name)
            path = self.command_path(file_node)
            if isinstance(table, dict) and isinstance(path, str):
                self.reader.read_options(path, table, body_text, self.path)
                return
        if self.reader.matters(body_text):
            self.reader.unknown(f"{self.reader.rel(self.path)}: a loop the launcher does not follow: "
                                f"{self.reader.snippet(body_text.splitlines()[0])}")

    def command_path(self, cmd: Node):
        for kind, name, value in cmd.b:
            if kind == "value":
                return self.compute(value)
            if kind == "param" and name.lower() in ("path", "literalpath") and value is not None:
                return self.compute(value)
        params = [a for a in cmd.b if a[0] == "param"]
        for i, (kind, name, value) in enumerate(cmd.b):
            if kind == "param" and name.lower() in ("path", "literalpath") and i + 1 < len(cmd.b):
                return self.compute(cmd.b[i + 1][2])
        return Unknown("no path") if not params else Unknown("path")

    # -- expressions
    def compute(self, node: Node, statement: bool = False):
        kind = node.kind
        if kind == "lit":
            return node.a
        if kind == "bare":
            return node.a
        if kind == "dq":
            return self.expand(node.a)
        if kind == "concat":
            out = []
            for part in node.a:
                value = self.compute(part) if isinstance(part, Node) else part
                if is_unknown(value):
                    return value
                out.append(_text(value))
            return "".join(out)
        if kind == "var":
            return self.get(node.a)
        if kind == "group":
            return self.compute(node.a)
        if kind == "array":
            out = []
            for item in node.a:
                value = self.compute(item)
                if node.b == "force" or item.kind != "array":
                    out.extend(_flat(value)) if isinstance(value, list) else out.append(value)
                else:
                    out.append(value)
            return out
        if kind == "hash":
            return {k.lower(): self.compute(v) for k, v in node.a}
        if kind == "not":
            value = self.compute(node.a)
            if is_unknown(value):
                return Unknown(node.text or "not")
            return not _truth(value)
        if kind == "bin":
            return self.binary(node)
        if kind in ("unsplit", "unjoin"):
            value = self.compute(node.a)
            if is_unknown(value):
                return value
            if kind == "unjoin":
                return "".join(_text(v) for v in _flat(value))
            return _text(value).split()
        if kind == "index":
            base = self.compute(node.a)
            key = self.compute(node.b)
            if is_unknown(base) or is_unknown(key):
                return Unknown("index")
            if isinstance(base, dict):
                return base.get(_text(key).lower())
            if isinstance(base, list):
                try:
                    return base[int(key)]
                except (ValueError, IndexError, TypeError):
                    return None
            if isinstance(base, str):
                try:
                    return base[int(key)]
                except (ValueError, IndexError, TypeError):
                    return None
            return None
        if kind == "member":
            base = self.compute(node.a)
            if is_unknown(base):
                return base
            name = node.b.lower()
            if isinstance(base, dict):
                return base.get(name)
            if name in ("count", "length"):
                return len(base) if isinstance(base, (list, str)) else 1
            if name == "path" and isinstance(base, str):
                return base
            return Unknown(f".{node.b}")
        if kind == "method":
            return self.method(node)
        if kind == "cast":
            value = self.compute(node.b)
            if is_unknown(value):
                return value
            low = node.a.lower()
            if low in ("string",):
                return _text(value)
            if low in ("int", "int32", "int64", "long"):
                try:
                    return int(_text(value))
                except ValueError:
                    return Unknown("cast")
            if low in ("bool", "switch"):
                return _truth(value)
            return value
        if kind == "static":
            return self.static(node)
        if kind == "scriptblock":
            return Unknown("script block")
        if kind == "cmd":
            return self.command(node)
        if kind == "call":
            return self.call(node)
        if kind == "pipeline":
            return self.pipeline(node)
        return Unknown(kind)

    def expand(self, parts: list):
        out = []
        for part in parts:
            if isinstance(part, str):
                out.append(part)
                continue
            what, code = part
            if what == "var":
                value = self.get(code)
            else:
                try:
                    value = self.compute(Parser(code).pipeline())
                except (ParseError, IndexError):
                    value = Unknown(code)
            if is_unknown(value):
                return value if isinstance(value, Unknown) else Unknown(code)
            out.append(_text(value))
        return "".join(out)

    def binary(self, node: Node):
        op = node.a
        left = self.compute(node.b)
        if op in ("and", "or"):
            if is_unknown(left):
                right = self.compute(node.c)
                if not is_unknown(right) and _truth(right) == (op == "or"):
                    return op == "or"
                return Unknown(op)
            if _truth(left) == (op == "or"):
                return op == "or"
            right = self.compute(node.c)
            return right if is_unknown(right) else _truth(right)
        right = self.compute(node.c)
        if is_unknown(left) or is_unknown(right):
            return Unknown(op)
        if op.startswith("i") and op[1:] in _OPS:
            op = op[1:]
        if op in ("eq", "ne", "ceq", "cne"):
            if isinstance(left, list):
                hits = [v for v in left if _eq(v, right)]
                return hits if op in ("eq", "ceq") else [v for v in left if not _eq(v, right)]
            result = (left == right) if op in ("ceq", "cne") else _eq(left, right)
            return result if op in ("eq", "ceq") else not result
        if op in ("in", "notin"):
            found = any(_eq(v, left) for v in _flat(right))
            return found if op == "in" else not found
        if op in ("contains", "notcontains"):
            found = any(_eq(v, right) for v in _flat(left))
            return found if op == "contains" else not found
        if op in ("match", "notmatch"):
            try:
                found = re.search(_text(right), _text(left), re.I) is not None
            except re.error:
                return Unknown("regex")
            return found if op == "match" else not found
        if op in ("like", "notlike"):
            found = _ps_wildcard(_text(right)).match(_text(left)) is not None
            return found if op == "like" else not found
        if op == "replace":
            pair = _flat(right)
            pattern = _text(pair[0]) if pair else ""
            repl = _text(pair[1]) if len(pair) > 1 else ""
            try:
                return [re.sub(pattern, repl.replace("$", "\\"), _text(v), flags=re.I) for v in left] \
                    if isinstance(left, list) else re.sub(pattern, re.sub(r"\$(\d)", r"\\\1", repl), _text(left),
                                                         flags=re.I)
            except re.error:
                return Unknown("regex")
        if op == "split":
            pair = _flat(right)
            pattern = _text(pair[0]) if pair else " "
            count = int(_text(pair[1])) if len(pair) > 1 and _text(pair[1]).isdigit() else 0
            try:
                return re.split(pattern, _text(left), maxsplit=max(count - 1, 0), flags=re.I)
            except re.error:
                return Unknown("regex")
        if op == "join":
            return _text(right).join(_text(v) for v in _flat(left))
        if op in ("gt", "ge", "lt", "le"):
            try:
                a, b = float(_text(left)), float(_text(right))
            except ValueError:
                a, b = _text(left).lower(), _text(right).lower()
            return {"gt": a > b, "ge": a >= b, "lt": a < b, "le": a <= b}[op]
        return Unknown(op)

    def method(self, node: Node):
        base = self.compute(node.a)
        name = node.b.lower()
        args = [self.compute(a) for a in node.c]
        if is_unknown(base) or any(is_unknown(a) for a in args):
            return Unknown(f".{node.b}()")
        if isinstance(base, dict) and name in ("containskey", "contains"):
            return _text(args[0]).lower() in base if args else False
        if isinstance(base, list) and name == "contains":
            return any(_eq(v, args[0]) for v in base) if args else False
        text = _text(base)
        chars = _text(args[0]) if args else None
        if name == "trim":
            return text.strip(chars) if chars else text.strip()
        if name == "trimend":
            return text.rstrip(chars) if chars else text.rstrip()
        if name == "trimstart":
            return text.lstrip(chars) if chars else text.lstrip()
        if name in ("tolower", "tolowerinvariant"):
            return text.lower()
        if name in ("toupper", "toupperinvariant"):
            return text.upper()
        if name == "tostring":
            return text
        if name == "replace" and len(args) == 2:
            return text.replace(_text(args[0]), _text(args[1]))
        if name == "startswith" and args:
            return text.lower().startswith(_text(args[0]).lower())
        if name == "endswith" and args:
            return text.lower().endswith(_text(args[0]).lower())
        if name == "split" and args:
            return text.split(_text(args[0]))
        if name == "substring" and args:
            try:
                start = int(_text(args[0]))
                return text[start:start + int(_text(args[1]))] if len(args) > 1 else text[start:]
            except ValueError:
                return Unknown("substring")
        return Unknown(f".{node.b}()")

    def static(self, node: Node):
        cls, name = node.a.lower(), node.b.lower()
        args = [self.compute(a) for a in node.c]
        if cls in ("environment", "system.environment") and name == "setenvironmentvariable" and len(args) >= 2:
            if len(args) > 2 and _text(args[2]).lower() not in ("process", "0"):
                self.reader.unknown(f"{self.reader.rel(self.path)} writes a user or machine variable: "
                                    f"{self.reader.snippet(node.text)}")
                return None
            if is_unknown(args[0]):
                self.reader.consider_unknown(node.text, self.path)
                return None
            value = None if args[1] is None or args[1] == "" else args[1]
            self.reader.set_env(self.env, _text(args[0]), value, node.text)
            return None
        if cls in ("environment", "system.environment") and name == "getenvironmentvariable" and args:
            return self.reader.env_value(_text(args[0]).lower(), self.env)
        if cls in ("io.path", "system.io.path") and name == "combine" and not any(is_unknown(a) for a in args):
            return ntpath.join(*[_text(a) for a in args]) if args else ""
        if cls in ("io.path", "system.io.path") and name == "getdirectoryname" and args:
            return ntpath.dirname(_text(args[0]))
        return Unknown(f"[{node.a}]::{node.b}")

    # -- commands
    def named(self, node: Node) -> tuple[dict, list]:
        """A command's arguments: {param: value-node or True} and the positional value-nodes."""
        named, positional = {}, []
        args = node.b
        i = 0
        while i < len(args):
            kind, name, value = args[i]
            if kind == "param":
                if value is not None:
                    named[name.lower()] = value
                elif i + 1 < len(args) and args[i + 1][0] == "value":
                    named[name.lower()] = ("pending", i + 1)
                else:
                    named[name.lower()] = True
            elif kind == "value":
                positional.append((i, value))
            elif kind == "splat":
                positional.append((i, Node("var", name)))
            i += 1
        return named, positional

    def args_of(self, node: Node, switches: tuple, values: tuple) -> tuple[dict, list]:
        """Arguments of a known cmdlet: switches take no value, values take the next one; the rest are positional
        (with a comma list joined into one array)."""
        out, positional = {}, []
        args = node.b
        i = 0
        while i < len(args):
            kind, name, value = args[i]
            if kind == "param":
                low = name.lower()
                if value is not None:
                    out[low] = self.compute(value)
                elif low in switches:
                    out[low] = True
                elif i + 1 < len(args) and args[i + 1][0] == "value":
                    items = [self.compute(args[i + 1][2])]
                    i += 2
                    while i + 1 < len(args) and args[i][0] == "comma" and args[i + 1][0] == "value":
                        items.append(self.compute(args[i + 1][2]))
                        i += 2
                    out[low] = items[0] if len(items) == 1 else items
                    continue
                else:
                    out[low] = True
                i += 1
                continue
            if kind == "value":
                items = [self.compute(value)]
                i += 1
                while i + 1 < len(args) and args[i][0] == "comma" and args[i + 1][0] == "value":
                    items.append(self.compute(args[i + 1][2]))
                    i += 2
                positional.append(items[0] if len(items) == 1 else items)
                continue
            if kind == "splat":
                positional.append(self.get(name))
            i += 1
        return out, positional

    def command(self, node: Node):
        name = node.a.lower()
        if name in ("join-path",):
            opts, pos = self.args_of(node, ("resolve",), ("path", "childpath", "additionalchildpath"))
            parts = [opts.get("path"), opts.get("childpath")] if "path" in opts or "childpath" in opts else []
            parts = [p for p in parts if p is not None] + pos
            if any(is_unknown(p) for p in parts) or len(parts) < 2:
                return Unknown("Join-Path")
            return ntpath.join(_text(parts[0]), *[_text(p).lstrip("\\/") for p in _flat(parts[1:])])
        if name in ("split-path",):
            opts, pos = self.args_of(node, ("parent", "leaf", "qualifier", "noqualifier", "isabsolute", "resolve"),
                                     ("path", "literalpath"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            if is_unknown(target) or target is None:
                return Unknown("Split-Path")
            text = _text(target).rstrip("\\/") or _text(target)
            if opts.get("leaf"):
                return ntpath.basename(text)
            return ntpath.dirname(text)
        if name in ("get-content", "gc", "cat", "type"):
            opts, pos = self.args_of(node, ("raw", "wait"), ("path", "literalpath", "totalcount", "first", "head",
                                                            "encoding", "tail", "last"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            if is_unknown(target) or target is None:
                return Unknown("Get-Content")
            text = self.reader.read_file(_text(target), self.path)
            if is_unknown(text):
                return text
            if opts.get("raw"):
                return text
            lines = text.splitlines()
            count = opts.get("totalcount", opts.get("first", opts.get("head")))
            if count is not None and not is_unknown(count):
                lines = lines[:int(_text(count))]
            return lines[0] if len(lines) == 1 else lines
        if name == "test-path":
            opts, pos = self.args_of(node, ("isvalid",), ("path", "literalpath", "pathtype"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            if is_unknown(target) or target is None:
                return Unknown("Test-Path")
            path = _text(target)
            if path.lower().startswith("env:"):
                return self.reader.env_value(path[4:].lower(), self.env) is not None
            if is_game_path(path):
                return True          # the launcher's game folder: the launcher checks it before every start
            if self.reader.game_dir_file(path, self.path):
                return True          # game-dir.txt not written yet: the launcher's game folder stands in for it
            kind = _text(opts.get("pathtype", "")).lower()
            if kind == "leaf":
                return os.path.isfile(path)
            if kind == "container":
                return os.path.isdir(path)
            return os.path.exists(path)
        if name in ("resolve-path", "convert-path"):
            opts, pos = self.args_of(node, (), ("path", "literalpath"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            if is_unknown(target) or target is None:
                return Unknown("Resolve-Path")
            return _text(target) if is_game_path(_text(target)) else os.path.abspath(_text(target))
        if name in ("set-location", "cd", "sl", "push-location", "pushd", "chdir"):
            opts, pos = self.args_of(node, (), ("path", "literalpath"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            self.reader.cwd = target if not is_unknown(target) else Unknown("Set-Location")
            return None
        if name in ("new-item", "ni", "mkdir", "md"):
            opts, pos = self.args_of(node, ("force",), ("itemtype", "type", "path", "name", "value"))
            kind = _text(opts.get("itemtype", opts.get("type", "directory" if name in ("mkdir", "md") else ""))).lower()
            targets = opts.get("path")
            if targets is None and pos:
                targets = pos[0]
            if kind == "directory":
                for t in _flat(targets):
                    self.reader.dirs.append(t if not is_unknown(t) else Unknown("New-Item"))
            return None
        if name in ("start-process", "saps", "start"):
            return self.start_process(node)
        if name in ("remove-item", "ri", "del", "rm", "erase"):
            opts, pos = self.args_of(node, ("force", "recurse"), ("path", "literalpath"))
            target = opts.get("path", opts.get("literalpath"))
            if target is None and pos:
                target = pos[0]
            for t in _flat(target):
                if isinstance(t, str) and t.lower().startswith("env:"):
                    self.reader.set_env(self.env, t[4:], None, node.text)
            return None
        if name in ("write-host", "write-output", "write-verbose", "write-warning", "write-debug", "write-information",
                    "out-null", "out-host", "start-sleep", "sleep", "clear-host", "cls", "add-content",
                    "set-content", "out-file", "read-host", "pause", "wait-process", "get-date", "set-strictmode",
                    "add-type", "import-module", "get-childitem", "gci", "ls", "dir", "get-item", "gi"):
            if name in ("set-content", "out-file", "add-content"):
                self.reader.writes.append(node.text)
            if name in ("get-childitem", "gci", "ls", "dir", "get-item", "gi"):
                return self.listing(node)
            return None
        if name.lower().endswith(".exe") or "\\" in name or "/" in name:
            return self.program(Node("lit", node.a), node.b, node.text)
        if self.reader.matters(node.text):
            self.reader.unknown(f"{self.reader.rel(self.path)}: {self.reader.snippet(node.text)}")
        return Unknown(node.a)

    def listing(self, node: Node):
        opts, pos = self.args_of(node, ("force", "recurse", "file", "directory", "name"), ("path", "filter"))
        target = opts.get("path")
        if target is None and pos:
            target = pos[0]
        if isinstance(target, str) and target.lower().startswith("env:"):
            return ("envlist", target[4:])
        return Unknown("Get-ChildItem")

    def pipeline(self, node: Node):
        stages = node.a
        first = self.compute(stages[0])
        if isinstance(first, tuple) and first and first[0] == "envlist":
            pattern = first[1]
            rest = " ".join(s.text or "" for s in stages[1:]).lower() + " " + node.text.lower()
            if "remove-item" in rest:
                self.reader.clear_env(self.env, pattern, node.text)
                return None
            return Unknown("env listing")
        value = first
        for stage in stages[1:]:
            if stage.kind == "cmd" and stage.a.lower() in ("out-null", "out-host", "write-host", "write-output"):
                continue
            if stage.kind == "cmd" and stage.a.lower() in ("foreach-object", "%") and stage.b and \
                    stage.b[0][0] == "value" and stage.b[0][2].kind == "scriptblock":
                code = stage.b[0][2].a.strip()[1:-1]
                try:
                    inner = Parser(code).pipeline()
                except (ParseError, IndexError):
                    return Unknown("ForEach-Object")
                items = []
                if is_unknown(value):
                    return value
                for item in _flat(value):
                    saved = self.vars.get("_")
                    self.vars["_"] = item
                    items.append(self.compute(inner))
                    self.vars["_"] = saved
                value = items
                continue
            if self.reader.matters(stage.text or ""):
                self.reader.unknown(f"{self.reader.rel(self.path)}: {self.reader.snippet(node.text)}")
            return Unknown("pipeline")
        return value

    def start_process(self, node: Node):
        opts, pos = self.args_of(node, ("nonewwindow", "passthru", "wait", "usenewenvironment", "loaduserprofile"),
                                 ("filepath", "argumentlist", "args", "workingdirectory", "redirectstandardoutput",
                                  "redirectstandarderror", "redirectstandardinput", "windowstyle", "verb",
                                  "credential"))
        program = opts.get("filepath", pos[0] if pos else None)
        arglist = opts.get("argumentlist", opts.get("args", pos[1] if len(pos) > 1 else None))
        if opts.get("verb") is not None:
            self.reader.unknown(f"{self.reader.rel(self.path)} starts it with -Verb: {self.reader.snippet(node.text)}")
        if opts.get("usenewenvironment"):
            self.reader.unknown(f"{self.reader.rel(self.path)} starts it with a new environment")
        if is_unknown(program) or program is None:
            if self.reader.matters(node.text):
                self.reader.unknown(f"{self.reader.rel(self.path)} starts a program the launcher cannot name: "
                                    f"{self.reader.snippet(node.text)}")
            return None
        if arglist is None:
            words = []
        elif is_unknown(arglist):
            words = Unknown("ArgumentList")
        else:
            # Windows PowerShell joins the list with spaces and the program splits that line again.
            words = split_command_line(" ".join(_text(v) for v in _flat(arglist)))
        workdir = opts.get("workingdirectory")
        output = opts.get("redirectstandardoutput")
        self.reader.invoke(_text(program), words, self.path, node.text, how="Start-Process",
                           cwd=workdir, output=output)
        return None

    def call(self, node: Node):
        target = self.compute(node.a)
        if is_unknown(target):
            if self.reader.matters(node.text):
                self.reader.unknown(f"{self.reader.rel(self.path)} runs a program the launcher cannot name: "
                                    f"{self.reader.snippet(node.text)}")
            return None
        return self.program(Node("lit", _text(target)), node.b, node.text)

    def program(self, target: Node, raw_args: list, text: str):
        """`& <exe> args` or a bare path: each argument is passed as it is (arrays spread)."""
        words: list = []
        output = None
        for kind, name, value in raw_args:
            if kind == "param":
                words.append("-" + name)
                if value is not None:
                    v = self.compute(value)
                    words.append(v)
            elif kind == "value":
                v = self.compute(value)
                words.extend(_flat(v)) if isinstance(v, list) else words.append(v)
            elif kind == "splat":
                v = self.get(name)
                words.extend(_flat(v)) if isinstance(v, list) else words.append(v)
            elif kind == "redir" and value is not None:
                output = self.compute(value)
        if any(is_unknown(w) for w in words):
            words = Unknown("arguments")
        else:
            words = [_text(w) for w in words]
            if any('"' in w for w in words):
                self.reader.unknown(f"{self.reader.rel(self.path)} passes quotes inside an argument, which Windows "
                                    f"PowerShell hands on differently: {self.reader.snippet(text)}")
        program = _text(self.compute(target))
        if not os.path.isabs(program):
            program = os.path.join(self.reader.cwd if isinstance(self.reader.cwd, str) else self.dir, program)
        self.reader.invoke(program, words, self.path, text, how="call", output=output)
        return None


# ---------------------------------------------------------------- the reader

class StarterReader:
    """Reads one starter file and the scripts it calls."""

    def __init__(self, root: str, exe: str, prefix: str | None, game_dir: str | None = None, without=()):
        self.without = {name.lower().lstrip("-") for name in without}   # switches left off a script's call
        self.game_dir = game_dir or GAME_TOKEN     # what the starter's own game folder is read as
        self.game_dir_found = None           # {"source": file or variable, "value": the starter's own folder}
        self.root = os.path.abspath(root)
        self.exe = os.path.abspath(exe)
        self.prefix = (prefix or "").upper()
        self.env: dict = {}                  # the variables the starter sets (None: removed)
        self.env_from: dict = {}             # name -> the statement that set it
        self.env_clear: list = []            # name patterns cleared from the inherited environment
        self.cwd = None                      # str, Unknown or None (the starter's own folder)
        self.dirs: list = []
        self.reads: dict = {}                # what files it reads: {"options": path, "game_dir_file": path, ...}
        self.options: dict = {}              # {key: value} after the options file
        self.option_source: dict = {}        # {key: "file" | "default"}
        self.option_rules: list = []
        self.unknowns: list = []
        self.fails: list = []
        self.writes: list = []
        self.chain: list = []
        self.calls: list = []                # every program run with --execute that is the runtime
        self.others: list = []               # programs run that are not the runtime
        self.output = None
        self.params: dict = {}
        self.declared: dict = {}             # script (relative) -> the parameters its param() block declares

    # -- texts
    def rel(self, path: str) -> str:
        try:
            rel = os.path.relpath(path, self.root)
        except ValueError:
            return path
        return path if rel.startswith("..") else rel

    @staticmethod
    def snippet(text: str, size: int = 90) -> str:
        line = " ".join(str(text).split())
        return line if len(line) <= size else line[:size - 1] + "…"

    def unknown(self, text: str) -> None:
        if text not in self.unknowns:
            self.unknowns.append(text)

    def matters(self, text: str) -> bool:
        """Whether a statement may change the command: it names the environment, the runtime, an argument list,
        the folder or a program start."""
        low = str(text).lower()
        words = ("$env:", "env:", "--", "start-process", "& ", "set-location", "argumentlist", "$args",
                 os.path.basename(self.exe).lower())
        if self.prefix and self.prefix.lower() + "_" in low:
            return True
        return any(w in low for w in words) or bool(re.search(r"\$args_?\b|\$argv\b|\$arguments\b", low))

    def consider_unknown(self, text: str, path: str) -> None:
        if self.matters(text):
            self.unknown(f"{self.rel(path)}: {self.snippet(text)}")

    # -- environment
    def env_value(self, low_name: str, env: dict):
        for key, value in env.items():
            if key.lower() == low_name:
                return value
        for pattern in self.env_clear:
            if _ps_wildcard(pattern).match(low_name):
                return None
        if low_name.upper() in KNOWN_ENV or low_name.upper() in {k.upper() for k in KNOWN_ENV}:
            return os.environ.get(low_name.upper()) or os.environ.get(low_name)
        value = os.environ.get(low_name.upper(), os.environ.get(low_name))
        if value is not None and not (self.prefix and low_name.upper().startswith(self.prefix + "_")):
            return value
        return None

    def set_env(self, env: dict, name: str, value, text: str) -> None:
        for key in list(env):
            if key.lower() == name.lower() and key != name:
                del env[key]
        if is_unknown(value):
            env[name] = value if isinstance(value, Unknown) else Unknown(text)
        elif value is None or value == "":
            env[name] = None
        else:
            env[name] = _text(value)
        self.env_from[name] = text

    def clear_env(self, env: dict, pattern: str, text: str) -> None:
        if pattern not in self.env_clear:
            self.env_clear.append(pattern)
        rx = _ps_wildcard(pattern)
        for key in list(env):
            if rx.match(key):
                del env[key]

    # -- files
    def game_dir_file(self, path: str, script: str) -> str | None:
        """The full path of `path` when it is the package's game-folder file and that file is not there yet: a file
        of the package whose name says it names the game's folder (game-dir.txt, game_path.txt...), which the
        package's own configure step writes. The launcher passes its own game folder in its place, so a package that
        was never configured is read as one that was: its check of the file holds, its read gives the launcher's
        folder. None for any other path."""
        if not isinstance(path, str) or not path or is_game_path(path):
            return None
        full = os.path.normpath(path if os.path.isabs(path) else os.path.join(os.path.dirname(script), path))
        stem, ext = os.path.splitext(os.path.basename(full).lower())
        if ext not in GAME_DIR_FILE_EXTS or not GAME_DIR_FILE_RX.fullmatch(stem):
            return None
        if not inside(full, self.root) or os.path.exists(full):
            return None
        return full

    def read_file(self, path: str, script: str):
        full = path if os.path.isabs(path) else os.path.join(os.path.dirname(script), path)
        full = os.path.normpath(full)
        if not inside(full, self.root):
            return Unknown(f"reads {path} outside the package")
        if self.game_dir_file(full, script):
            self.reads["game_dir_file"] = full
            self.game_dir_found = {"source": self.rel(full), "value": None}
            return self.game_dir
        text = read_text(full)
        if text is None:
            return Unknown(f"cannot read {self.rel(full)}")
        lines = [line.strip().strip('"') for line in text.splitlines() if line.strip()]
        name = os.path.basename(full).lower()
        # A file of one line naming a folder is the starter's game folder when that folder holds the game or the
        # file's name says so (game-dir.txt): the launcher's own game folder is read in its place.
        if len(lines) == 1 and re.match(r"^(?:[A-Za-z]:[\\/]|\\\\)", lines[0]) and (
                "game" in name or os.path.isfile(os.path.join(lines[0], GAME_EXE))):
            self.reads["game_dir_file"] = full
            self.game_dir_found = {"source": self.rel(full), "value": lines[0]}
            return text.replace(lines[0], self.game_dir, 1)
        self.reads.setdefault("files", [])
        if full not in self.reads["files"]:
            self.reads["files"].append(full)
        return text

    def read_options(self, path: str, table: dict, body: str, script: str) -> None:
        """A loop of the script that fills `table` from "key = value" lines of `path`: the file is read the way the
        loop reads it (comments after ; or #, both sides trimmed, lower-cased when the loop does, unknown keys
        refused when the loop refuses them)."""
        full = os.path.normpath(path if os.path.isabs(path) else os.path.join(os.path.dirname(script), path))
        self.reads["options"] = full
        for key in table:
            self.option_source.setdefault(key, "default")
        if not os.path.isfile(full):
            return
        text = read_text(full)
        if text is None:
            self.unknown(f"{self.rel(full)} cannot be read")
            return
        lower = bool(re.search(r"tolower", body, re.I))
        strict = bool(re.search(r"containskey|-notin|-in\b", body, re.I)) and "throw" in body.lower()
        comment = "[;#]" if re.search(r"\[;#\]|\[#;\]", body) else (";" if ";" in body else "#")
        for line in text.splitlines():
            stripped = re.sub(comment + ".*$", "", line).strip()
            if not stripped:
                continue
            if "=" not in stripped:
                if strict:
                    self.fails.append(f"{self.rel(full)}: not an option: {line.strip()}")
                continue
            key, value = (part.strip() for part in stripped.split("=", 1))
            if lower:
                key, value = key.lower(), value.lower()
            if strict and key.lower() not in table:
                self.fails.append(f"{self.rel(full)}: not an option: {line.strip()}")
                continue
            table[key.lower()] = value
            self.option_source[key.lower()] = "file"
        self.options = table

    # -- programs
    def invoke(self, program: str, words, script: str, text: str, how: str, cwd=None, output=None) -> None:
        is_runtime = same_file(program, self.exe) or (not os.path.isabs(program) and same_file(
            os.path.join(os.path.dirname(script), program), self.exe))
        if not is_runtime:
            self.others.append(program)
            return
        call = {"words": words, "script": script, "text": text, "how": how,
                "cwd": cwd if cwd is not None else self.cwd, "env": dict(self.env),
                "env_clear": list(self.env_clear), "output": output}
        self.calls.append(call)
        if output is not None:
            self.output = output
        if isinstance(words, Unknown) or "--execute" in words:
            # What the starter does once the runtime runs (waits, copies its log) changes nothing of the command,
            # and files it reads then are the run's own (its log): reading stops here.
            raise Stop("started", text)

    # -- cmd
    def run_cmd(self, path: str, args: list, depth: int = 0) -> None:
        if depth > MAX_DEPTH:
            self.unknown(f"{self.rel(path)}: calls nested too deep")
            return
        text = read_text(path)
        if text is None:
            self.unknown(f"{self.rel(path)} cannot be read")
            return
        self.chain.append(path)
        here = os.path.dirname(path)
        local: dict = {}
        delayed = False
        block_depth = 0
        lines = text.splitlines()
        i = 0
        while i < len(lines):
            raw = lines[i]
            i += 1
            line = raw.strip()
            while line.endswith("^") and i < len(lines):
                line = line[:-1] + lines[i].strip()
                i += 1
            if line.startswith("@"):
                line = line[1:].lstrip()
            low = line.lower()
            if not line or low.startswith(("rem ", "::", ":")) or low == "rem":
                continue
            if block_depth:
                block_depth += line.count("(") - line.count(")")
                if self.matters(line):
                    self.unknown(f"{self.rel(path)}: inside a block: {self.snippet(line)}")
                continue
            if low.startswith("setlocal"):
                delayed = delayed or "enabledelayedexpansion" in low
                continue
            if re.match(r"(echo|pause|endlocal|title|chcp|cls|color|mode|goto|timeout|choice|ver|prompt)\b", low):
                if low.startswith("goto") and self.matters(line):
                    self.unknown(f"{self.rel(path)}: {self.snippet(line)}")
                continue
            if low.startswith("exit"):
                return
            m = re.match(r'if\s+(not\s+)?(defined|exist)\s+("[^"]*"|\S+)\s+(.*)$', line, re.I)
            if m:
                negate, what, subject, rest = m.group(1), m.group(2).lower(), m.group(3), m.group(4).strip()
                subject = self.expand_cmd(subject.strip('"'), here, local, args)
                if what == "defined":
                    holds = subject in local or any(k.lower() == subject.lower() for k in local) or (
                        self.env_value(subject.lower(), {}) is not None)
                else:
                    holds = None if is_unknown(subject) else (
                        True if is_game_path(subject) or self.game_dir_file(subject, path) else os.path.exists(subject))
                if holds is None:
                    self.unknown(f"{self.rel(path)} decides at run time: {self.snippet(line)}")
                    continue
                if negate:
                    holds = not holds
                if rest.startswith("("):
                    if not holds:
                        block_depth = rest.count("(") - rest.count(")")
                        continue
                    inner = rest[1:].strip()
                    if inner.endswith(")"):
                        inner = inner[:-1].strip()
                    if not inner:
                        continue
                    rest = inner
                elif not holds:
                    continue
                line, low = rest, rest.lower()
                if re.match(r"exit\b", low):
                    if re.search(r"exit\s+/b\s+[1-9]", low) or re.search(r"exit\s+[1-9]", low):
                        self.fails.append(f"{self.rel(path)}: {self.snippet(raw.strip())}")
                    return
                if re.match(r"(echo|goto|pause)\b", low):
                    continue
            elif low.startswith("if "):
                if self.matters(line) or "(" in line and line.rstrip().endswith("("):
                    if line.rstrip().endswith("("):
                        block_depth = line.count("(") - line.count(")")
                    if self.matters(line):
                        self.unknown(f"{self.rel(path)} decides at run time: {self.snippet(line)}")
                continue
            if low.startswith("for "):
                if self.matters(line):
                    self.unknown(f"{self.rel(path)}: {self.snippet(line)}")
                if line.rstrip().endswith("("):
                    block_depth = 1
                continue
            m = re.match(r'set\s+(/[ap]\s+)?"?([^=" ]+)=(.*)$', line, re.I)
            if m:
                name = m.group(2)
                value = m.group(3)
                if m.group(1) and m.group(1).strip().lower() == "/p" and value.lstrip().startswith("<"):
                    # set /p X=<file: the first line of a file of the package (the game folder's file, often).
                    source = self.expand_cmd(value.lstrip()[1:].strip().strip('"'), here, local, args)
                    text = Unknown(line) if is_unknown(source) else self.read_file(source, path)
                    if is_unknown(text):
                        self.consider_unknown(line, path)
                        continue
                    first = next((part for part in str(text).splitlines() if part.strip()), "")
                    value = first.strip()
                elif m.group(1):
                    self.consider_unknown(line, path)
                    continue
                else:
                    if value.endswith('"') and line[len("set"):].lstrip().startswith('"'):
                        value = value[:-1]
                    value = self.expand_cmd(value, here, local, args)
                if name.upper().endswith("GAME_DIR") and not is_unknown(value) and not is_game_path(value):
                    # The game folder is the launcher's to pass.
                    self.game_dir_found = {"source": name, "value": value}
                    value = self.game_dir
                local[name] = value
                self.set_env(self.env, name, value if value != "" else None, line)
                continue
            m = re.match(r'(cd|chdir|pushd)\s+(/d\s+)?(.+)$', line, re.I)
            if m:
                target = self.expand_cmd(m.group(3).strip().strip('"'), here, local, args)
                self.cwd = target
                continue
            m = re.match(r'call\s+(.+)$', line, re.I)
            if m:
                words = split_command_line(self.expand_cmd(m.group(1), here, local, args, keep_unknown=True))
                if words and words[0].lower().endswith((".cmd", ".bat")):
                    target = words[0] if os.path.isabs(words[0]) else os.path.join(here, words[0])
                    self.run_cmd(os.path.normpath(target), words[1:], depth + 1)
                    continue
                line = m.group(1)
            expanded = self.expand_cmd(line, here, local, args, keep_unknown=True)
            if is_unknown(expanded):
                self.consider_unknown(line, path)
                continue
            words = split_command_line(expanded)
            if not words:
                continue
            if words[0].lower() == "start":
                words = words[1:]
                while words and (words[0].startswith("/") or words[0] == ""):
                    words = words[1:]
                if words and not words[0].lower().endswith(".exe") and len(words) > 1 and \
                        '"' + words[0] + '"' in expanded and not os.path.splitext(words[0])[1]:
                    words = words[1:]           # a window title
            if not words:
                continue
            program = words[0]
            base = os.path.basename(program).lower()
            if base in ("powershell", "powershell.exe", "pwsh", "pwsh.exe"):
                self.cmd_powershell(words[1:], path, here, depth, line)
                continue
            target = program if os.path.isabs(program) else os.path.join(self.cwd if isinstance(self.cwd, str) else here,
                                                                          program)
            redirect = None
            rest = words[1:]
            for j, w in enumerate(rest):
                if w in (">", "1>", ">>", "1>>") and j + 1 < len(rest):
                    redirect = rest[j + 1]
                    rest = rest[:j]
                    break
            self.invoke(os.path.normpath(target), rest, path, line, how="cmd", output=redirect)

    def cmd_powershell(self, words: list, path: str, here: str, depth: int, line: str) -> None:
        i = 0
        script, args = None, []
        while i < len(words):
            w = words[i]
            lw = w.lower()
            if lw in ("-file", "-f") and i + 1 < len(words):
                script = words[i + 1]
                args = words[i + 2:]
                break
            if lw in ("-command", "-c", "-encodedcommand", "-ec", "-e"):
                if self.matters(" ".join(words[i:])):
                    self.unknown(f"{self.rel(path)} runs PowerShell code inline: {self.snippet(line)}")
                return
            if lw in ("-executionpolicy", "-ep", "-windowstyle", "-w", "-version", "-inputformat", "-outputformat",
                      "-configurationname", "-workingdirectory", "-wd"):
                i += 2
                continue
            i += 1
        if script is None:
            return
        target = os.path.normpath(script if os.path.isabs(script) else os.path.join(here, script))
        given: dict = {}
        j = 0
        while j < len(args):
            a = args[j]
            if a.startswith("-") and len(a) > 1 and a[1].isalpha():
                name = a[1:]
                if ":" in name:
                    name, value = name.split(":", 1)
                    given[name] = True if value.lower() in ("$true", "true") else value
                elif j + 1 < len(args) and not (args[j + 1].startswith("-") and len(args[j + 1]) > 1
                                                and args[j + 1][1].isalpha()):
                    given[name] = ("value", args[j + 1])
                    j += 1
                else:
                    given[name] = True
            j += 1
        for name in list(given):
            if name.lower() in self.without:
                del given[name]
        self.run_ps1(target, given, depth + 1)

    def run_ps1(self, path: str, given: dict, depth: int) -> None:
        if depth > MAX_DEPTH:
            self.unknown(f"{self.rel(path)}: calls nested too deep")
            return
        if not inside(path, self.root):
            self.unknown(f"{path} is outside the package")
            return
        self.chain.append(path)
        script = Script(self, path, {}, self.env, depth)
        # A switch is True; a value given after its name is matched once the param() block says which it is.
        text = read_text(path) or ""
        try:
            declared = next((n.a for n in Parser(text).script() if n.kind == "param"), [])
        except (ParseError, IndexError, AttributeError):
            declared = []
        params = {name.lower(): switch for name, switch, _ in declared}
        self.declared[self.rel(path)] = [{"name": name, "switch": bool(switch), "given": name.lower() in
                                          {k.lower() for k in given}} for name, switch, _ in declared]
        args = {}
        for name, value in given.items():
            low = name.lower()
            if isinstance(value, tuple):
                if params.get(low):             # a switch followed by a positional word
                    args[low] = True
                else:
                    args[low] = value[1]
            else:
                args[low] = value
        self.params.update(args)
        script.args = args
        script.run()

    def expand_cmd(self, text: str, here: str, local: dict, args: list, keep_unknown: bool = False):
        def var(m):
            name = m.group(1)
            if name == "*":
                return " ".join(args)
            if name.isdigit():
                k = int(name)
                return args[k - 1] if 0 < k <= len(args) else ""
            if name.startswith("~"):
                mods, _, digit = name[1:].rpartition("0") if name.endswith("0") else (None, None, None)
                if digit is not None and mods is not None and set(mods) <= set("dpnxf"):
                    base = os.path.join(here, "")
                    if mods in ("dp", "pd"):
                        return base
                    return m.group(0)
                return m.group(0)
            if ":" in name:
                return m.group(0)
            for key, value in local.items():
                if key.lower() == name.lower():
                    return value or ""
            value = self.env_value(name.lower(), {})
            return value if value is not None else m.group(0)

        out = re.sub(r"%(\*|\d|~[a-z]*\d|[A-Za-z_][A-Za-z0-9_()]*(?::[^%]*)?)%?", lambda m: var(m)
                     if m.group(0).endswith("%") or m.group(1) == "*" or m.group(1)[0].isdigit()
                     or m.group(1).startswith("~") else m.group(0), text)
        if re.search(r"%[A-Za-z_][A-Za-z0-9_]*:[^%]*%", out):
            return Unknown(text) if keep_unknown else out
        return out


def read_starter(root: str, starter: str, exe: str, prefix: str | None, game_dir: str | None = None,
                 without=()) -> dict:
    """What `starter` (a .cmd/.bat of the package) would run, read statically: {file, chain, runs, calls, args, env,
    env_clear, cwd, dirs, reads, options, option_source, params, output, unknown, fails, others, without}. `runs` is
    True when it starts the runtime `exe` with --execute. `without`: switches (as "SeriesS") left off when the starter
    calls a PowerShell script, as that script is started without them."""
    reader = StarterReader(root, exe, prefix, game_dir, without)
    try:
        reader.run_cmd(os.path.abspath(starter), [])
    except Stop:
        pass                # the runtime is started: the rest of the starter does not change the command
    calls = [c for c in reader.calls if isinstance(c["words"], list) and "--execute" in c["words"]
             or isinstance(c["words"], Unknown)]
    call = calls[0] if calls else (reader.calls[0] if reader.calls else None)
    result = {
        "file": os.path.relpath(starter, root),
        "chain": [reader.rel(p) for p in reader.chain],
        "runs": call is not None and (isinstance(call["words"], Unknown) or "--execute" in call["words"]),
        "args": call["words"] if call else None,
        "env": call["env"] if call else dict(reader.env),
        "env_clear": call["env_clear"] if call else list(reader.env_clear),
        "cwd": call["cwd"] if call else reader.cwd,
        "how": call["how"] if call else None,
        "script": reader.rel(call["script"]) if call else None,
        "statement": reader.snippet(call["text"], 160) if call else None,
        "output": call["output"] if call else None,
        "dirs": reader.dirs,
        "reads": reader.reads,
        "options": dict(reader.options),
        "option_source": dict(reader.option_source),
        "params": dict(reader.params),
        "declared": {script: list(items) for script, items in reader.declared.items()},
        "unknown": list(reader.unknowns),
        "fails": list(reader.fails),
        "others": list(reader.others),
        "calls": len(reader.calls),
        "env_from": dict(reader.env_from),
        "game_dir": reader.game_dir_found,
        "without": [name.lstrip("-") for name in without],
    }
    if len(calls) > 1:
        result["unknown"].append(f"{result['file']} starts the runtime {len(calls)} times")
    return result


def starters_of(root: str) -> list[str]:
    """The .cmd/.bat files at the top of a package (small ones only), sorted by name."""
    try:
        names = sorted(os.listdir(root), key=str.lower)
    except OSError:
        return []
    out = []
    for name in names:
        path = os.path.join(root, name)
        if name.lower().endswith(STARTER_EXTS) and os.path.isfile(path):
            try:
                if os.path.getsize(path) <= 64 * 1024:
                    out.append(path)
            except OSError:
                continue
    return out


def mentions_execute(root: str) -> bool:
    """Cheap test for a scan: does a starter at the top of `root` (or a script it names in bin\\) mention an .exe
    and --execute? Reads small text files only."""
    for path in starters_of(root):
        text = (read_text(path, 64 * 1024) or "").lower()
        if "--execute" in text and ".exe" in text:
            return True
        for script in re.findall(r'-file\s+"?([^"\r\n]+?\.ps1)', text):
            script = script.replace("%~dp0", "").strip()
            full = os.path.normpath(os.path.join(root, script))
            if inside(full, root):
                body = (read_text(full, 64 * 1024) or "").lower()
                if "--execute" in body:
                    return True
    return False
