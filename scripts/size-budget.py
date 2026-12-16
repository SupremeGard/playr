#!/usr/bin/env python3
"""Check the checked-in file/function size-budget ratchet.

Measures production Rust lines per file, production lines per function body
(from the `fn` line through the closing brace), and parameter counts.  The
lexer blanks comments, string/char literals and `#[cfg(test)] mod ...` bodies
while preserving line numbers, so formatting/documentation changes cannot
move the ratchet.

Defaults: file <= 1000 production lines, function <= 100 lines, arguments <= 5.
See size-budget.toml for the baseline allowlist.  Requires Python 3.11+ for
the stdlib `tomllib` module; no third-party dependencies.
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


def blank_literals_and_comments(text: str) -> str:
    """Return text with comments and string/char literals replaced by spaces.

    Newlines are preserved so character offsets and line numbers stay exact.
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

        # Raw / byte / C strings: r"..", r#".."#, br#".."#, cr"..".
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

        # Regular / byte / C strings: "..", b"..", c"..".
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
            blank(i, j)
            i = j
            continue

        # Char literal vs lifetime ('a, 'static, '_).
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


CFG_TEST_ATTR = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")


def blank_cfg_test_modules(text: str) -> str:
    """Blank `#[cfg(test)] mod ... { ... }` bodies, preserving newlines."""
    out = list(text)
    n = len(text)
    search_from = 0
    while True:
        match = CFG_TEST_ATTR.search(text, search_from)
        if not match:
            break
        j = match.end()
        # Skip whitespace and any other attributes between cfg(test) and mod.
        while True:
            while j < n and text[j].isspace():
                j += 1
            if j + 1 < n and text[j] == "#" and text[j + 1] == "[":
                depth = 1
                j += 2
                while j < n and depth:
                    if text[j] == "[":
                        depth += 1
                    elif text[j] == "]":
                        depth -= 1
                    j += 1
                continue
            break
        mod_match = re.match(
            r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{",
            text[j:],
        )
        if not mod_match:
            search_from = match.end()
            continue
        brace = j + mod_match.end() - 1
        depth = 0
        end = n
        for pos in range(brace, n):
            if text[pos] == "{":
                depth += 1
            elif text[pos] == "}":
                depth -= 1
                if depth == 0:
                    end = pos + 1
                    break
        for pos in range(match.start(), end):
            if out[pos] != "\n":
                out[pos] = " "
        search_from = end
    return "".join(out)


TOKEN_RE = re.compile(
    r"r#[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_]*|[0-9][A-Za-z0-9_]*|->|=>|::|[^\s]"
)


def strip_for_measure(text: str) -> str:
    sanitized = blank_literals_and_comments(text)
    return blank_cfg_test_modules(sanitized)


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
    tokens: list[tuple[str, int]] = []
    line_no = 1
    last_pos = 0
    for match in TOKEN_RE.finditer(sanitized):
        line_no += sanitized.count("\n", last_pos, match.start())
        last_pos = match.start()
        tokens.append((match.group(0), line_no))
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


def measure_file(root: Path, path: Path) -> FileMeasure:
    rel = path.relative_to(root).as_posix()
    original = path.read_text(encoding="utf-8")
    sanitized = strip_for_measure(original)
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
    return sorted(paths)


def measure_tree(root: Path) -> list[FileMeasure]:
    return [measure_file(root, path) for path in rust_files(root)]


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


def build_baseline(
    measurements: list[FileMeasure],
    existing_files: dict[str, FileEntry],
    existing_functions: dict[tuple[str, str], FunctionEntry],
    default_issue: int | None,
    issue_by_path: dict[str, int] | None = None,
) -> tuple[list[FileEntry], list[FunctionEntry]]:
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
    # Baseline keys are path+name; a file may define the same method name in
    # several impl blocks, so judge a key by its worst same-named function.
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
        lines = max(function.lines for function in group)
        args = max(function.args for function in group)
        file_entry = file_entries.get(path)
        entry = function_entries.get(key)
        inherited_issue = (
            f"#{entry.issue}"
            if entry is not None
            else (f"#{file_entry.issue}" if file_entry is not None else "-")
        )

        if entry is not None and entry.max_lines is not None:
            if lines > entry.max_lines:
                violations.append(
                    Violation(
                        kind="function",
                        path=path,
                        name=name,
                        measured=lines,
                        budget=entry.max_lines,
                        issue=f"#{entry.issue}",
                        metric="lines",
                    )
                )
            elif lines <= FUNCTION_LINES_BUDGET:
                suggestions.append(
                    Suggestion(
                        f"{path}::{name}: allowlisted max_lines is now "
                        f"{lines} (<= {FUNCTION_LINES_BUDGET}); delete the stale "
                        "entry/field with --update"
                    )
                )
            elif lines < entry.max_lines:
                suggestions.append(
                    Suggestion(
                        f"{path}::{name}: max_lines "
                        f"{entry.max_lines} -> {lines} (ratchet down with --update)"
                    )
                )
        elif lines > FUNCTION_LINES_BUDGET:
            violations.append(
                Violation(
                    kind="function",
                    path=path,
                    name=name,
                    measured=lines,
                    budget=FUNCTION_LINES_BUDGET,
                    issue=inherited_issue,
                    metric="lines",
                )
            )

        if entry is not None and entry.max_args is not None:
            if args > entry.max_args:
                violations.append(
                    Violation(
                        kind="function",
                        path=path,
                        name=name,
                        measured=args,
                        budget=entry.max_args,
                        issue=f"#{entry.issue}",
                        metric="args",
                    )
                )
            elif args <= FUNCTION_ARGS_BUDGET:
                suggestions.append(
                    Suggestion(
                        f"{path}::{name}: allowlisted max_args is now "
                        f"{args} (<= {FUNCTION_ARGS_BUDGET}); delete the stale "
                        "entry/field with --update"
                    )
                )
            elif args < entry.max_args:
                suggestions.append(
                    Suggestion(
                        f"{path}::{name}: max_args "
                        f"{entry.max_args} -> {args} (ratchet down with --update)"
                    )
                )
        elif args > FUNCTION_ARGS_BUDGET:
            violations.append(
                Violation(
                    kind="function",
                    path=path,
                    name=name,
                    measured=args,
                    budget=FUNCTION_ARGS_BUDGET,
                    issue=inherited_issue,
                    metric="args",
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
