#!/usr/bin/env python3
"""Stage libmpv and its non-system dylib dependencies for macOS packaging."""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
from collections import deque
from collections.abc import Sequence
from pathlib import Path

sys.dont_write_bytecode = True

SYSTEM_PREFIXES = ("/System/Library/", "/usr/lib/", "/Library/Apple/")
DEP_RE = re.compile(r"^\s*(.+?)\s+\(compatibility version")
RPATH_RE = re.compile(r"^\s*path (.+) \(offset \d+\)$")


class StageError(Exception):
    pass


def parse_dependencies(otool_output: str) -> list[str]:
    dependencies: list[str] = []
    for line in otool_output.splitlines()[1:]:
        match = DEP_RE.match(line)
        if match:
            dependencies.append(match.group(1).strip())
    return dependencies


def parse_rpaths(otool_l_output: str) -> list[str]:
    rpaths: list[str] = []
    lines = otool_l_output.splitlines()
    for index, line in enumerate(lines):
        if line.strip() != "cmd LC_RPATH":
            continue
        for candidate in lines[index + 1 : index + 8]:
            match = RPATH_RE.match(candidate)
            if match:
                rpaths.append(match.group(1).strip())
                break
    return rpaths


def is_system_dependency(value: str) -> bool:
    return value.startswith(SYSTEM_PREFIXES)


def _run(command: Sequence[str]) -> str:
    completed = subprocess.run(
        list(command),
        check=False,
        capture_output=True,
        text=True,
    )
    if completed.returncode != 0:
        detail = completed.stderr.strip() or completed.stdout.strip()
        raise StageError(f"{' '.join(command)} failed: {detail}")
    return completed.stdout


def _resolve_rpath(value: str, owner: Path, rpaths: Sequence[str]) -> Path:
    for raw in rpaths:
        if raw.startswith("@loader_path/"):
            candidate_root = owner.parent / raw.removeprefix("@loader_path/")
        elif raw.startswith("@executable_path/"):
            continue
        else:
            candidate_root = Path(raw)
        candidate = (candidate_root / value).resolve()
        if candidate.is_file():
            return candidate
    raise StageError(f"cannot resolve @rpath dependency {value!r} for {owner}")


def resolve_dependency(dependency: str, owner: Path, rpaths: Sequence[str]) -> Path:
    if dependency.startswith("@loader_path/"):
        suffix = dependency.removeprefix("@loader_path/")
        candidate = (owner.parent / suffix).resolve()
    elif dependency.startswith("@rpath/"):
        suffix = dependency.removeprefix("@rpath/")
        return _resolve_rpath(suffix, owner, rpaths)
    elif dependency.startswith("@executable_path/"):
        raise StageError(
            f"unsupported @executable_path dependency {dependency!r} in {owner}"
        )
    else:
        candidate = Path(dependency).resolve()
    if not candidate.is_file():
        raise StageError(f"missing dependency {dependency!r} of {owner}")
    return candidate


def stage_runtime(libmpv: Path, out_dir: Path) -> list[Path]:
    source = libmpv.resolve()
    if not source.is_file():
        raise StageError(f"libmpv source is not a file: {libmpv}")
    out_dir.mkdir(parents=True, exist_ok=True)
    staged: dict[Path, Path] = {}
    records: dict[Path, list[str]] = {}
    queue: deque[Path] = deque([source])
    while queue:
        current = queue.popleft()
        if current in staged:
            continue
        name = "libmpv.dylib" if current == source else current.name
        target = out_dir / name
        if target.exists():
            raise StageError(f"duplicate staged dylib basename: {name}")
        shutil.copy2(current, target)
        target.chmod(target.stat().st_mode | 0o200)
        staged[current] = target
        dependencies = parse_dependencies(_run(["otool", "-L", str(current)]))
        rpaths = parse_rpaths(_run(["otool", "-l", str(current)]))
        resolved_dependencies: list[str] = []
        for dependency in dependencies:
            if is_system_dependency(dependency):
                continue
            resolved = resolve_dependency(dependency, current, rpaths)
            resolved_dependencies.append(dependency)
            if resolved != current:
                queue.append(resolved)
        records[current] = resolved_dependencies

    for current, target in staged.items():
        resolved_dependencies = records[current]
        _run(["install_name_tool", "-id", f"@loader_path/{target.name}", str(target)])
        rpaths = parse_rpaths(_run(["otool", "-l", str(current)]))
        for dependency in resolved_dependencies:
            resolved = resolve_dependency(dependency, current, rpaths)
            replacement = f"@loader_path/{staged[resolved].name}"
            _run(
                [
                    "install_name_tool",
                    "-change",
                    dependency,
                    replacement,
                    str(target),
                ]
            )
    return sorted(staged.values(), key=lambda path: path.name)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--libmpv", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    try:
        staged = stage_runtime(args.libmpv, args.out_dir)
    except StageError as error:
        print(f"stage-macos-libmpv: {error}", file=sys.stderr)
        return 1
    for path in staged:
        print(path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
