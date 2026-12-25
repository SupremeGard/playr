#!/usr/bin/env python3
"""Build VISTORA release archives and derive their version label."""

from __future__ import annotations

import argparse
import hashlib
import io
import os
import plistlib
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
MACOS_APP_EXECUTABLE = "vistora.app/Contents/MacOS/vistora"
MACOS_APP_INFO_PLIST = "vistora.app/Contents/Info.plist"
MACOS_APP_FRAMEWORKS_DIR = "vistora.app/Contents/Frameworks"
WINDOWS_LIBMPV_DLL_NAMES = frozenset({"mpv-2.dll", "libmpv-2.dll", "libmpv.dll"})
MACOS_LIBMPV_DYLIB_RE = re.compile(r"libmpv(?:\..+)?\.dylib", re.IGNORECASE)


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
    if not _is_safe_version(version):
        raise PackagerError(f"invalid version label: {version!r}")
    prefix = "vistora-native" if channel == "native" else "vistora"
    return f"{prefix}-{version}-{PLATFORM_SUFFIXES[platform]}"


def _member_mode(relative: str, platform: str, channel: str) -> int:
    if channel == "native":
        if platform == "macos":
            if relative == MACOS_APP_EXECUTABLE or (
                relative.startswith(f"{MACOS_APP_FRAMEWORKS_DIR}/")
                and relative.lower().endswith(".dylib")
            ):
                return BINARY_MODE
            return FILE_MODE
        if platform == "windows":
            if relative.lower().endswith((".exe", ".dll")):
                return BINARY_MODE
            return FILE_MODE
    return BINARY_MODE if relative in BINARY_NAMES else FILE_MODE


def _info_plist(version: str) -> bytes:
    payload = {
        "CFBundleExecutable": "vistora",
        "CFBundleIdentifier": "com.playr.vistora",
        "CFBundleName": "VISTORA",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
    }
    return plistlib.dumps(payload, fmt=plistlib.FMT_XML, sort_keys=True)


def _runtime_library_members(
    runtime_libs: Sequence[Path],
    platform: str,
    channel: str,
    existing_members: Sequence[str],
) -> list[tuple[str, Path]]:
    paths = [Path(item) for item in runtime_libs]
    if not paths:
        return []
    if channel == "webview":
        raise PackagerError(
            f"webview archive must not bundle runtime libraries: {paths[0]}"
        )
    if platform == "linux":
        raise PackagerError(
            "linux native archive uses system libmpv and must not bundle "
            f"runtime libraries: {paths[0]}"
        )
    if platform == "macos":
        extension = ".dylib"
        member_prefix = f"{MACOS_APP_FRAMEWORKS_DIR}/"
        label = "macOS"
    else:
        extension = ".dll"
        member_prefix = ""
        label = "Windows"
    seen_basenames: set[str] = set()
    seen_members = {member.casefold() for member in existing_members}
    members: list[tuple[str, Path]] = []
    for path in paths:
        if not path.is_file():
            raise PackagerError(
                f"runtime library is not an existing regular file: {path}"
            )
        basename = path.name
        if not basename:
            raise PackagerError(f"invalid runtime library path: {path}")
        folded = basename.casefold()
        if folded in seen_basenames:
            raise PackagerError(
                f"duplicate runtime library basename: {basename}"
            )
        seen_basenames.add(folded)
        if not folded.endswith(extension):
            raise PackagerError(
                f"{label} runtime library must end with {extension}: {path}"
            )
        relative = f"{member_prefix}{basename}"
        folded_member = relative.casefold()
        if folded_member in seen_members:
            raise PackagerError(
                f"runtime library {basename} collides with archive member: "
                f"{relative}"
            )
        seen_members.add(folded_member)
        members.append((relative, path))
    if platform == "macos":
        if not any(
            MACOS_LIBMPV_DYLIB_RE.fullmatch(path.name) is not None
            for _, path in members
        ):
            raise PackagerError(
                "macOS native archive requires a libmpv dylib runtime library "
                "(libmpv.dylib or libmpv.*.dylib)"
            )
    elif not any(
        path.name.casefold() in WINDOWS_LIBMPV_DLL_NAMES
        for _, path in members
    ):
        raise PackagerError(
            "Windows native archive requires a libmpv DLL runtime library "
            "(mpv-2.dll, libmpv-2.dll, or libmpv.dll)"
        )
    return members


def _source_files(
    platform: str,
    channel: str,
    version: str,
    binary: Path,
    project_root: Path,
    runtime_libs: Sequence[Path],
) -> dict[str, Path | bytes]:
    binary_name = "vistora.exe" if platform == "windows" else "vistora"
    if channel == "native" and platform == "macos":
        binary_name = MACOS_APP_EXECUTABLE
    docs: dict[str, Path] = {
        "LICENSE": project_root / "LICENSE",
        "THIRD_PARTY_NOTICES.md": project_root / "THIRD_PARTY_NOTICES.md",
    }
    for source, member in LICENSE_SOURCES:
        docs[member] = project_root / source
    linux_files: dict[str, Path] = {}
    if platform == "linux":
        for source, member in LINUX_SOURCES:
            linux_files[member] = project_root / source
    existing_members = [binary_name, *docs, *linux_files]
    if channel == "native" and platform == "macos":
        existing_members.append(MACOS_APP_INFO_PLIST)
    loader: Path | None = None
    if platform == "windows":
        loader_path = binary.parent / "WebView2Loader.dll"
        if loader_path.is_file():
            loader = loader_path
            existing_members.append("WebView2Loader.dll")
    runtime_members = _runtime_library_members(
        runtime_libs, platform, channel, existing_members
    )
    if channel == "native" and platform == "macos":
        sources: dict[str, Path | bytes] = {
            MACOS_APP_EXECUTABLE: binary,
            MACOS_APP_INFO_PLIST: _info_plist(version),
        }
        for relative, path in runtime_members:
            sources[relative] = path
        sources.update(docs)
        return sources
    if channel == "native" and platform == "windows":
        sources = {"vistora.exe": binary}
        for relative, path in runtime_members:
            sources[relative] = path
        if loader is not None:
            sources["WebView2Loader.dll"] = loader
        sources.update(docs)
        return sources
    sources = {binary_name: binary}
    sources.update(docs)
    sources.update(linux_files)
    if loader is not None:
        sources["WebView2Loader.dll"] = loader
    return sources


def _read_sources(sources: Mapping[str, Path | bytes]) -> dict[str, bytes]:
    missing = [
        str(source)
        for source in sources.values()
        if isinstance(source, Path) and not source.is_file()
    ]
    if missing:
        raise PackagerError("missing required source file: " + ", ".join(missing))
    contents: dict[str, bytes] = {}
    for member, source in sources.items():
        if isinstance(source, bytes):
            contents[member] = source
            continue
        try:
            contents[member] = source.read_bytes()
        except OSError as exc:
            raise PackagerError(f"cannot read {source}: {exc}") from exc
    return contents


def _write_archive(
    path: Path,
    platform: str,
    channel: str,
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
                    stat.S_IFREG | _member_mode(relative, platform, channel)
                ) << 16
                archive.writestr(info, data)
        return
    with tarfile.open(path, "w:gz") as archive:
        for relative, data in contents.items():
            info = tarfile.TarInfo(f"{stem}/{relative}")
            info.size = len(data)
            info.mode = _member_mode(relative, platform, channel)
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
    runtime_libs: Sequence[Path] = (),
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
    sources = _source_files(
        platform, channel, version, binary, project_root, runtime_libs
    )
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
        _write_archive(temp_archive, platform, channel, stem, contents)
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
    archive_parser.add_argument(
        "--platform", required=True, help="target platform (linux, macos, windows)"
    )
    archive_parser.add_argument(
        "--channel", required=True, help="archive channel (webview or native)"
    )
    archive_parser.add_argument("--version", required=True)
    archive_parser.add_argument("--binary", type=Path, required=True)
    archive_parser.add_argument("--out-dir", type=Path, required=True)
    archive_parser.add_argument(
        "--runtime-lib",
        dest="runtime_libs",
        type=Path,
        action="append",
        default=[],
        metavar="PATH",
        help=(
            "native runtime library to bundle (repeatable; macOS .dylib, "
            "Windows .dll)"
        ),
    )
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
            runtime_libs=args.runtime_libs,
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
