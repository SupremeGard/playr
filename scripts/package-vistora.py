#!/usr/bin/env python3
"""Build VISTORA release archives and derive their version label."""

from __future__ import annotations

import argparse
import hashlib
import io
import os
import re
import stat
import sys
import tarfile
import tempfile
import zipfile
from collections.abc import Mapping, Sequence
from pathlib import Path

sys.dont_write_bytecode = True

REPO_ROOT = Path(__file__).resolve().parent.parent
PLATFORMS = ("linux", "macos", "windows")
CHANNELS = ("webview", "native")
SAFE_VERSION_RE = re.compile(r"[A-Za-z0-9._+-]+")
CARGO_VERSION_RE = re.compile(r'^version = "(.*)"')
PLATFORM_SUFFIXES = {
    "linux": "linux-x86_64",
    "macos": "macos-aarch64",
    "windows": "windows-x86_64",
}
BINARY_NAMES = frozenset({"vistora", "vistora.exe"})
LICENSE_SOURCES = (
    ("licenses/Apache-2.0.txt", "licenses/Apache-2.0.txt"),
    ("licenses/Fraunces-OFL.txt", "licenses/Fraunces-OFL.txt"),
    ("licenses/Manrope-OFL.txt", "licenses/Manrope-OFL.txt"),
    (
        "crates/playr-vistora/assets/vendor/hls/LICENSE",
        "licenses/hls.js-LICENSE.txt",
    ),
)
LINUX_SOURCES = (
    ("packaging/vistora.desktop", "vistora.desktop"),
    ("packaging/vistora.metainfo.xml", "vistora.metainfo.xml"),
    ("packaging/playr.svg", "playr.svg"),
)
BINARY_MODE = 0o755
FILE_MODE = 0o644


class PackagerError(Exception):
    pass


def _is_safe_version(value: str) -> bool:
    return bool(SAFE_VERSION_RE.fullmatch(value))


def _cargo_version(project_root: Path) -> str:
    try:
        text = (project_root / "Cargo.toml").read_text(encoding="utf-8")
    except (OSError, UnicodeError):
        return ""
    for line in text.splitlines():
        match = CARGO_VERSION_RE.match(line)
        if match:
            return match.group(1)
    return ""


def derive_version(
    project_root: Path, env: Mapping[str, str] | None = None
) -> str:
    values = os.environ if env is None else env
    raw = values.get("INPUT_VERSION", "")
    if not raw and values.get("GITHUB_REF_TYPE", "") == "tag":
        raw = values.get("GITHUB_REF_NAME", "")
    if raw.startswith("v"):
        raw = raw[1:]
    if not _is_safe_version(raw):
        raw = _cargo_version(project_root)
    if not raw:
        raise PackagerError("failed to derive a safe version label")
    return raw


def _archive_stem(platform: str, channel: str, version: str) -> str:
    if platform not in PLATFORMS:
        raise PackagerError(f"unknown platform: {platform}")
    if channel not in CHANNELS:
        raise PackagerError(f"unknown channel: {channel}")
    if channel == "native" and platform != "linux":
        raise PackagerError("native channel is only supported on linux")
    if not _is_safe_version(version):
        raise PackagerError(f"invalid version label: {version!r}")
    prefix = "vistora-native" if channel == "native" else "vistora"
    return f"{prefix}-{version}-{PLATFORM_SUFFIXES[platform]}"


def _member_mode(relative: str) -> int:
    return BINARY_MODE if relative in BINARY_NAMES else FILE_MODE


def _source_files(
    platform: str, binary: Path, project_root: Path
) -> dict[str, Path]:
    binary_name = "vistora.exe" if platform == "windows" else "vistora"
    sources: dict[str, Path] = {
        binary_name: binary,
        "LICENSE": project_root / "LICENSE",
        "THIRD_PARTY_NOTICES.md": project_root / "THIRD_PARTY_NOTICES.md",
    }
    for source, member in LICENSE_SOURCES:
        sources[member] = project_root / source
    if platform == "linux":
        for source, member in LINUX_SOURCES:
            sources[member] = project_root / source
    if platform == "windows":
        loader = binary.parent / "WebView2Loader.dll"
        if loader.is_file():
            sources["WebView2Loader.dll"] = loader
    return sources


def _read_sources(sources: Mapping[str, Path]) -> dict[str, bytes]:
    missing = [str(path) for path in sources.values() if not path.is_file()]
    if missing:
        raise PackagerError("missing required source file: " + ", ".join(missing))
    contents: dict[str, bytes] = {}
    for member, path in sources.items():
        try:
            contents[member] = path.read_bytes()
        except OSError as exc:
            raise PackagerError(f"cannot read {path}: {exc}") from exc
    return contents


def _write_archive(
    path: Path,
    platform: str,
    stem: str,
    contents: Mapping[str, bytes],
) -> None:
    if platform == "windows":
        with zipfile.ZipFile(
            path, "w", compression=zipfile.ZIP_DEFLATED
        ) as archive:
            for relative, data in contents.items():
                info = zipfile.ZipInfo(f"{stem}/{relative}")
                info.compress_type = zipfile.ZIP_DEFLATED
                info.create_system = 3
                info.external_attr = (
                    stat.S_IFREG | _member_mode(relative)
                ) << 16
                archive.writestr(info, data)
        return
    with tarfile.open(path, "w:gz") as archive:
        for relative, data in contents.items():
            info = tarfile.TarInfo(f"{stem}/{relative}")
            info.size = len(data)
            info.mode = _member_mode(relative)
            archive.addfile(info, io.BytesIO(data))


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(8192), b""):
            digest.update(chunk)
    return digest.hexdigest()


def create_archive(
    *,
    platform: str,
    channel: str,
    version: str,
    binary: Path,
    out_dir: Path,
    project_root: Path,
) -> tuple[Path, str | None]:
    stem = _archive_stem(platform, channel, version)
    suffix = ".zip" if platform == "windows" else ".tar.gz"
    archive_path = out_dir / f"{stem}{suffix}"
    sidecar_path = out_dir / f"{stem}{suffix}.sha256"
    if not project_root.is_dir():
        raise PackagerError(f"project root not found: {project_root}")
    if out_dir.exists() and not out_dir.is_dir():
        raise PackagerError(f"output path is not a directory: {out_dir}")
    for target in (archive_path, sidecar_path):
        if target.exists() and target.is_dir():
            raise PackagerError(f"output path is a directory: {target}")
    sources = _source_files(platform, binary, project_root)
    contents = _read_sources(sources)
    notice: str | None = None
    if platform == "windows" and "WebView2Loader.dll" not in sources:
        notice = (
            f"WebView2Loader.dll not emitted beside {binary}; "
            "MSVC links WebView2LoaderStatic"
        )

    out_dir.mkdir(parents=True, exist_ok=True)
    temp_archive: Path | None = None
    temp_sidecar: Path | None = None
    try:
        fd, temp_archive_name = tempfile.mkstemp(
            dir=out_dir, prefix=f".{archive_path.name}.", suffix=".tmp"
        )
        os.close(fd)
        temp_archive = Path(temp_archive_name)
        _write_archive(temp_archive, platform, stem, contents)
        temp_archive.chmod(FILE_MODE)
        digest = _sha256_file(temp_archive)
        fd, temp_sidecar_name = tempfile.mkstemp(
            dir=out_dir, prefix=f".{sidecar_path.name}.", suffix=".tmp"
        )
        os.close(fd)
        temp_sidecar = Path(temp_sidecar_name)
        temp_sidecar.write_bytes(
            f"{digest}  {archive_path.name}\n".encode("utf-8")
        )
        temp_sidecar.chmod(FILE_MODE)
        os.replace(temp_archive, archive_path)
        temp_archive = None
        os.replace(temp_sidecar, sidecar_path)
        temp_sidecar = None
    except Exception:
        if temp_archive is not None:
            temp_archive.unlink(missing_ok=True)
        if temp_sidecar is not None:
            temp_sidecar.unlink(missing_ok=True)
        raise
    return archive_path, notice


def _write_stdout_line(text: str) -> None:
    buffer = getattr(sys.stdout, "buffer", None)
    if buffer is None:
        sys.stdout.write(text + "\n")
        return
    sys.stdout.flush()
    buffer.write((text + "\n").encode("utf-8"))
    buffer.flush()


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--project-root",
        type=Path,
        dest="global_project_root",
        default=None,
        help="project root containing Cargo.toml and packaging inputs",
    )
    subparsers = parser.add_subparsers(dest="command", required=True)
    version_parser = subparsers.add_parser(
        "version", help="derive and print the safe version label"
    )
    version_parser.add_argument(
        "--project-root",
        type=Path,
        default=None,
        help="project root containing Cargo.toml",
    )
    archive_parser = subparsers.add_parser(
        "archive", help="create a release archive and SHA-256 sidecar"
    )
    archive_parser.add_argument("--platform", required=True)
    archive_parser.add_argument("--channel", required=True)
    archive_parser.add_argument("--version", required=True)
    archive_parser.add_argument("--binary", type=Path, required=True)
    archive_parser.add_argument("--out-dir", type=Path, required=True)
    archive_parser.add_argument(
        "--project-root",
        type=Path,
        default=None,
        help="project root containing packaging inputs",
    )
    return parser


def _project_root(args: argparse.Namespace) -> Path:
    root = args.project_root or args.global_project_root
    return REPO_ROOT if root is None else Path(root)


def main(argv: Sequence[str] | None = None) -> int:
    args = _build_parser().parse_args(argv)
    try:
        if args.command == "version":
            _write_stdout_line(derive_version(_project_root(args)))
            return 0
        archive, notice = create_archive(
            platform=args.platform,
            channel=args.channel,
            version=args.version,
            binary=args.binary,
            out_dir=args.out_dir,
            project_root=_project_root(args),
        )
        if notice:
            print(notice)
        return 0
    except (
        PackagerError,
        OSError,
        tarfile.TarError,
        zipfile.BadZipFile,
    ) as exc:
        print(f"package-vistora: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
