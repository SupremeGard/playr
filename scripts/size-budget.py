#!/usr/bin/env python3
"""Check the checked-in file/function size-budget ratchet.

Measures production Rust lines per file, production lines per function body
(from the `fn` line through the closing brace), and parameter counts.  The
lexer blanks comments, string/char literals and inline test-only cfg items
while preserving line numbers, so formatting/documentation changes cannot
move the ratchet.

Defaults: file <= 1000 production lines, function <= 100 lines, arguments <= 5.
Recorded over-budget entries live in size-budget.toml at the repository root.
Integration test targets are measured unless declared test-only via cfg(test)
or a test feature.
Requires Python 3.11+ for the stdlib `tomllib` module; no third-party
dependencies.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

FILE_LINES_BUDGET = 1000
FUNCTION_LINES_BUDGET = 100
FUNCTION_ARGS_BUDGET = 5
TEST_FEATURES = ("vistora-tests",)

ROOT = Path(__file__).resolve().parent.parent
BASELINE_NAME = "size-budget.toml"

HEADER = """\
# File and function size-budget ratchet for playr.
# Generated with: python3 scripts/size-budget.py --update
# Budgets: file production lines <= 1000, function body lines <= 100,
# arguments <= 5. Only metrics over the default budget are recorded.
# Delete or ratchet entries down as the linked issues land; never raise them.
"""


@dataclass
class FunctionMeasure:
    path: str
    name: str
    lines: int
    args: int


@dataclass
class FileMeasure:
    path: str
    lines: int
    functions: list[FunctionMeasure] = field(default_factory=list)


@dataclass
class FileEntry:
    path: str
    max_lines: int
    issue: int


@dataclass
class FunctionEntry:
    path: str
    name: str
    max_lines: int | None
    max_args: int | None
    issue: int


def blank_literals_and_comments(
    text: str, *, preserve_string_literals: bool = False
) -> str:
    """Return text with comments and string/char literals replaced by spaces.

    Newlines are preserved so character offsets and line numbers stay exact.
    With `preserve_string_literals`, plain `"..."` literal tokens stay intact
    so declaration scanning can read `cfg(feature = "...")` values; raw, byte,
    and char literals are still blanked.
    """
    out = list(text)
    n = len(text)

    def blank(start: int, end: int) -> None:
        for pos in range(start, min(end, n)):
            if out[pos] != "\n":
                out[pos] = " "

    def is_ident_char(ch: str | None) -> bool:
        return bool(ch) and (ch.isalnum() or ch in "_")

    i = 0
    while i < n:
        ch = text[i]

        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            j = i + 2
            while j < n and text[j] != "\n":
                j += 1
            blank(i, j)
            i = j
            continue

        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            j = i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            blank(i, j)
            i = j
            continue

        prefix_len = 0
        raw = False
        if ch == "r" and not is_ident_char(text[i - 1] if i else None):
            prefix_len = 1
            raw = True
        elif ch in "bc" and i + 1 < n and text[i + 1] == "r" and not is_ident_char(
            text[i - 1] if i else None
        ):
            prefix_len = 2
            raw = True
        if raw:
            j = i + prefix_len
            hashes = 0
            while j < n and text[j] == "#":
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                close = '"' + "#" * hashes
                end = text.find(close, j + 1)
                end = n if end < 0 else end + len(close)
                blank(i, end)
                i = end
                continue

        string_start = -1
        if ch == '"':
            string_start = i
        elif ch in "bc" and i + 1 < n and text[i + 1] == '"' and not is_ident_char(
            text[i - 1] if i else None
        ):
            string_start = i
        if string_start >= 0:
            j = string_start + (2 if ch in "bc" else 1)
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            if not (preserve_string_literals and ch == '"'):
                blank(i, j)
            i = j
            continue

        if ch == "'":
            if i + 1 < n and text[i + 1] == "\\":
                j = i + 2
                while j < n and text[j] != "'":
                    if text[j] == "\\":
                        j += 1
                    j += 1
                j = min(j + 1, n)
                blank(i, j)
                i = j
                continue
            if i + 2 < n and text[i + 2] == "'":
                blank(i, i + 3)
                i += 3
                continue

        i += 1
    return "".join(out)


TOKEN_RE = re.compile(
    r"r#[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_]*|[0-9][A-Za-z0-9_]*|->|=>|::|[^\s]"
)
DECLARATION_TOKEN_RE = re.compile(
    r'r#[A-Za-z_][A-Za-z0-9_]*|"(?:\\.|[^"\\])*"|'
    r"[A-Za-z_][A-Za-z0-9_]*|[0-9][A-Za-z0-9_]*|->|=>|::|[^\s]"
)


def tokenize_declarations(text: str) -> list[str]:
    sanitized = blank_literals_and_comments(text, preserve_string_literals=True)
    return DECLARATION_TOKEN_RE.findall(sanitized)


def tokenize_with_lines(text: str) -> list[tuple[str, int]]:
    tokens: list[tuple[str, int]] = []
    line = 1
    last_position = 0
    for match in TOKEN_RE.finditer(text):
        line += text.count("\n", last_position, match.start())
        last_position = match.start()
        tokens.append((match.group(0), line))
    return tokens


def strip_for_measure(
    text: str, *, test_features: tuple[str, ...] = TEST_FEATURES
) -> str:
    return blank_declaration_test_items(text, test_features=test_features)


def production_line_count(lines: list[str], start: int = 0, end: int | None = None) -> int:
    stop = len(lines) if end is None else end
    return sum(1 for line in lines[start:stop] if line.strip())


def count_params(tokens: list[tuple[str, int]]) -> int:
    if not tokens:
        return 0
    depth = {"(": 0, "[": 0, "{": 0, "<": 0}
    closer = {")": "(", "]": "[", "}": "{", ">": "<"}
    count = 0
    segment_has_token = False
    for token, _line in tokens:
        if token in ("(", "[", "{", "<"):
            depth[token] += 1
            segment_has_token = True
        elif token in (")", "]", "}", ">"):
            opener = closer[token]
            if depth[opener] > 0:
                depth[opener] -= 1
            segment_has_token = True
        elif token == "," and all(value == 0 for value in depth.values()):
            if segment_has_token:
                count += 1
                segment_has_token = False
        else:
            segment_has_token = True
    if segment_has_token:
        count += 1
    return count


def find_matching(tokens: list[tuple[str, int]], start: int, opener: str, closer: str) -> int | None:
    depth = 0
    for idx in range(start, len(tokens)):
        token = tokens[idx][0]
        if token == opener:
            depth += 1
        elif token == closer:
            depth -= 1
            if depth == 0:
                return idx
    return None


def find_generic_end(tokens: list[tuple[str, int]], start: int) -> int | None:
    depth = 0
    for idx in range(start, len(tokens)):
        token = tokens[idx][0]
        if token == "<":
            depth += 1
        elif token == ">":
            depth -= 1
            if depth == 0:
                return idx
    return None


def find_body_open(tokens: list[tuple[str, int]], start: int) -> tuple[int | None, int | None]:
    """Return (brace_index, semicolon_index) for a function signature tail."""
    depth = {"(": 0, "[": 0, "{": 0, "<": 0}
    closer = {")": "(", "]": "[", "}": "{", ">": "<"}
    for idx in range(start, len(tokens)):
        token = tokens[idx][0]
        if token in ("(", "[", "<"):
            depth[token] += 1
        elif token in (")", "]", ">"):
            opener = closer[token]
            if depth[opener] > 0:
                depth[opener] -= 1
        elif token == ";" and all(value == 0 for value in depth.values()):
            return None, idx
        elif token == "{" and all(value == 0 for value in depth.values()):
            return idx, None
    return None, None


def parse_functions(path: str, sanitized: str) -> list[FunctionMeasure]:
    lines = sanitized.splitlines()
    tokens = tokenize_with_lines(sanitized)
    functions: list[FunctionMeasure] = []
    i = 0
    while i < len(tokens):
        token, fn_line = tokens[i]
        if token != "fn":
            i += 1
            continue
        if i + 1 >= len(tokens):
            break
        name_token = tokens[i + 1][0]
        if not re.match(r"^(?:r#)?[A-Za-z_][A-Za-z0-9_]*$", name_token):
            i += 1
            continue
        name = name_token[2:] if name_token.startswith("r#") else name_token
        j = i + 2
        if j < len(tokens) and tokens[j][0] == "<":
            generic_end = find_generic_end(tokens, j)
            if generic_end is None:
                i += 1
                continue
            j = generic_end + 1
        if j >= len(tokens) or tokens[j][0] != "(":
            i += 1
            continue
        close_paren = find_matching(tokens, j, "(", ")")
        if close_paren is None:
            i += 1
            continue
        args = count_params(tokens[j + 1 : close_paren])
        body_open, _semicolon = find_body_open(tokens, close_paren + 1)
        if body_open is None:
            i += 1
            continue
        body_close = find_matching(tokens, body_open, "{", "}")
        if body_close is None:
            i += 1
            continue
        end_line = tokens[body_close][1]
        fn_lines = production_line_count(lines, fn_line - 1, end_line)
        functions.append(FunctionMeasure(path=path, name=name, lines=fn_lines, args=args))
        i += 1
    return functions


def matching_token_back(
    tokens: list[str], close_index: int, opener: str, closer: str
) -> int | None:
    depth = 0
    for index in range(close_index, -1, -1):
        token = tokens[index]
        if token == closer:
            depth += 1
        elif token == opener:
            depth -= 1
            if depth == 0:
                return index
    return None


def _string_token_value(token: str) -> str | None:
    if len(token) >= 2 and token[0] == '"' and token[-1] == '"':
        return token[1:-1]
    return None


def _parse_cfg_expr(
    tokens: list[str], index: int, test_features: tuple[str, ...]
) -> tuple[bool, int]:
    if index >= len(tokens):
        return False, index
    token = tokens[index]
    if token == "test":
        return True, index + 1
    if token in ("all", "any", "not"):
        j = index + 1
        if j >= len(tokens) or tokens[j] != "(":
            return False, j
        j += 1
        results: list[bool] = []
        while j < len(tokens) and tokens[j] != ")":
            if tokens[j] == ",":
                j += 1
                continue
            value, next_j = _parse_cfg_expr(tokens, j, test_features)
            results.append(value)
            j = next_j if next_j > j else j + 1
        if j < len(tokens) and tokens[j] == ")":
            j += 1
        if token == "all":
            return any(results), j
        if token == "any":
            return bool(results) and all(results), j
        return False, j
    if token == "feature":
        j = index + 1
        if j < len(tokens) and tokens[j] == "=":
            j += 1
            if j < len(tokens):
                value = _string_token_value(tokens[j])
                return (value in test_features if value is not None else False), j + 1
        return False, j
    j = index + 1
    if j < len(tokens) and tokens[j] == "(":
        depth = 1
        j += 1
        while j < len(tokens) and depth:
            if tokens[j] == "(":
                depth += 1
            elif tokens[j] == ")":
                depth -= 1
            j += 1
        return False, j
    if j < len(tokens) and tokens[j] == "=":
        j += 1
        if j < len(tokens):
            j += 1
    return False, j


def cfg_attribute_is_test(
    attr_tokens: list[str], *, test_features: tuple[str, ...] = ()
) -> bool:
    if (
        len(attr_tokens) < 4
        or attr_tokens[0] != "cfg"
        or attr_tokens[1] != "("
        or attr_tokens[-1] != ")"
    ):
        return False
    inner = attr_tokens[2:-1]
    if inner == ["test"]:
        return True
    value, _end = _parse_cfg_expr(inner, 0, test_features)
    return value


ITEM_DECLARATION_KEYWORDS = frozenset(
    {
        "mod",
        "fn",
        "use",
        "const",
        "static",
        "type",
        "struct",
        "enum",
        "trait",
        "impl",
        "extern",
        "macro_rules",
    }
)


def _is_decl_ident(token: str) -> bool:
    return bool(re.match(r"^(?:r#)?[A-Za-z_][A-Za-z0-9_]*$", token))


def _find_matching_forward(
    tokens: list[str], start: int, opener: str, closer: str
) -> int | None:
    depth = 0
    for index in range(start, len(tokens)):
        token = tokens[index]
        if token == opener:
            depth += 1
        elif token == closer:
            depth -= 1
            if depth == 0:
                return index
    return None


def _find_top_level_semicolon(tokens: list[str], start: int) -> int | None:
    paren = bracket = brace = 0
    for index in range(start, len(tokens)):
        token = tokens[index]
        if token == "(":
            paren += 1
        elif token == ")":
            if paren > 0:
                paren -= 1
        elif token == "[":
            bracket += 1
        elif token == "]":
            if bracket > 0:
                bracket -= 1
        elif token == "{":
            brace += 1
        elif token == "}":
            if brace > 0:
                brace -= 1
        elif token == ";" and paren == 0 and bracket == 0 and brace == 0:
            return index
    return None


def _find_item_body_open(
    tokens: list[str], start: int
) -> tuple[int | None, int | None]:
    depth = 0
    for index in range(start, len(tokens)):
        token = tokens[index]
        if token in ("(", "[", "<"):
            depth += 1
        elif token in (")", "]", ">"):
            if depth > 0:
                depth -= 1
        elif token == ";" and depth == 0:
            return None, index
        elif token == "{" and depth == 0:
            return index, None
    return None, None


def _body_or_semicolon_end(tokens: list[str], start: int) -> int | None:
    body_open, semicolon = _find_item_body_open(tokens, start)
    if body_open is not None:
        return _find_matching_forward(tokens, body_open, "{", "}")
    return semicolon


def _function_item_end(tokens: list[str], fn_index: int) -> int | None:
    if fn_index + 1 >= len(tokens) or not _is_decl_ident(tokens[fn_index + 1]):
        return None
    body_open, semicolon = _find_item_body_open(tokens, fn_index + 1)
    if body_open is not None:
        return _find_matching_forward(tokens, body_open, "{", "}")
    return semicolon


def _macro_rules_item_end(tokens: list[str], macro_index: int) -> int | None:
    if (
        macro_index + 3 >= len(tokens)
        or tokens[macro_index + 1] != "!"
        or not _is_decl_ident(tokens[macro_index + 2])
        or tokens[macro_index + 3] not in ("{", "(", "[")
    ):
        return None
    opener = tokens[macro_index + 3]
    closer = {"{": "}", "(": ")", "[": "]"}[opener]
    end = _find_matching_forward(tokens, macro_index + 3, opener, closer)
    if end is None:
        return None
    if opener != "{" and end + 1 < len(tokens) and tokens[end + 1] == ";":
        return end + 1
    return end


def _declaration_item_end(tokens: list[str], index: int) -> int | None:
    token = tokens[index]
    if token == "mod":
        if (
            index + 2 < len(tokens)
            and _is_decl_ident(tokens[index + 1])
            and tokens[index + 2] == "{"
        ):
            return _find_matching_forward(tokens, index + 2, "{", "}")
        return None
    if token == "fn":
        return _function_item_end(tokens, index)
    if token == "use":
        return _find_top_level_semicolon(tokens, index + 1)
    if token == "const":
        if index + 1 < len(tokens) and tokens[index + 1] == "fn":
            return _function_item_end(tokens, index + 1)
        if index + 1 >= len(tokens) or not _is_decl_ident(tokens[index + 1]):
            return None
        return _find_top_level_semicolon(tokens, index + 1)
    if token == "static":
        name_index = index + 1
        if name_index < len(tokens) and tokens[name_index] == "mut":
            name_index += 1
        if name_index >= len(tokens) or not _is_decl_ident(tokens[name_index]):
            return None
        return _find_top_level_semicolon(tokens, name_index + 1)
    if token == "type":
        if index + 1 >= len(tokens) or not _is_decl_ident(tokens[index + 1]):
            return None
        return _find_top_level_semicolon(tokens, index + 1)
    if token in ("struct", "enum", "trait"):
        if index + 1 >= len(tokens) or not _is_decl_ident(tokens[index + 1]):
            return None
        return _body_or_semicolon_end(tokens, index + 2)
    if token == "impl":
        return _body_or_semicolon_end(tokens, index + 1)
    if token == "extern":
        if index + 1 < len(tokens) and tokens[index + 1] == "crate":
            return _find_top_level_semicolon(tokens, index + 2)
        return None
    if token == "macro_rules":
        return _macro_rules_item_end(tokens, index)
    return None


def _declaration_token_spans(text: str) -> list[tuple[str, int, int]]:
    sanitized = blank_literals_and_comments(text, preserve_string_literals=True)
    return [
        (match.group(0), match.start(), match.end())
        for match in DECLARATION_TOKEN_RE.finditer(sanitized)
    ]


def _merge_spans(spans: list[tuple[int, int]]) -> list[tuple[int, int]]:
    if not spans:
        return []
    merged: list[tuple[int, int]] = []
    for start, end in sorted(spans):
        if merged and start <= merged[-1][1]:
            if end > merged[-1][1]:
                merged[-1] = (merged[-1][0], end)
            continue
        merged.append((start, end))
    return merged


def test_only_item_spans(
    text: str, *, test_features: tuple[str, ...] = TEST_FEATURES
) -> list[tuple[int, int]]:
    """Return character spans of items gated only by test/test-feature cfg."""
    token_spans = _declaration_token_spans(text)
    tokens = [value for value, _start, _end in token_spans]
    spans: list[tuple[int, int]] = []
    for index, token in enumerate(tokens):
        if token not in ITEM_DECLARATION_KEYWORDS:
            continue
        attrs, start_index = preceding_attributes_with_start(tokens, index)
        if start_index is None or not any(
            cfg_attribute_is_test(attr, test_features=test_features)
            for attr in attrs
        ):
            continue
        end_index = _declaration_item_end(tokens, index)
        if end_index is None:
            continue
        start_char = token_spans[start_index][1]
        end_char = token_spans[end_index][2]
        if end_char > start_char:
            spans.append((start_char, end_char))
    return _merge_spans(spans)


def blank_declaration_test_items(
    text: str, *, test_features: tuple[str, ...] = TEST_FEATURES
) -> str:
    """Blank inline test-only cfg items while preserving line numbers."""
    out = list(blank_literals_and_comments(text))
    for start, end in test_only_item_spans(text, test_features=test_features):
        for pos in range(max(0, start), min(end, len(out))):
            if out[pos] != "\n":
                out[pos] = " "
    return "".join(out)


def preceding_attributes_with_start(
    tokens: list[str], item_index: int
) -> tuple[list[list[str]], int | None]:
    attrs: list[list[str]] = []
    group_start: int | None = None
    index = item_index - 1
    while index >= 0:
        token = tokens[index]
        if token == "]":
            open_bracket = matching_token_back(tokens, index, "[", "]")
            if open_bracket is None or open_bracket == 0 or tokens[open_bracket - 1] != "#":
                break
            attrs.append(tokens[open_bracket + 1 : index])
            attr_start = open_bracket - 1
            group_start = attr_start if group_start is None else min(group_start, attr_start)
            index = open_bracket - 2
            continue
        if token == ")":
            open_paren = matching_token_back(tokens, index, "(", ")")
            if open_paren is None or open_paren == 0 or tokens[open_paren - 1] != "pub":
                break
            pub_index = open_paren - 1
            group_start = pub_index if group_start is None else min(group_start, pub_index)
            index = open_paren - 2
            continue
        if (
            token.startswith('"')
            and token.endswith('"')
            and index > 0
            and tokens[index - 1] == "extern"
        ):
            group_start = index if group_start is None else min(group_start, index)
            index -= 1
            continue
        if token in ("pub", "default", "unsafe", "async", "extern", "const"):
            group_start = index if group_start is None else min(group_start, index)
            index -= 1
            continue
        break
    attrs.reverse()
    return attrs, (group_start if attrs else None)


def preceding_attributes(tokens: list[str], mod_index: int) -> list[list[str]]:
    attrs, _start = preceding_attributes_with_start(tokens, mod_index)
    return attrs


@dataclass(frozen=True)
class ModuleDeclaration:
    name: str
    path_attr: str | None
    test_only: bool


def external_module_declarations(
    text: str, *, test_features: tuple[str, ...] = ()
) -> list[ModuleDeclaration]:
    tokens = tokenize_declarations(text)
    declarations: list[ModuleDeclaration] = []
    for index, token in enumerate(tokens):
        if token != "mod" or index + 2 >= len(tokens):
            continue
        raw_name = tokens[index + 1]
        if not re.match(r"^(?:r#)?[A-Za-z_][A-Za-z0-9_]*$", raw_name):
            continue
        if tokens[index + 2] != ";":
            continue
        name = raw_name[2:] if raw_name.startswith("r#") else raw_name
        attrs = preceding_attributes(tokens, index)
        test_only = any(
            cfg_attribute_is_test(attr, test_features=test_features) for attr in attrs
        )
        path_attr = None
        for attr in attrs:
            if len(attr) >= 3 and attr[0] == "path" and attr[1] == "=":
                value = _string_token_value(attr[2])
                if value is not None:
                    path_attr = value
        declarations.append(
            ModuleDeclaration(name=name, path_attr=path_attr, test_only=test_only)
        )
    return declarations


def module_declaration_targets(source: Path, declaration: ModuleDeclaration) -> list[Path]:
    if declaration.path_attr is not None:
        return [(source.parent / declaration.path_attr).resolve()]
    if source.name in ("mod.rs", "lib.rs", "main.rs"):
        base = source.parent
    else:
        base = source.parent / source.stem
    return [
        (base / f"{declaration.name}.rs").resolve(),
        (base / declaration.name / "mod.rs").resolve(),
    ]


class TestOnlyModuleIndex:
    """Resolve external module declarations to test-only target files."""

    def __init__(
        self, files: list[Path], *, test_features: tuple[str, ...] = TEST_FEATURES
    ) -> None:
        self._edges: dict[Path, list[tuple[Path, bool]]] = {}
        for source in files:
            try:
                text = source.read_text(encoding="utf-8")
            except OSError:
                continue
            declarations = external_module_declarations(
                text, test_features=test_features
            )
            source_key = source.resolve()
            for declaration in declarations:
                for target in module_declaration_targets(source, declaration):
                    self._edges.setdefault(target, []).append(
                        (source_key, declaration.test_only)
                    )
        self._memo: dict[Path, bool] = {}

    def is_test_only(self, path: Path) -> bool:
        return self._resolve(path.resolve(), set())

    def _resolve(self, key: Path, active: set[Path]) -> bool:
        if key in self._memo:
            return self._memo[key]
        if key in active:
            return False
        active.add(key)
        result = False
        for source, declared_test_only in self._edges.get(key, []):
            if declared_test_only or self._resolve(source, active):
                result = True
                break
        active.remove(key)
        self._memo[key] = result
        return result


def blank_production_text(text: str) -> str:
    return "".join(ch if ch in "\r\n" else " " for ch in text)


def measurement_sources(root: Path) -> list[Path]:
    files = rust_files(root)
    if files:
        return files
    return sorted(root.rglob("*.rs"))


def measure_file(
    root: Path, path: Path, test_index: TestOnlyModuleIndex | None = None
) -> FileMeasure:
    rel = path.relative_to(root).as_posix()
    original = path.read_text(encoding="utf-8")
    if test_index is None:
        test_index = TestOnlyModuleIndex(measurement_sources(root))
    sanitized = (
        blank_production_text(original)
        if test_index.is_test_only(path)
        else strip_for_measure(original)
    )
    lines = sanitized.splitlines()
    return FileMeasure(
        path=rel,
        lines=production_line_count(lines),
        functions=parse_functions(rel, sanitized),
    )


def rust_files(root: Path) -> list[Path]:
    paths: set[Path] = set()
    for directory in ("src", "tests"):
        base = root / directory
        if base.is_dir():
            paths.update(base.rglob("*.rs"))
    build_rs = root / "build.rs"
    if build_rs.is_file():
        paths.add(build_rs)
    crates = root / "crates"
    if crates.is_dir():
        for crate_dir in sorted(crates.iterdir()):
            if not crate_dir.is_dir():
                continue
            for directory in ("src", "tests"):
                base = crate_dir / directory
                if base.is_dir():
                    paths.update(base.rglob("*.rs"))
            member_build_rs = crate_dir / "build.rs"
            if member_build_rs.is_file():
                paths.add(member_build_rs)
    return sorted(paths)


def measure_tree(root: Path) -> list[FileMeasure]:
    files = rust_files(root)
    test_index = TestOnlyModuleIndex(files)
    return [measure_file(root, path, test_index) for path in files]


def load_baseline(path: Path) -> tuple[dict[str, FileEntry], dict[tuple[str, str], FunctionEntry]]:
    if not path.is_file():
        return {}, {}
    try:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise ValueError(f"cannot read {path}: {exc}") from exc
    except (KeyError, TypeError, ValueError) as exc:
        raise ValueError(f"invalid baseline {path}: {exc}") from exc
    files: dict[str, FileEntry] = {}
    functions: dict[tuple[str, str], FunctionEntry] = {}
    for raw in data.get("file", []):
        entry = FileEntry(
            path=str(raw["path"]),
            max_lines=int(raw["max_lines"]),
            issue=int(raw["issue"]),
        )
        if entry.path in files:
            raise ValueError(f"duplicate [[file]] entry for {entry.path}")
        files[entry.path] = entry
    for raw in data.get("function", []):
        entry = FunctionEntry(
            path=str(raw["path"]),
            name=str(raw["name"]),
            max_lines=int(raw["max_lines"]) if "max_lines" in raw else None,
            max_args=int(raw["max_args"]) if "max_args" in raw else None,
            issue=int(raw["issue"]),
        )
        if entry.max_lines is None and entry.max_args is None:
            raise ValueError(f"[[function]] {entry.path}::{entry.name} has no max_lines/max_args")
        key = (entry.path, entry.name)
        if key in functions:
            raise ValueError(f"duplicate [[function]] entry for {entry.path}::{entry.name}")
        functions[key] = entry
    return files, functions


def toml_string(value: str) -> str:
    return json.dumps(value, ensure_ascii=False)


def format_baseline(
    file_entries: list[FileEntry], function_entries: list[FunctionEntry]
) -> str:
    chunks = [HEADER]
    for entry in sorted(file_entries, key=lambda item: item.path):
        chunks.append(
            f"[[file]]\npath = {toml_string(entry.path)}\n"
            f"max_lines = {entry.max_lines}\nissue = {entry.issue}\n"
        )
    for entry in sorted(function_entries, key=lambda item: (item.path, item.name)):
        lines = [
            "[[function]]",
            f"path = {toml_string(entry.path)}",
            f"name = {toml_string(entry.name)}",
        ]
        if entry.max_lines is not None:
            lines.append(f"max_lines = {entry.max_lines}")
        if entry.max_args is not None:
            lines.append(f"max_args = {entry.max_args}")
        lines.append(f"issue = {entry.issue}")
        chunks.append("\n".join(lines) + "\n")
    return "\n".join(chunks)


def reject_raised_allowlist_maxima(
    measurements: list[FileMeasure],
    existing_files: dict[str, FileEntry],
    existing_functions: dict[tuple[str, str], FunctionEntry],
) -> None:
    for measure in measurements:
        existing_file = existing_files.get(measure.path)
        if (
            existing_file is not None
            and measure.lines > FILE_LINES_BUDGET
            and measure.lines > existing_file.max_lines
        ):
            raise ValueError(
                f"{measure.path}: measured {measure.lines} lines exceeds "
                f"allowlisted max_lines {existing_file.max_lines} "
                f"(#{existing_file.issue}); --update will not raise an "
                "allowlist maximum"
            )
        for function in measure.functions:
            entry = existing_functions.get((function.path, function.name))
            if entry is None:
                continue
            if (
                entry.max_lines is not None
                and function.lines > FUNCTION_LINES_BUDGET
                and function.lines > entry.max_lines
            ):
                raise ValueError(
                    f"{function.path}::{function.name}: measured "
                    f"{function.lines} lines exceeds allowlisted max_lines "
                    f"{entry.max_lines} (#{entry.issue}); --update will not "
                    "raise an allowlist maximum"
                )
            if (
                entry.max_args is not None
                and function.args > FUNCTION_ARGS_BUDGET
                and function.args > entry.max_args
            ):
                raise ValueError(
                    f"{function.path}::{function.name}: measured "
                    f"{function.args} args exceeds allowlisted max_args "
                    f"{entry.max_args} (#{entry.issue}); --update will not "
                    "raise an allowlist maximum"
                )


def build_baseline(
    measurements: list[FileMeasure],
    existing_files: dict[str, FileEntry],
    existing_functions: dict[tuple[str, str], FunctionEntry],
    default_issue: int | None,
    issue_by_path: dict[str, int] | None = None,
) -> tuple[list[FileEntry], list[FunctionEntry]]:
    reject_raised_allowlist_maxima(measurements, existing_files, existing_functions)
    path_issues = {path: entry.issue for path, entry in existing_files.items()}
    for (path, _name), entry in existing_functions.items():
        path_issues.setdefault(path, entry.issue)
    if issue_by_path:
        path_issues.update(issue_by_path)

    def resolve_issue(path: str, key: tuple[str, str] | None) -> int:
        if key is not None and key in existing_functions:
            return existing_functions[key].issue
        if path in path_issues:
            return path_issues[path]
        if default_issue is not None:
            return default_issue
        raise ValueError(
            f"new offender {path}{'::' + key[1] if key else ''} has no issue number; "
            "add it to size-budget.toml or pass --issue"
        )

    file_entries = [
        FileEntry(
            path=measure.path,
            max_lines=measure.lines,
            issue=resolve_issue(measure.path, None),
        )
        for measure in measurements
        if measure.lines > FILE_LINES_BUDGET
    ]
    function_entries: list[FunctionEntry] = []
    seen_functions: set[tuple[str, str]] = set()
    for measure in measurements:
        for function in measure.functions:
            max_lines = function.lines if function.lines > FUNCTION_LINES_BUDGET else None
            max_args = function.args if function.args > FUNCTION_ARGS_BUDGET else None
            if max_lines is None and max_args is None:
                continue
            key = (function.path, function.name)
            if key in seen_functions:
                raise ValueError(
                    f"multiple offending functions named {function.name} in "
                    f"{function.path}; split, rename, or budget by hand"
                )
            seen_functions.add(key)
            function_entries.append(
                FunctionEntry(
                    path=function.path,
                    name=function.name,
                    max_lines=max_lines,
                    max_args=max_args,
                    issue=resolve_issue(function.path, key),
                )
            )
    return file_entries, function_entries


@dataclass
class Violation:
    kind: str
    path: str
    name: str
    measured: int
    budget: int
    issue: str
    metric: str


@dataclass(frozen=True)
class Suggestion:
    message: str


def check(
    measurements: list[FileMeasure],
    file_entries: dict[str, FileEntry],
    function_entries: dict[tuple[str, str], FunctionEntry],
) -> tuple[list[Violation], list[Suggestion]]:
    violations: list[Violation] = []
    suggestions: list[Suggestion] = []

    measured_files = {measure.path: measure for measure in measurements}
    function_groups: dict[tuple[str, str], list[FunctionMeasure]] = {}
    for measure in measurements:
        for function in measure.functions:
            function_groups.setdefault((function.path, function.name), []).append(function)

    for measure in measurements:
        entry = file_entries.get(measure.path)
        if entry is not None:
            if measure.lines > entry.max_lines:
                violations.append(
                    Violation(
                        kind="file",
                        path=measure.path,
                        name="-",
                        measured=measure.lines,
                        budget=entry.max_lines,
                        issue=f"#{entry.issue}",
                        metric="lines",
                    )
                )
            elif measure.lines <= FILE_LINES_BUDGET:
                suggestions.append(
                    Suggestion(
                        f"{measure.path}: allowlisted file is now {measure.lines} lines "
                        f"(<= {FILE_LINES_BUDGET}); delete its stale [[file]] entry with --update"
                    )
                )
            elif measure.lines < entry.max_lines:
                suggestions.append(
                    Suggestion(
                        f"{measure.path}: max_lines {entry.max_lines} -> {measure.lines} "
                        "(ratchet down with --update)"
                    )
                )
        elif measure.lines > FILE_LINES_BUDGET:
            violations.append(
                Violation(
                    kind="file",
                    path=measure.path,
                    name="-",
                    measured=measure.lines,
                    budget=FILE_LINES_BUDGET,
                    issue="-",
                    metric="lines",
                )
            )

    for key in sorted(function_groups):
        path, name = key
        group = function_groups[key]
        file_entry = file_entries.get(path)
        entry = function_entries.get(key)
        inherited_issue = (
            f"#{entry.issue}"
            if entry is not None
            else (f"#{file_entry.issue}" if file_entry is not None else "-")
        )

        for metric, field, values, default_budget, allowed_max in (
            (
                "lines",
                "max_lines",
                [function.lines for function in group],
                FUNCTION_LINES_BUDGET,
                entry.max_lines if entry is not None else None,
            ),
            (
                "args",
                "max_args",
                [function.args for function in group],
                FUNCTION_ARGS_BUDGET,
                entry.max_args if entry is not None else None,
            ),
        ):
            ranked = sorted(values, reverse=True)
            highest = ranked[0]
            remainder = ranked[1:]
            if entry is not None and allowed_max is not None:
                if highest > allowed_max:
                    violations.append(
                        Violation(
                            kind="function",
                            path=path,
                            name=name,
                            measured=highest,
                            budget=allowed_max,
                            issue=f"#{entry.issue}",
                            metric=metric,
                        )
                    )
                elif highest <= default_budget:
                    suggestions.append(
                        Suggestion(
                            f"{path}::{name}: allowlisted {field} is now "
                            f"{highest} (<= {default_budget}); delete the stale "
                            "entry/field with --update"
                        )
                    )
                elif highest < allowed_max:
                    suggestions.append(
                        Suggestion(
                            f"{path}::{name}: {field} "
                            f"{allowed_max} -> {highest} (ratchet down with --update)"
                        )
                    )
            else:
                remainder = ranked
            for measured in remainder:
                if measured > default_budget:
                    violations.append(
                        Violation(
                            kind="function",
                            path=path,
                            name=name,
                            measured=measured,
                            budget=default_budget,
                            issue=inherited_issue,
                            metric=metric,
                        )
                    )

    for path in sorted(file_entries):
        if path not in measured_files:
            suggestions.append(
                Suggestion(f"{path}: allowlisted file no longer exists; delete its [[file]] entry")
            )
    for key in sorted(function_entries):
        path, name = key
        if key not in function_groups:
            suggestions.append(
                Suggestion(
                    f"{path}::{name}: allowlisted function no longer exists; delete its [[function]] entry"
                )
            )

    violations.sort(key=lambda item: (item.path, item.kind, item.name, item.metric))
    suggestions = sorted(set(suggestions), key=lambda item: item.message)
    return violations, suggestions


def print_report(
    status: str,
    measurements: list[FileMeasure],
    file_entries: dict[str, FileEntry],
    function_entries: dict[tuple[str, str], FunctionEntry],
    violations: list[Violation],
    suggestions: list[Suggestion],
) -> None:
    print(f"size-budget: {status}")
    print(
        f"  baseline: {len(file_entries)} file(s), {len(function_entries)} function(s); "
        f"measured: {len(measurements)} file(s), "
        f"{sum(len(item.functions) for item in measurements)} function(s)"
    )
    print(
        f"  budgets: file <= {FILE_LINES_BUDGET} production lines, "
        f"function <= {FUNCTION_LINES_BUDGET} lines, args <= {FUNCTION_ARGS_BUDGET}"
    )
    if violations:
        header = (
            f"  {'KIND':<8} {'PATH':<44} {'NAME':<38} "
            f"{'METRIC':<6} {'MEASURED':>8} {'BUDGET':>7} {'ISSUE':<7}"
        )
        print("\nViolations:")
        print(header)
        print("  " + "-" * (len(header) - 2))
        for item in violations:
            print(
                f"  {item.kind:<8} {item.path:<44.44} {item.name:<38.38} "
                f"{item.metric:<6} {item.measured:>8} {item.budget:>7} {item.issue:<7}"
            )
    if suggestions:
        print("\nStale / ratchet suggestions:")
        for suggestion in suggestions:
            print(f"  - {suggestion.message}")


def write_github_summary(
    status: str,
    file_entries: dict[str, FileEntry],
    function_entries: dict[tuple[str, str], FunctionEntry],
    violations: list[Violation],
    suggestions: list[Suggestion],
) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    lines = [
        "### Size budget",
        f"- Result: **{status}**",
        f"- Allowlist: {len(file_entries)} file(s), {len(function_entries)} function(s)",
        f"- Violations: {len(violations)}",
        f"- Stale/ratchet suggestions: {len(suggestions)}",
    ]
    if violations:
        lines.append("")
        lines.append("| Kind | Path | Name | Metric | Measured | Budget | Issue |")
        lines.append("| --- | --- | --- | --- | ---: | ---: | --- |")
        for item in violations[:20]:
            lines.append(
                f"| {item.kind} | `{item.path}` | `{item.name}` | {item.metric} | "
                f"{item.measured} | {item.budget} | {item.issue} |"
            )
    try:
        with open(summary_path, "a", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
    except OSError:
        pass


def update_baseline(
    root: Path,
    baseline_path: Path,
    measurements: list[FileMeasure],
    existing_files: dict[str, FileEntry],
    existing_functions: dict[tuple[str, str], FunctionEntry],
    default_issue: int | None,
    issue_by_path: dict[str, int] | None = None,
) -> tuple[list[FileEntry], list[FunctionEntry]]:
    file_entries, function_entries = build_baseline(
        measurements, existing_files, existing_functions, default_issue, issue_by_path
    )
    baseline_path.write_text(format_baseline(file_entries, function_entries), encoding="utf-8")
    return file_entries, function_entries


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--update",
        action="store_true",
        help="rewrite size-budget.toml from the current tree (maintainers only)",
    )
    parser.add_argument(
        "--issue",
        type=int,
        default=None,
        help="issue number for new offenders when running --update",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=ROOT,
        help=argparse.SUPPRESS,
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    baseline_path = root / BASELINE_NAME

    try:
        existing_files, existing_functions = load_baseline(baseline_path)
        measurements = measure_tree(root)
        if args.update:
            file_entries, function_entries = update_baseline(
                root,
                baseline_path,
                measurements,
                existing_files,
                existing_functions,
                args.issue,
            )
            file_map = {entry.path: entry for entry in file_entries}
            function_map = {(entry.path, entry.name): entry for entry in function_entries}
            violations, suggestions = check(measurements, file_map, function_map)
            status = "UPDATED"
            print_report(status, measurements, file_map, function_map, violations, suggestions)
            write_github_summary(status, file_map, function_map, violations, suggestions)
            return 0
    except ValueError as exc:
        print(f"size-budget: error: {exc}", file=sys.stderr)
        return 2

    violations, suggestions = check(measurements, existing_files, existing_functions)
    status = "FAILED" if violations else "OK"
    print_report(
        status, measurements, existing_files, existing_functions, violations, suggestions
    )
    write_github_summary(status, existing_files, existing_functions, violations, suggestions)
    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
