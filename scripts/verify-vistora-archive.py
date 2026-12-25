#!/usr/bin/env python3
"""Verify a staged VISTORA release archive."""

from __future__ import annotations

import argparse
import re
import stat
import sys
import tarfile
import zipfile
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

sys.dont_write_bytecode = True

CHANNELS = ("webview", "native")
PLATFORMS = ("linux", "macos", "windows")
MIT_MARKERS = ("MIT License", "Permission is hereby granted, free of charge")
NOTICE_MARKERS = ("libmpv", "GPL", "LGPL", "hls.js", "Apache")
BUNDLED_LIBRARY_PREFIXES = (
    "libmpv",
    "libav",
    "libsw",
    "avcodec-",
    "avformat-",
    "avutil-",
    "swscale-",
    "swresample-",
)
MACOS_APP_BINARY = "vistora.app/Contents/MacOS/vistora"
MACOS_INFO_PLIST = "vistora.app/Contents/Info.plist"
MACOS_FRAMEWORKS_PREFIX = "vistora.app/Contents/Frameworks/"
WINDOWS_LIBMPV_DLL_NAMES = frozenset({"mpv-2.dll", "libmpv-2.dll", "libmpv.dll"})
MACOS_LIBMPV_DYLIB_RE = re.compile(r"libmpv(?:\..+)?\.dylib", re.IGNORECASE)
TEXT_MEMBER_NAMES = frozenset(
    {
        "LICENSE",
        "THIRD_PARTY_NOTICES.md",
        "Apache-2.0.txt",
        "Fraunces-OFL.txt",
        "Manrope-OFL.txt",
        "hls.js-LICENSE.txt",
    }
)
LICENSE_TEXT_CHECKS = (
    (
        "licenses/Apache-2.0.txt",
        ("Apache License", "Version 2.0, January 2004"),
        "Apache-2.0 license",
    ),
    (
        "licenses/Fraunces-OFL.txt",
        ("SIL Open Font License", "Fraunces"),
        "Fraunces OFL license",
    ),
    (
        "licenses/Manrope-OFL.txt",
        ("SIL Open Font License", "Manrope"),
        "Manrope OFL license",
    ),
    (
        "licenses/hls.js-LICENSE.txt",
        ("Dailymotion", "Apache"),
        "hls.js license",
    ),
)
ARCHIVE_SUFFIXES = (".tar.gz", ".tgz", ".zip")
LDD_TOKEN_RE = re.compile(r"[^\s()]+")
DRIVE_ABSOLUTE_RE = re.compile(r"^[A-Za-z]:")


@dataclass(frozen=True)
class Member:
    name: str
    is_dir: bool = False
    is_symlink: bool = False
    is_regular: bool = True
    text: str | None = None


def archive_stem(archive_path: Path | str) -> str:
    name = Path(archive_path).name
    for suffix in ARCHIVE_SUFFIXES:
        if name.endswith(suffix):
            return name[: -len(suffix)]
    return name


def normalize_member_name(stem: str, raw_name: str) -> tuple[str | None, str | None]:
    if not raw_name:
        return None, "empty archive member name"
    if "\x00" in raw_name:
        return None, f"archive member path contains a NUL byte: {raw_name!r}"
    normalized = raw_name.replace("\\", "/")
    if normalized.startswith("/") or DRIVE_ABSOLUTE_RE.match(normalized):
        return None, f"absolute archive member path is not allowed: {raw_name}"
    trimmed = normalized.rstrip("/")
    if not trimmed:
        return None, f"invalid archive member path: {raw_name}"
    parts = trimmed.split("/")
    if any(part == "" for part in parts):
        return None, f"invalid archive member path: {raw_name}"
    if any(part == ".." for part in parts):
        return None, f"path traversal is not allowed in member path: {raw_name}"
    if parts[0] != stem:
        return None, (
            f"archive member is outside top-level directory {stem}/: {raw_name}"
        )
    return trimmed, None


def is_libmpv_library_name(value: str) -> bool:
    base = value.replace("\\", "/").rsplit("/", 1)[-1].strip().strip(":,;").lower()
    if not base:
        return False
    if base == "libmpv" or base in WINDOWS_LIBMPV_DLL_NAMES:
        return True
    if not (base.startswith("libmpv.") or base.startswith("libmpv-")):
        return False
    return any(marker in base for marker in (".so", ".dylib", ".dll"))


def is_libmpv_dylib_name(value: str) -> bool:
    base = value.replace("\\", "/").rsplit("/", 1)[-1]
    return MACOS_LIBMPV_DYLIB_RE.fullmatch(base) is not None


def parse_ldd_libmpv_lines(ldd_text: str) -> list[str]:
    hits: list[str] = []
    for raw_line in ldd_text.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        for token in LDD_TOKEN_RE.findall(line):
            if token == "=>":
                continue
            if is_libmpv_library_name(token):
                hits.append(line)
                break
    return hits


def check_ldd(channel: str, ldd_text: str) -> list[str]:
    hits = parse_ldd_libmpv_lines(ldd_text)
    if not hits:
        return []
    if channel == "webview":
        return [f"webview archive must not link libmpv, but ldd shows: {hits[0]}"]
    return [
        "native archive must not link libmpv (it is loaded dynamically via "
        f"libloading), but ldd shows: {hits[0]}"
    ]


def _is_bundled_library(member_name: str) -> bool:
    base = member_name.replace("\\", "/").rsplit("/", 1)[-1].lower()
    return base.startswith(BUNDLED_LIBRARY_PREFIXES) or is_libmpv_library_name(base)


def _needs_text(member_name: str) -> bool:
    base = member_name.replace("\\", "/").rsplit("/", 1)[-1]
    return base in TEXT_MEMBER_NAMES


def _decode_text(data: bytes) -> str:
    return data.decode("utf-8", errors="replace")


def _required_members(stem: str, platform: str, channel: str) -> list[str]:
    if channel == "native" and platform == "macos":
        relative = [MACOS_APP_BINARY, MACOS_INFO_PLIST]
    elif channel == "native" and platform == "windows":
        relative = ["vistora.exe"]
    else:
        relative = ["vistora.exe" if platform == "windows" else "vistora"]
    relative.extend(
        [
            "LICENSE",
            "THIRD_PARTY_NOTICES.md",
            "licenses/Apache-2.0.txt",
            "licenses/Fraunces-OFL.txt",
            "licenses/Manrope-OFL.txt",
            "licenses/hls.js-LICENSE.txt",
        ]
    )
    if platform == "linux":
        relative.extend(["vistora.desktop", "vistora.metainfo.xml", "playr.svg"])
    return [f"{stem}/{name}" for name in relative]


def _check_license_texts(
    stem: str,
    regular_paths: set[str],
    file_texts: dict[str, str | None],
    display_names: dict[str, str],
) -> list[str]:
    errors: list[str] = []
    for relative, markers, label in LICENSE_TEXT_CHECKS:
        member_path = f"{stem}/{relative}"
        if member_path not in regular_paths:
            continue
        text = file_texts.get(member_path)
        if text is None:
            errors.append(
                f"cannot read license member: {display_names[member_path]}"
            )
            continue
        missing = [marker for marker in markers if marker not in text]
        if missing:
            errors.append(
                f"{relative} does not contain {label} text; missing: "
                + ", ".join(missing)
            )
    return errors


def validate_contents(
    stem: str,
    channel: str,
    platform: str,
    members: Sequence[Member],
    ldd_text: str | None = None,
) -> list[str]:
    errors: list[str] = []
    if channel not in CHANNELS:
        errors.append(f"unknown channel: {channel}")
    if platform not in PLATFORMS:
        errors.append(f"unknown platform: {platform}")
    if errors:
        return errors

    regular_paths: set[str] = set()
    display_names: dict[str, str] = {}
    file_texts: dict[str, str | None] = {}

    for member in members:
        normalized, name_error = normalize_member_name(stem, member.name)
        if member.is_symlink:
            errors.append(f"symlink or hard link member is not allowed: {member.name}")
        elif not member.is_dir and not member.is_regular:
            errors.append(f"unsupported archive member type: {member.name}")
        if name_error is not None:
            errors.append(name_error)
            normalized = None
        if normalized is not None:
            display_names[normalized] = member.name
            if not member.is_dir and not member.is_symlink and member.is_regular:
                regular_paths.add(normalized)
                if _needs_text(member.name):
                    file_texts.setdefault(normalized, member.text)

        if not member.is_dir:
            library_name = normalized or member.name.replace("\\", "/")
            library_base = library_name.rsplit("/", 1)[-1]
            folded_base = library_base.lower()
            if channel == "native" and platform == "windows":
                if folded_base.endswith(".dll") or _is_bundled_library(member.name):
                    parent = (
                        library_name.rsplit("/", 1)[0]
                        if "/" in library_name
                        else ""
                    )
                    if parent != stem:
                        errors.append(
                            "bundled library member must be at archive root: "
                            f"{member.name}"
                        )
                    elif not folded_base.endswith(".dll"):
                        errors.append(
                            f"bundled library member must be a .dll: {member.name}"
                        )
            elif channel == "native" and platform == "macos":
                frameworks = f"{stem}/{MACOS_FRAMEWORKS_PREFIX}"
                if library_name.startswith(frameworks) and not folded_base.endswith(
                    ".dylib"
                ):
                    errors.append(
                        f"Frameworks member must be a .dylib: {member.name}"
                    )
                elif not library_name.startswith(frameworks) and (
                    _is_bundled_library(member.name)
                    or folded_base.endswith(".dylib")
                ):
                    errors.append(
                        "bundled library member is only allowed under "
                        f"{stem}/{MACOS_FRAMEWORKS_PREFIX}: {member.name}"
                    )
            elif _is_bundled_library(member.name):
                errors.append(f"bundled library member is not allowed: {member.name}")

    if not members:
        errors.append("archive contains no members")

    for required in _required_members(stem, platform, channel):
        if required not in regular_paths:
            errors.append(f"missing required member: {required}")

    if channel == "native" and platform == "macos":
        frameworks = f"{stem}/{MACOS_FRAMEWORKS_PREFIX}"
        if not any(
            path.startswith(frameworks) and is_libmpv_dylib_name(path)
            for path in regular_paths
        ):
            errors.append(
                "missing required libmpv dylib under "
                f"{stem}/{MACOS_FRAMEWORKS_PREFIX} (libmpv.dylib or "
                "libmpv.*.dylib)"
            )
    if channel == "native" and platform == "windows":
        root_prefix = f"{stem}/"
        found_libmpv = False
        for path in regular_paths:
            if not path.startswith(root_prefix):
                continue
            base = path.removeprefix(root_prefix)
            if "/" not in base and base.casefold() in WINDOWS_LIBMPV_DLL_NAMES:
                found_libmpv = True
                break
        if not found_libmpv:
            errors.append(
                "missing required libmpv DLL at archive root "
                f"({root_prefix}): expected mpv-2.dll, libmpv-2.dll, or "
                "libmpv.dll"
            )

    license_path = f"{stem}/LICENSE"
    if license_path in regular_paths:
        license_text = file_texts.get(license_path)
        if license_text is None:
            errors.append(f"cannot read license member: {display_names[license_path]}")
        else:
            missing = [marker for marker in MIT_MARKERS if marker not in license_text]
            if missing:
                errors.append(
                    "LICENSE does not contain MIT license text; missing: "
                    + ", ".join(missing)
                )

    notices_path = f"{stem}/THIRD_PARTY_NOTICES.md"
    if notices_path in regular_paths:
        notices_text = file_texts.get(notices_path)
        if notices_text is None:
            errors.append(
                "cannot read third-party notices member: "
                f"{display_names[notices_path]}"
            )
        else:
            missing = [marker for marker in NOTICE_MARKERS if marker not in notices_text]
            if missing:
                errors.append(
                    "THIRD_PARTY_NOTICES.md missing required markers: "
                    + ", ".join(missing)
                )

    errors.extend(
        _check_license_texts(stem, regular_paths, file_texts, display_names)
    )

    if ldd_text is not None:
        errors.extend(check_ldd(channel, ldd_text))

    return errors


def _extract_tar_members(archive_path: Path) -> list[Member]:
    members: list[Member] = []
    with tarfile.open(archive_path, "r:gz") as archive:
        for item in archive.getmembers():
            is_dir = item.isdir()
            is_symlink = item.issym() or item.islnk()
            is_regular = item.isreg()
            text = None
            if is_regular and _needs_text(item.name):
                handle = archive.extractfile(item)
                if handle is not None:
                    text = _decode_text(handle.read())
            members.append(
                Member(
                    name=item.name,
                    is_dir=is_dir,
                    is_symlink=is_symlink,
                    is_regular=is_regular,
                    text=text,
                )
            )
    return members


def _extract_zip_members(archive_path: Path) -> list[Member]:
    members: list[Member] = []
    with zipfile.ZipFile(archive_path) as archive:
        for info in archive.infolist():
            is_dir = info.is_dir() or info.filename.endswith("/")
            mode = info.external_attr >> 16
            is_symlink = stat.S_ISLNK(mode)
            text = None
            if not is_dir and not is_symlink and _needs_text(info.filename):
                text = _decode_text(archive.read(info))
            members.append(
                Member(
                    name=info.filename,
                    is_dir=is_dir,
                    is_symlink=is_symlink,
                    is_regular=not is_dir and not is_symlink,
                    text=text,
                )
            )
    return members


def read_archive(archive_path: Path) -> tuple[list[Member] | None, list[str]]:
    name = archive_path.name
    if name.endswith((".tar.gz", ".tgz")):
        try:
            return _extract_tar_members(archive_path), []
        except (OSError, EOFError, tarfile.TarError) as exc:
            return None, [f"cannot read tar archive {archive_path}: {exc}"]
    if name.endswith(".zip"):
        try:
            return _extract_zip_members(archive_path), []
        except (OSError, EOFError, zipfile.BadZipFile) as exc:
            return None, [f"cannot read zip archive {archive_path}: {exc}"]
    return None, [
        f"unsupported archive format for {archive_path}: expected .tar.gz or .zip"
    ]


def verify_archive(
    archive_path: Path | str,
    channel: str,
    platform: str = "linux",
    ldd_file: Path | str | None = None,
) -> list[str]:
    path = Path(archive_path)
    if channel not in CHANNELS:
        return [f"unknown channel: {channel}"]
    if platform not in PLATFORMS:
        return [f"unknown platform: {platform}"]
    if not path.is_file():
        return [f"archive not found: {path}"]

    stem = archive_stem(path)
    members, errors = read_archive(path)
    if members is None:
        return errors

    ldd_text: str | None = None
    if ldd_file is not None:
        ldd_path = Path(ldd_file)
        try:
            ldd_text = ldd_path.read_text(encoding="utf-8", errors="replace")
        except OSError as exc:
            return errors + [f"cannot read ldd file {ldd_path}: {exc}"]

    return errors + validate_contents(stem, channel, platform, members, ldd_text)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("archive", type=Path, help="VISTORA .tar.gz or .zip archive")
    parser.add_argument(
        "--channel",
        choices=CHANNELS,
        required=True,
        help="archive channel to validate",
    )
    parser.add_argument(
        "--platform",
        choices=PLATFORMS,
        default="linux",
        help="target platform (default: linux)",
    )
    parser.add_argument(
        "--ldd-file",
        type=Path,
        default=None,
        help="optional file with ldd output for the extracted vistora binary",
    )
    args = parser.parse_args(argv)

    errors = verify_archive(args.archive, args.channel, args.platform, args.ldd_file)
    if errors:
        print("verify-vistora-archive: FAILED", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    ldd_note = ", ldd checked" if args.ldd_file is not None else ""
    print(
        "verify-vistora-archive: OK "
        f"{args.archive.name} (channel={args.channel}, platform={args.platform}{ldd_note})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
