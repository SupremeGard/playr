#!/usr/bin/env python3
"""Generate and check the transitive crate table in THIRD_PARTY_NOTICES.md."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

sys.dont_write_bytecode = True

BEGIN_MARKER = "<!-- BEGIN GENERATED TRANSITIVE CRATES -->"
END_MARKER = "<!-- END GENERATED TRANSITIVE CRATES -->"
UNKNOWN_LICENSE = "UNKNOWN"
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUTPUT = REPO_ROOT / "THIRD_PARTY_NOTICES.md"
METADATA_COMMAND = (
    "cargo",
    "metadata",
    "--locked",
    "--all-features",
    "--format-version",
    "1",
)


def _is_license_present(package: Mapping[str, Any]) -> bool:
    license_text = package.get("license")
    return isinstance(license_text, str) and bool(license_text.strip())


def _package_license(package: Mapping[str, Any]) -> str:
    if _is_license_present(package):
        return str(package["license"]).strip()
    return UNKNOWN_LICENSE


def transitive_packages(metadata: Mapping[str, Any]) -> list[tuple[str, str, str]]:
    workspace_members = set(metadata.get("workspace_members", ()))
    packages = []
    for package in metadata.get("packages", ()):
        if package.get("id") in workspace_members:
            continue
        packages.append(
            (
                str(package.get("name", "")),
                str(package.get("version", "")),
                _package_license(package),
            )
        )
    packages.sort(key=lambda package: (package[0], package[1], package[2]))
    return packages


def missing_license_packages(metadata: Mapping[str, Any]) -> list[tuple[str, str]]:
    workspace_members = set(metadata.get("workspace_members", ()))
    missing = [
        (str(package.get("name", "")), str(package.get("version", "")))
        for package in metadata.get("packages", ())
        if package.get("id") not in workspace_members
        and not _is_license_present(package)
    ]
    missing.sort()
    return missing


def _escape_cell(value: str) -> str:
    normalized = " ".join(value.split())
    return normalized.replace("|", "\\|")


def render_generated_block(metadata: Mapping[str, Any]) -> str:
    lines = [
        BEGIN_MARKER,
        "| Crate | Version | License |",
        "| --- | --- | --- |",
    ]
    for name, version, license_text in transitive_packages(metadata):
        lines.append(
            f"| {_escape_cell(name)} | {_escape_cell(version)} | {_escape_cell(license_text)} |"
        )
    lines.append(END_MARKER)
    return "\n".join(lines)


def _marker_span(text: str) -> tuple[int, int]:
    begin_count = text.count(BEGIN_MARKER)
    end_count = text.count(END_MARKER)
    if begin_count != 1 or end_count != 1:
        raise ValueError(
            "notices file must contain exactly one generated-block begin marker and one end marker"
        )
    begin = text.find(BEGIN_MARKER)
    end = text.find(END_MARKER)
    if end < begin:
        raise ValueError("generated-block end marker precedes begin marker")
    return begin, end + len(END_MARKER)


def replace_generated_block(text: str, block: str) -> str:
    begin, end = _marker_span(text)
    return text[:begin] + block + text[end:]


def render_document(text: str, metadata: Mapping[str, Any]) -> str:
    updated = replace_generated_block(text, render_generated_block(metadata))
    if not updated.endswith("\n"):
        updated += "\n"
    return updated


def load_metadata(metadata_path: Path | None) -> Mapping[str, Any]:
    if metadata_path is not None:
        return json.loads(metadata_path.read_text(encoding="utf-8"))
    completed = subprocess.run(
        METADATA_COMMAND,
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
    )
    if completed.returncode != 0:
        message = completed.stderr.strip() or "cargo metadata failed"
        raise RuntimeError(message)
    return json.loads(completed.stdout)


def write_notices(path: Path, text: str) -> None:
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="exit non-zero when the generated block differs from the notices file",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help="notices markdown file to update or check (default: THIRD_PARTY_NOTICES.md)",
    )
    parser.add_argument(
        "--metadata",
        type=Path,
        default=None,
        help="read cargo metadata JSON from PATH instead of running cargo metadata",
    )
    args = parser.parse_args(argv)
    try:
        metadata = load_metadata(args.metadata)
        missing = missing_license_packages(metadata)
        if missing:
            listed = ", ".join(f"{name} {version}" for name, version in missing)
            print(
                f"generate_third_party_notices: missing license metadata for {listed}",
                file=sys.stderr,
            )
            return 1
        current = args.output.read_text(encoding="utf-8")
        expected = render_document(current, metadata)
        if args.check:
            if current != expected:
                print(
                    "generate_third_party_notices: generated block is out of date in "
                    f"{args.output}; run python3 scripts/generate_third_party_notices.py",
                    file=sys.stderr,
                )
                return 1
            print(f"generate_third_party_notices: OK {args.output.name}")
            return 0
        write_notices(args.output, expected)
    except (OSError, RuntimeError, ValueError) as exc:
        print(f"generate_third_party_notices: {exc}", file=sys.stderr)
        return 1
    print(f"generate_third_party_notices: updated {args.output.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
