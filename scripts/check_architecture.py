#!/usr/bin/env python3
"""Check VISTORA architecture boundaries on sanitized Rust sources.

Reuses scripts/size-budget.py's lexer to blank comments, string/char literals
and inline test-only cfg items while keeping line numbers exact, plus its
declaration decoder and test-only module index for declaration-aware
test-module exemptions.  Requires Python 3.11+ stdlib only; no third-party
dependencies.
"""

from __future__ import annotations

import argparse
import fnmatch
import importlib.util
import re
import sys
import tomllib
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path, PurePosixPath

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent
LEXER_PATH = Path(__file__).resolve().parent / "size-budget.py"

CORE_PREFIX = "crates/playr/src/"
UI_PREFIX = "crates/vistora/src/"
SERVICES_PREFIX = f"{UI_PREFIX}services/"
STATE_PREFIX = f"{UI_PREFIX}state/"
COMPONENTS_PREFIX = f"{UI_PREFIX}components/"
THEME_PATH = f"{UI_PREFIX}theme.rs"
ALLOWED_UI_BACKEND_CALL = "playr::backend::normalize"
STATE_FORBIDDEN_MODULES = frozenset(
    {
        "navigation",
        "pages",
        "components",
        "theme",
        "player_shell",
        "player_snapshot",
        "persistence",
        "accessors",
    }
)
SERVICES_FORBIDDEN_MODULES = STATE_FORBIDDEN_MODULES | {"state"}
BANNED_SERVICE_CRATES = frozenset({"gpui_kit", "gpui_webview", "wry"})
UI_BOOT_ENV_EXEMPT = frozenset({f"{UI_PREFIX}lib.rs", f"{UI_PREFIX}app_boot.rs"})
UI_BOOT_IO_EXEMPT = frozenset({f"{UI_PREFIX}lib.rs"})
UI_IO_STD_MODULES = frozenset({"fs", "net", "process", "io"})
COLOR_CALL_NAMES = frozenset({"rgb", "rgba", "hsl", "hsla"})
COLOR_STRUCT_NAMES = frozenset({"rgba", "hsla"})
PATH_PROBE_METHODS = frozenset({"exists", "is_file", "metadata"})
IDENT_RE = re.compile(r"^(?:r#)?[A-Za-z_][A-Za-z0-9_]*$")
GUARDED_MEMBER_DIRS = frozenset({"crates/playr", "crates/vistora"})
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")


def load_size_budget():
    spec = importlib.util.spec_from_file_location("playr_size_budget_lexer", LEXER_PATH)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load lexer from {LEXER_PATH}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


SIZE_BUDGET = load_size_budget()
STRIP_FOR_MEASURE = SIZE_BUDGET.strip_for_measure
TEST_FEATURES = SIZE_BUDGET.TEST_FEATURES
PATH_TOKEN_RE = SIZE_BUDGET.TOKEN_RE


@dataclass(frozen=True)
class Violation:
    path: str
    line: int
    rule: str
    message: str


@dataclass(frozen=True)
class Token:
    value: str
    line: int


@dataclass(frozen=True)
class PathRef:
    segments: tuple[str, ...]
    lines: tuple[int, ...]


@dataclass(frozen=True)
class AliasRef:
    path: tuple[str, ...]
    lines: tuple[int, ...]
    alias: str
    line: int


def is_ident(value: str) -> bool:
    return bool(IDENT_RE.match(value))


def ident_name(value: str) -> str:
    return value[2:] if value.startswith("r#") else value


def tokenize_source(text: str) -> list[Token]:
    return [
        Token(value, line)
        for value, line in SIZE_BUDGET.tokenize_with_lines(text)
    ]


def _leaf_path(segments: list[str], lines: list[int]) -> tuple[tuple[str, ...], tuple[int, ...]]:
    if len(segments) > 1 and segments[-1] == "self":
        return tuple(segments[:-1]), tuple(lines[:-1])
    return tuple(segments), tuple(lines)


def _parse_use_tree(
    tokens: list[Token],
    index: int,
    segments: list[str],
    lines: list[int],
    paths: list[PathRef],
    aliases: list[AliasRef],
) -> int:
    n = len(tokens)
    segs = list(segments)
    line_nums = list(lines)
    i = index
    if i < n and tokens[i].value == "::":
        i += 1
    if i < n and is_ident(tokens[i].value):
        segs.append(ident_name(tokens[i].value))
        line_nums.append(tokens[i].line)
        i += 1
        while (
            i + 1 < n
            and tokens[i].value == "::"
            and is_ident(tokens[i + 1].value)
        ):
            segs.append(ident_name(tokens[i + 1].value))
            line_nums.append(tokens[i + 1].line)
            i += 2
    if i < n and tokens[i].value == "::":
        if i + 1 < n and tokens[i + 1].value == "{":
            i += 1
        elif i + 1 < n and tokens[i + 1].value == "*":
            star = tokens[i + 1]
            paths.append(PathRef(tuple(segs) + ("*",), tuple(line_nums) + (star.line,)))
            return i + 2
        else:
            return i
    if i < n and tokens[i].value == "{":
        i += 1
        while i < n and tokens[i].value != "}":
            if tokens[i].value == ",":
                i += 1
                continue
            next_i = _parse_use_tree(tokens, i, segs, line_nums, paths, aliases)
            i = next_i if next_i > i else i + 1
        if i < n and tokens[i].value == "}":
            i += 1
        return i
    if i < n and tokens[i].value == "*":
        star = tokens[i]
        paths.append(PathRef(tuple(segs) + ("*",), tuple(line_nums) + (star.line,)))
        return i + 1
    if i < n and tokens[i].value == "as":
        leaf_segs, leaf_lines = _leaf_path(segs, line_nums)
        alias = ""
        next_i = i + 1
        if i + 1 < n and is_ident(tokens[i + 1].value):
            alias = ident_name(tokens[i + 1].value)
            next_i = i + 2
        if leaf_segs:
            paths.append(PathRef(leaf_segs, leaf_lines))
            if alias:
                alias_line = leaf_lines[0] if leaf_lines else tokens[i].line
                aliases.append(AliasRef(leaf_segs, leaf_lines, alias, alias_line))
        return next_i
    leaf_segs, leaf_lines = _leaf_path(segs, line_nums)
    if leaf_segs:
        paths.append(PathRef(leaf_segs, leaf_lines))
    return i


def _parse_use_statement(
    tokens: list[Token], use_index: int
) -> tuple[list[PathRef], list[AliasRef], int]:
    paths: list[PathRef] = []
    aliases: list[AliasRef] = []
    i = _parse_use_tree(tokens, use_index + 1, [], [], paths, aliases)
    n = len(tokens)
    while i < n and tokens[i].value != ";":
        i += 1
    if i < n:
        i += 1
    return paths, aliases, i


def scan_paths(tokens: list[Token]) -> tuple[list[PathRef], list[AliasRef]]:
    paths: list[PathRef] = []
    aliases: list[AliasRef] = []
    i = 0
    n = len(tokens)
    while i < n:
        token = tokens[i]
        if token.value == "use":
            use_paths, use_aliases, next_i = _parse_use_statement(tokens, i)
            paths.extend(use_paths)
            aliases.extend(use_aliases)
            i = next_i
            continue
        if token.value == "::":
            i += 1
            continue
        if is_ident(token.value):
            segments = [ident_name(token.value)]
            lines = [token.line]
            i += 1
            has_separator = False
            while (
                i + 1 < n
                and tokens[i].value == "::"
                and is_ident(tokens[i + 1].value)
            ):
                segments.append(ident_name(tokens[i + 1].value))
                lines.append(tokens[i + 1].line)
                i += 2
                has_separator = True
            if has_separator:
                paths.append(PathRef(tuple(segments), tuple(lines)))
            continue
        i += 1
    return paths, aliases


def is_app_module(name: str) -> bool:
    return name == "app" or name.startswith("app_")


def is_state_forbidden_module(name: str) -> bool:
    return name in STATE_FORBIDDEN_MODULES or is_app_module(name)


def is_services_forbidden_module(name: str) -> bool:
    return name in SERVICES_FORBIDDEN_MODULES or is_app_module(name)


def is_pages_module(name: str) -> bool:
    return name == "pages"


def module_hit(
    path: PathRef, forbidden: Callable[[str], bool]
) -> tuple[str, int] | None:
    segments = path.segments
    if not segments:
        return None
    root = segments[0]
    if root == "crate":
        if len(segments) < 2:
            return None
        module_index = 1
    elif root == "super":
        module_index = 0
        while module_index < len(segments) and segments[module_index] == "super":
            module_index += 1
        if module_index >= len(segments):
            return None
    elif root == "self":
        return None
    else:
        if len(segments) < 2:
            return None
        module_index = 0
    if not forbidden(segments[module_index]):
        return None
    prefix = "::".join(segments[: module_index + 1])
    return prefix, path.lines[module_index]


def playr_boundary_hit(path: PathRef) -> tuple[str, int] | None:
    if len(path.segments) < 2 or path.segments[0] != "playr":
        return None
    full_path = "::".join(path.segments)
    if full_path == ALLOWED_UI_BACKEND_CALL:
        return None
    return full_path, path.lines[0]


def banned_framework_hit(path: PathRef) -> tuple[str, int] | None:
    if path.segments and path.segments[0] in BANNED_SERVICE_CRATES:
        return path.segments[0], path.lines[0]
    return None


def is_root_alias_path(path: tuple[str, ...]) -> bool:
    if path in (("crate",), ("playr",)):
        return True
    return bool(path) and all(segment == "super" for segment in path)


def alias_map_from(aliases: list[AliasRef]) -> dict[str, tuple[str, ...]]:
    return {alias.alias: alias.path for alias in aliases}


def resolve_alias_segments(
    segments: tuple[str, ...], alias_map: dict[str, tuple[str, ...]]
) -> tuple[list[str], list[int]]:
    current = list(segments)
    origins = list(range(len(segments)))
    seen: set[str] = set()
    while current and current[0] in alias_map and current[0] not in seen:
        alias_name = current[0]
        seen.add(alias_name)
        target = list(alias_map[alias_name])
        if not target:
            break
        origin = origins[0]
        current = target + current[1:]
        origins = [origin] * len(target) + origins[1:]
    return current, origins


def line_at_origin(path: PathRef, origins: list[int], index: int) -> int:
    if not path.lines:
        return 1
    if not origins:
        return path.lines[-1]
    origin_index = origins[min(index, len(origins) - 1)]
    return path.lines[min(origin_index, len(path.lines) - 1)]


def env_path_hit(
    path: PathRef, alias_map: dict[str, tuple[str, ...]]
) -> tuple[str, int] | None:
    segments, origins = resolve_alias_segments(path.segments, alias_map)
    if len(segments) >= 2 and segments[0] == "std" and segments[1] == "env":
        return "std::env", line_at_origin(path, origins, 1)
    return None


def ui_io_path_hit(
    path: PathRef, alias_map: dict[str, tuple[str, ...]]
) -> tuple[str, int] | None:
    segments, origins = resolve_alias_segments(path.segments, alias_map)
    if len(segments) >= 2 and segments[0] == "std" and segments[1] in UI_IO_STD_MODULES:
        return f"std::{segments[1]}", line_at_origin(path, origins, 1)
    if segments and segments[0] == "ureq":
        return "ureq", line_at_origin(path, origins, 0)
    return None


def sleep_path_hit(
    path: PathRef, alias_map: dict[str, tuple[str, ...]]
) -> tuple[str, int] | None:
    segments, origins = resolve_alias_segments(path.segments, alias_map)
    if len(segments) >= 2 and segments[-2:] == ["thread", "sleep"]:
        return "::".join(segments), line_at_origin(path, origins, len(segments) - 1)
    return None


def path_probe_hits(tokens: list[Token]) -> list[tuple[str, int]]:
    hits: list[tuple[str, int]] = []
    for index in range(len(tokens) - 2):
        if (
            tokens[index].value == "."
            and is_ident(tokens[index + 1].value)
            and ident_name(tokens[index + 1].value) in PATH_PROBE_METHODS
            and tokens[index + 2].value == "("
        ):
            hits.append((ident_name(tokens[index + 1].value), tokens[index + 1].line))
    return hits


def token_ident_lower(token: Token) -> str:
    return ident_name(token.value).lower()


def is_numeric_literal_start(tokens: list[Token], index: int) -> bool:
    if index >= len(tokens):
        return False
    value = tokens[index].value
    if not value:
        return False
    if value[0].isdigit():
        return True
    if value in ("+", "-") and index + 1 < len(tokens):
        return is_numeric_literal_start(tokens, index + 1)
    if value == "." and index + 1 < len(tokens):
        next_value = tokens[index + 1].value
        return bool(next_value) and next_value[0].isdigit()
    return False


def call_has_numeric_argument(tokens: list[Token], open_index: int) -> bool:
    paren = bracket = brace = 0
    expect_argument = True
    index = open_index + 1
    n = len(tokens)
    while index < n:
        value = tokens[index].value
        if value in ("(", "[", "{"):
            if paren == 0 and bracket == 0 and brace == 0:
                expect_argument = False
            if value == "(":
                paren += 1
            elif value == "[":
                bracket += 1
            else:
                brace += 1
            index += 1
            continue
        if value in (")", "]", "}"):
            if value == ")" and paren == 0 and bracket == 0 and brace == 0:
                return False
            if value == ")" and paren > 0:
                paren -= 1
            elif value == "]" and bracket > 0:
                bracket -= 1
            elif value == "}" and brace > 0:
                brace -= 1
            index += 1
            continue
        if paren == 0 and bracket == 0 and brace == 0:
            if value == ",":
                expect_argument = True
            elif expect_argument:
                if is_numeric_literal_start(tokens, index):
                    return True
                expect_argument = False
        index += 1
    return False


def struct_has_numeric_field(tokens: list[Token], brace_index: int) -> bool:
    brace = 1
    paren = bracket = 0
    expect_value = False
    index = brace_index + 1
    n = len(tokens)
    while index < n:
        value = tokens[index].value
        if value == "{":
            brace += 1
            expect_value = False
        elif value == "}":
            brace -= 1
            if brace == 0:
                return False
            expect_value = False
        elif value == "(":
            paren += 1
            expect_value = False
        elif value == ")":
            if paren > 0:
                paren -= 1
        elif value == "[":
            bracket += 1
            expect_value = False
        elif value == "]":
            if bracket > 0:
                bracket -= 1
        elif brace == 1 and paren == 0 and bracket == 0:
            if value == ",":
                expect_value = False
            elif expect_value:
                if is_numeric_literal_start(tokens, index):
                    return True
                expect_value = False
            elif value == ":":
                expect_value = True
        index += 1
    return False


def raw_color_hits(tokens: list[Token]) -> list[tuple[int, str]]:
    hits: list[tuple[int, str]] = []
    n = len(tokens)
    for index, token in enumerate(tokens):
        if not is_ident(token.value):
            continue
        name = token_ident_lower(token)
        if (
            index + 2 < n
            and name in COLOR_CALL_NAMES
            and tokens[index + 1].value == "("
            and call_has_numeric_argument(tokens, index + 1)
        ):
            hits.append((token.line, name))
        if (
            index + 1 < n
            and name in COLOR_STRUCT_NAMES
            and tokens[index + 1].value == "{"
        ):
            previous = tokens[index - 1].value if index > 0 else ""
            if previous in ("->", "impl", "struct", "enum", "union", "trait"):
                continue
            if struct_has_numeric_field(tokens, index + 1):
                hits.append((token.line, name))
    return hits


def banned_extern_crate_hits(tokens: list[Token]) -> list[tuple[str, int]]:
    hits: list[tuple[str, int]] = []
    for index in range(len(tokens) - 2):
        if (
            tokens[index].value == "extern"
            and tokens[index + 1].value == "crate"
            and tokens[index + 2].value in BANNED_SERVICE_CRATES
        ):
            hits.append((tokens[index + 2].value, tokens[index + 2].line))
    return hits


def is_core_source(rel: str) -> bool:
    return rel.startswith(CORE_PREFIX)


class TestOnlyIndex(SIZE_BUDGET.TestOnlyModuleIndex):
    def __init__(self, files: list[Path]) -> None:
        super().__init__(files, test_features=TEST_FEATURES)


def is_ui_layer_source(rel: str) -> bool:
    return rel.startswith(UI_PREFIX) and not is_services_source(rel)


def is_services_source(rel: str) -> bool:
    return rel == f"{UI_PREFIX}services.rs" or rel.startswith(SERVICES_PREFIX)


def is_state_source(rel: str) -> bool:
    return rel == f"{UI_PREFIX}state.rs" or rel.startswith(STATE_PREFIX)


def is_components_source(rel: str) -> bool:
    return rel == f"{UI_PREFIX}components.rs" or rel.startswith(COMPONENTS_PREFIX)


def load_manifest(path: Path) -> dict:
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise ValueError(f"cannot read {path}: {exc}") from exc


def dependency_tables(manifest_data: dict) -> list[dict]:
    tables: list[dict] = []
    for table_name in DEPENDENCY_TABLES:
        table = manifest_data.get(table_name)
        if isinstance(table, dict):
            tables.append(table)
    targets = manifest_data.get("target")
    if isinstance(targets, dict):
        for target in targets.values():
            if not isinstance(target, dict):
                continue
            for table_name in DEPENDENCY_TABLES:
                table = target.get(table_name)
                if isinstance(table, dict):
                    tables.append(table)
    return tables


def path_dependencies(
    manifest_data: dict, workspace_dependencies: dict
) -> list[tuple[str, bool]]:
    dependencies: list[tuple[str, bool]] = []
    for table in dependency_tables(manifest_data):
        for name, spec in table.items():
            if not isinstance(spec, dict):
                continue
            raw_path = spec.get("path")
            if isinstance(raw_path, str):
                dependencies.append((raw_path, False))
                continue
            if spec.get("workspace") is not True:
                continue
            shared = workspace_dependencies.get(name)
            if not isinstance(shared, dict):
                continue
            shared_path = shared.get("path")
            if isinstance(shared_path, str):
                dependencies.append((shared_path, True))
    return dependencies


def matches_workspace_pattern(relative: str, pattern: str) -> bool:
    relative_parts = PurePosixPath(relative).parts
    pattern_parts = PurePosixPath(pattern).parts

    def matches(relative_index: int, pattern_index: int) -> bool:
        if pattern_index == len(pattern_parts):
            return relative_index == len(relative_parts)
        segment = pattern_parts[pattern_index]
        if segment == "**":
            if matches(relative_index, pattern_index + 1):
                return True
            return relative_index < len(relative_parts) and matches(
                relative_index + 1, pattern_index
            )
        return (
            relative_index < len(relative_parts)
            and fnmatch.fnmatchcase(relative_parts[relative_index], segment)
            and matches(relative_index + 1, pattern_index + 1)
        )

    return matches(0, 0)


def normalize_member_path(root: Path, candidate: Path) -> str | None:
    try:
        relative = candidate.resolve().relative_to(root)
    except ValueError:
        return None
    normalized = relative.as_posix()
    if not normalized or normalized == ".":
        return None
    return normalized


def discover_workspace_members(root: Path) -> list[str]:
    members: set[str] = set()
    manifest = root / "Cargo.toml"
    root_data: dict | None = None
    exclude_patterns: list[str] = []
    workspace_dependencies: dict = {}
    if manifest.is_file():
        root_data = load_manifest(manifest)
        workspace = root_data.get("workspace")
        if isinstance(workspace, dict):
            raw_members = workspace.get("members", [])
            if not isinstance(raw_members, list):
                raise ValueError(f"{manifest}: [workspace].members must be a list")
            for raw in raw_members:
                if not isinstance(raw, str):
                    raise ValueError(f"{manifest}: workspace member must be a string")
                if any(ch in raw for ch in "*?["):
                    candidates = [path for path in root.glob(raw) if path.is_dir()]
                else:
                    candidates = [root / raw]
                for path in candidates:
                    try:
                        relative = path.relative_to(root)
                    except ValueError:
                        continue
                    normalized = relative.as_posix()
                    if normalized and normalized != ".":
                        members.add(normalized)
            raw_exclude = workspace.get("exclude", [])
            if not isinstance(raw_exclude, list):
                raise ValueError(f"{manifest}: [workspace].exclude must be a list")
            for raw in raw_exclude:
                if not isinstance(raw, str):
                    raise ValueError(f"{manifest}: workspace exclude must be a string")
                if raw:
                    exclude_patterns.append(raw)
            raw_workspace_dependencies = workspace.get("dependencies", {})
            if not isinstance(raw_workspace_dependencies, dict):
                raise ValueError(
                    f"{manifest}: [workspace].dependencies must be a table"
                )
            workspace_dependencies = raw_workspace_dependencies
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        for child in sorted(crates_dir.iterdir()):
            if not child.is_dir():
                continue
            if (child / "Cargo.toml").is_file() or (child / "src").is_dir():
                members.add(child.relative_to(root).as_posix())

    resolved_root = root.resolve()
    scanned_manifests: set[Path] = set()
    pending_manifests: list[tuple[Path, dict]] = []
    if root_data is not None:
        scanned_manifests.add(manifest.resolve())
        pending_manifests.append((manifest, root_data))
    member_dirs = sorted(members)
    member_index = 0
    while member_index < len(member_dirs) or pending_manifests:
        while member_index < len(member_dirs):
            member = member_dirs[member_index]
            member_index += 1
            member_manifest = root / member / "Cargo.toml"
            resolved_manifest = member_manifest.resolve()
            if resolved_manifest in scanned_manifests or not member_manifest.is_file():
                continue
            scanned_manifests.add(resolved_manifest)
            pending_manifests.append(
                (member_manifest, load_manifest(member_manifest))
            )
        if not pending_manifests:
            break
        manifest_path, manifest_data = pending_manifests.pop(0)
        for raw_path, inherited in path_dependencies(
            manifest_data, workspace_dependencies
        ):
            base = resolved_root if inherited else manifest_path.parent.resolve()
            relative = normalize_member_path(resolved_root, base / raw_path)
            if relative is None:
                continue
            if any(
                matches_workspace_pattern(relative, pattern)
                for pattern in exclude_patterns
            ):
                continue
            if relative not in members:
                members.add(relative)
                member_dirs.append(relative)
    return sorted(members)


def unguarded_member_violations(root: Path) -> list[Violation]:
    violations: list[Violation] = []
    for member in discover_workspace_members(root):
        if member in GUARDED_MEMBER_DIRS:
            continue
        violations.append(
            Violation(
                path=member,
                line=1,
                rule="unguarded-workspace-member",
                message=(
                    f"workspace member {member} has no explicit architecture rules; "
                    "add it to GUARDED_MEMBER_DIRS and its rules in "
                    "scripts/check_architecture.py"
                ),
            )
        )
    return violations


def collect_source_files(root: Path) -> list[Path]:
    core_src = root / "crates" / "playr" / "src"
    if not core_src.is_dir():
        raise ValueError(f"{core_src} is not a directory")
    files = set(core_src.rglob("*.rs"))
    for member in sorted(GUARDED_MEMBER_DIRS):
        member_src = root / member / "src"
        if member_src.is_dir():
            files.update(member_src.rglob("*.rs"))
    return sorted(files)


def check_file(
    root: Path, path: Path, test_index: TestOnlyIndex | None = None
) -> list[Violation]:
    rel = path.relative_to(root).as_posix()
    sanitized = STRIP_FOR_MEASURE(path.read_text(encoding="utf-8"))
    tokens = tokenize_source(sanitized)
    paths, aliases = scan_paths(tokens)
    if test_index is None:
        test_index = TestOnlyIndex(collect_source_files(root))
    test_only = test_index.is_test_only(path)
    violations: set[Violation] = set()

    def add(rule: str, line: int, message: str) -> None:
        violations.add(Violation(rel, line, rule, message))

    if is_core_source(rel):
        for token in tokens:
            if token.value in ("vistora", "playr_vistora"):
                add(
                    "core-vistora",
                    token.line,
                    "core module must not reference the VISTORA crate (vistora, legacy playr_vistora, or legacy crate::vistora)",
                )
        for path_ref in paths:
            if (
                len(path_ref.segments) >= 2
                and path_ref.segments[0] == "crate"
                and path_ref.segments[1] == "vistora"
            ):
                add(
                    "core-vistora",
                    path_ref.lines[1],
                    "core module must not reference the VISTORA crate (vistora, legacy playr_vistora, or legacy crate::vistora)",
                )

    if is_ui_layer_source(rel) and not test_only:
        for path_ref in paths:
            hit = playr_boundary_hit(path_ref)
            if hit is not None:
                full_path, line = hit
                add(
                    "ui-crate-boundary",
                    line,
                    f"{full_path} is not allowed outside services; only internal "
                    f"crate::... paths and {ALLOWED_UI_BACKEND_CALL} are allowed",
                )
        for alias in aliases:
            if alias.path == ("playr", "backend", "normalize"):
                add(
                    "ui-crate-alias",
                    alias.line,
                    f"use playr::backend::normalize as {alias.alias} "
                    "is not allowed outside services",
                )

    if rel.startswith(UI_PREFIX) and not test_only:
        for alias in aliases:
            if is_root_alias_path(alias.path):
                add(
                    "ui-crate-alias",
                    alias.line,
                    f"use {'::'.join(alias.path)} as {alias.alias} "
                    "is not allowed in UI production code",
                )

    alias_map = alias_map_from(aliases)

    if is_ui_layer_source(rel) and not test_only:
        for path_ref in paths:
            if rel not in UI_BOOT_ENV_EXEMPT:
                env_hit = env_path_hit(path_ref, alias_map)
                if env_hit is not None:
                    _, line = env_hit
                    add(
                        "ui-env",
                        line,
                        "std::env is only allowed at the boot boundary "
                        "(lib.rs/app_boot.rs)",
                    )
            io_hit = ui_io_path_hit(path_ref, alias_map)
            if io_hit is not None:
                label, line = io_hit
                if not (label == "std::io" and rel in UI_BOOT_IO_EXEMPT):
                    add(
                        "app-io-boundary",
                        line,
                        f"{label} is not allowed in non-service UI production "
                        "code; route I/O through services",
                    )
            sleep_hit = sleep_path_hit(path_ref, alias_map)
            if sleep_hit is not None:
                label, line = sleep_hit
                add(
                    "ui-sleep",
                    line,
                    f"{label} is not allowed in non-service UI production code",
                )
        for index in range(len(tokens) - 2):
            if (
                tokens[index].value == "extern"
                and tokens[index + 1].value == "crate"
                and tokens[index + 2].value == "ureq"
            ):
                add(
                    "app-io-boundary",
                    tokens[index + 2].line,
                    "ureq is not allowed in non-service UI production code; "
                    "route I/O through services",
                )
        for method, line in path_probe_hits(tokens):
            add(
                "ui-path-probe",
                line,
                f".{method}(...) path probe is not allowed in non-service UI "
                "production code; route filesystem checks through services",
            )

    if is_services_source(rel) and not test_only:
        for path_ref in paths:
            hit = module_hit(path_ref, is_services_forbidden_module)
            if hit is not None:
                prefix, line = hit
                add(
                    "services-to-ui",
                    line,
                    f"{prefix} is not allowed in services; "
                    "services must stay UI-neutral",
                )
            framework = banned_framework_hit(path_ref)
            if framework is not None:
                crate, line = framework
                add(
                    "services-ui-framework",
                    line,
                    f"{crate} is not allowed in services; "
                    "services must stay UI-framework-neutral",
                )
        for crate, line in banned_extern_crate_hits(tokens):
            add(
                "services-ui-framework",
                line,
                f"{crate} is not allowed in services; "
                "services must stay UI-framework-neutral",
            )

    if is_state_source(rel) and not test_only:
        for path_ref in paths:
            hit = module_hit(path_ref, is_state_forbidden_module)
            if hit is not None:
                prefix, line = hit
                add(
                    "state-to-ui",
                    line,
                    f"{prefix} is not allowed in state; state owns its types and "
                    "may only depend on state, services, and external crates",
                )

    if is_components_source(rel) and not test_only:
        for path_ref in paths:
            hit = module_hit(path_ref, is_pages_module)
            if hit is not None:
                prefix, line = hit
                add(
                    "components-to-pages",
                    line,
                    f"{prefix} is not allowed in components; components "
                    "must not depend on pages",
                )

    if rel.startswith(UI_PREFIX) and rel != THEME_PATH:
        for line, name in raw_color_hits(tokens):
            add(
                "theme-literal",
                line,
                f"raw color literal ({name}) is only allowed in {THEME_PATH}",
            )

    return sorted(violations, key=lambda item: (item.line, item.rule, item.message))


def check_tree(root: Path) -> tuple[list[Path], list[Violation]]:
    files = collect_source_files(root)
    test_index = TestOnlyIndex(files)
    violations = unguarded_member_violations(root)
    for path in files:
        violations.extend(check_file(root, path, test_index))
    violations.sort(key=lambda item: (item.path, item.line, item.rule, item.message))
    return files, violations


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=ROOT,
        help="repository root (default: repository containing this script)",
    )
    args = parser.parse_args(argv)
    try:
        files, violations = check_tree(args.root.resolve())
    except ValueError as exc:
        print(f"architecture: error: {exc}", file=sys.stderr)
        return 2
    if violations:
        print("architecture: FAILED")
        for item in violations:
            print(f"{item.path}:{item.line}: {item.rule}: {item.message}")
        print(f"  checked: {len(files)} file(s), {len(violations)} violation(s)")
        return 1
    print("architecture: OK")
    print(f"  checked: {len(files)} file(s), 0 violation(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
