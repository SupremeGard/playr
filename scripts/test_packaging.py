#!/usr/bin/env python3
from __future__ import annotations

import hashlib
import importlib.util
import io
import json
import os
import plistlib
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
import zipfile
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO_ROOT = ROOT.parent
VERIFIER_PATH = ROOT / "verify-vistora-archive.py"
GENERATOR_PATH = ROOT / "generate_third_party_notices.py"
PACKAGER_PATH = ROOT / "package-vistora.py"
STAGE_MACOS_PATH = ROOT / "stage_macos_libmpv.py"
sys.dont_write_bytecode = True


def load_verifier():
    spec = importlib.util.spec_from_file_location(
        "verify_vistora_archive", VERIFIER_PATH
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def load_generator():
    spec = importlib.util.spec_from_file_location(
        "generate_third_party_notices", GENERATOR_PATH
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def load_packager():
    spec = importlib.util.spec_from_file_location(
        "package_vistora", PACKAGER_PATH
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def load_macos_stager():
    spec = importlib.util.spec_from_file_location(
        "stage_macos_libmpv", STAGE_MACOS_PATH
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


VERIFIER = load_verifier()
GENERATOR = load_generator()
PACKAGER = load_packager()
MACOS_STAGER = load_macos_stager()
MIT_LICENSE = (REPO_ROOT / "LICENSE").read_text(encoding="utf-8")
CANONICAL_LICENSE_PATHS = {
    "licenses/Apache-2.0.txt": REPO_ROOT / "licenses" / "Apache-2.0.txt",
    "licenses/Fraunces-OFL.txt": REPO_ROOT / "licenses" / "Fraunces-OFL.txt",
    "licenses/Manrope-OFL.txt": REPO_ROOT / "licenses" / "Manrope-OFL.txt",
    "licenses/hls.js-LICENSE.txt": (
        REPO_ROOT
        / "crates"
        / "playr-vistora"
        / "assets"
        / "vendor"
        / "hls"
        / "LICENSE"
    ),
}
VALID_NOTICES = (
    "# Third-party notices\n"
    "libmpv / FFmpeg use GPL or LGPL.\n"
    "hls.js is Apache-2.0.\n"
)
CLEAN_LDD = (
    "linux-vdso.so.1 (0x00007fff00000000)\n"
    "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007f0000000000)\n"
    "libwebkit2gtk-4.1.so.0 => /lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0 "
    "(0x00007f0000000000)\n"
    "/lib64/ld-linux-x86-64.so.2 (0x00007f0000000000)\n"
)
LIBMPV_LDD = (
    "linux-vdso.so.1 (0x00007fff00000000)\n"
    "libmpv.so.2 => /lib/x86_64-linux-gnu/libmpv.so.2 (0x00007f0000000000)\n"
    "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007f0000000000)\n"
)
MISSING_LIBMPV_LDD = (
    "linux-vdso.so.1 (0x00007fff00000000)\n"
    "libmpv.so.2 => not found\n"
    "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007f0000000000)\n"
)
MACOS_APP_BINARY = "vistora.app/Contents/MacOS/vistora"
MACOS_INFO_PLIST = "vistora.app/Contents/Info.plist"
MACOS_FRAMEWORKS_PREFIX = "vistora.app/Contents/Frameworks/"


def expected_info_plist(version: str = "1.9.0") -> bytes:
    return plistlib.dumps(
        {
            "CFBundleExecutable": "vistora",
            "CFBundleIdentifier": "com.playr.vistora",
            "CFBundleName": "VISTORA",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version,
        },
        fmt=plistlib.FMT_XML,
        sort_keys=True,
    )


def synthetic_metadata() -> dict:
    return {
        "workspace_members": ["workspace-playr"],
        "packages": [
            {
                "id": "workspace-playr",
                "name": "playr",
                "version": "1.9.0",
                "license": "MIT",
            },
            {
                "id": "zeta",
                "name": "zeta",
                "version": "2.0.0",
                "license": "MIT OR Apache-2.0",
            },
            {
                "id": "alpha-old",
                "name": "alpha",
                "version": "1.0.0",
                "license": "MIT",
            },
            {
                "id": "alpha-new",
                "name": "alpha",
                "version": "1.2.0",
                "license": "Apache-2.0",
            },
            {
                "id": "pipe",
                "name": "pipe",
                "version": "0.1.0",
                "license": "MIT | Apache-2.0",
            },
        ],
    }


def notices_template() -> str:
    return (
        "# Third-party notices\n\n"
        "Hand-written intro.\n\n"
        f"{GENERATOR.BEGIN_MARKER}\n"
        "stale table\n"
        f"{GENERATOR.END_MARKER}\n\n"
        "Hand-written tail.\n"
    )


def standard_entries(platform: str = "linux", channel: str = "webview") -> dict[str, bytes]:
    entries: dict[str, bytes] = {}
    if channel == "native" and platform == "macos":
        entries[MACOS_APP_BINARY] = b"fake binary\n"
        entries[MACOS_INFO_PLIST] = expected_info_plist()
        entries[f"{MACOS_FRAMEWORKS_PREFIX}libmpv.dylib"] = b"fake libmpv\n"
        entries[f"{MACOS_FRAMEWORKS_PREFIX}libavcodec.61.dylib"] = (
            b"fake libavcodec\n"
        )
    elif channel == "native" and platform == "windows":
        entries["vistora.exe"] = b"fake binary\n"
        entries["mpv-2.dll"] = b"fake libmpv\n"
        entries["avcodec-61.dll"] = b"fake avcodec\n"
    else:
        binary = "vistora.exe" if platform == "windows" else "vistora"
        entries[binary] = b"fake binary\n"
    entries["LICENSE"] = MIT_LICENSE.encode("utf-8")
    entries["THIRD_PARTY_NOTICES.md"] = VALID_NOTICES.encode("utf-8")
    for relative, path in CANONICAL_LICENSE_PATHS.items():
        entries[relative] = path.read_text(encoding="utf-8").encode("utf-8")
    if platform == "linux":
        entries.update(
            {
                "vistora.desktop": b"[Desktop Entry]\n",
                "vistora.metainfo.xml": b"<component/>\n",
                "playr.svg": b"<svg/>\n",
            }
        )
    return entries


def write_tar(
    path: Path,
    stem: str,
    entries: dict[str, bytes],
    raw_members: list[tuple[str, bytes]] | None = None,
    symlinks: list[tuple[str, str]] | None = None,
) -> None:
    with tarfile.open(path, "w:gz") as archive:
        for relative, data in entries.items():
            info = tarfile.TarInfo(f"{stem}/{relative}")
            info.size = len(data)
            info.mode = 0o755 if relative.startswith("vistora") else 0o644
            archive.addfile(info, io.BytesIO(data))
        for name, data in raw_members or []:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o644
            archive.addfile(info, io.BytesIO(data))
        for name, target in symlinks or []:
            info = tarfile.TarInfo(name)
            info.type = tarfile.SYMTYPE
            info.linkname = target
            archive.addfile(info)


def write_zip(
    path: Path,
    stem: str,
    entries: dict[str, bytes],
    symlinks: list[str] | None = None,
) -> None:
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for relative, data in entries.items():
            archive.writestr(f"{stem}/{relative}", data)
        for relative in symlinks or []:
            info = zipfile.ZipInfo(f"{stem}/{relative}")
            info.external_attr = (stat.S_IFLNK | 0o777) << 16
            archive.writestr(info, "target")


class PackagingVerifierTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def make_tar(
        self,
        name: str,
        entries: dict[str, bytes] | None = None,
        *,
        channel: str = "webview",
        platform: str = "linux",
        raw_members: list[tuple[str, bytes]] | None = None,
        symlinks: list[tuple[str, str]] | None = None,
    ) -> tuple[Path, str]:
        path = self.root / name
        stem = VERIFIER.archive_stem(path)
        write_tar(
            path,
            stem,
            standard_entries(platform, channel) if entries is None else entries,
            raw_members=raw_members,
            symlinks=symlinks,
        )
        return path, stem

    def make_zip(
        self,
        name: str,
        entries: dict[str, bytes] | None = None,
        *,
        channel: str = "webview",
        platform: str = "windows",
        symlinks: list[str] | None = None,
    ) -> tuple[Path, str]:
        path = self.root / name
        stem = VERIFIER.archive_stem(path)
        write_zip(
            path,
            stem,
            standard_entries(platform, channel) if entries is None else entries,
            symlinks=symlinks,
        )
        return path, stem

    def write_ldd(self, name: str, text: str) -> Path:
        path = self.root / name
        path.write_text(text, encoding="utf-8")
        return path

    def verify(
        self,
        archive: Path,
        channel: str = "webview",
        platform: str = "linux",
        ldd: Path | None = None,
    ) -> list[str]:
        return VERIFIER.verify_archive(archive, channel, platform, ldd)

    def test_valid_webview_linux_archive_passes(self):
        archive, _ = self.make_tar("vistora-1.9.0-linux-x86_64.tar.gz")
        self.assertEqual(self.verify(archive), [])

    def test_valid_native_linux_archive_passes(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz",
            channel="native",
        )
        self.assertEqual(self.verify(archive, channel="native"), [])

    def test_valid_macos_and_windows_native_archives_pass(self):
        macos_archive, _ = self.make_tar(
            "vistora-native-1.9.0-macos-aarch64.tar.gz",
            channel="native",
            platform="macos",
        )
        self.assertEqual(
            self.verify(macos_archive, channel="native", platform="macos"), []
        )
        windows_archive, _ = self.make_zip(
            "vistora-native-1.9.0-windows-x86_64.zip",
            channel="native",
            platform="windows",
        )
        self.assertEqual(
            self.verify(windows_archive, channel="native", platform="windows"), []
        )

    def test_valid_macos_webview_archive_passes(self):
        archive, _ = self.make_tar(
            "vistora-1.9.0-macos-aarch64.tar.gz",
            channel="webview",
            platform="macos",
        )
        self.assertEqual(
            self.verify(archive, channel="webview", platform="macos"), []
        )

    def test_macos_native_accepts_versioned_and_uppercase_libmpv_dylib(self):
        for dylib_name in ("libmpv.2.dylib", "LIBMPV.3.DYLIB"):
            with self.subTest(dylib_name=dylib_name):
                entries = standard_entries("macos", "native")
                del entries[f"{MACOS_FRAMEWORKS_PREFIX}libmpv.dylib"]
                entries[f"{MACOS_FRAMEWORKS_PREFIX}{dylib_name}"] = (
                    b"fake libmpv\n"
                )
                archive, _ = self.make_tar(
                    "vistora-native-1.9.0-macos-aarch64.tar.gz",
                    entries=entries,
                    channel="native",
                    platform="macos",
                )
                self.assertEqual(
                    self.verify(archive, channel="native", platform="macos"), []
                )

    def test_valid_zip_windows_archive_passes(self):
        path = self.root / "vistora-1.9.0-windows-x86_64.zip"
        stem = VERIFIER.archive_stem(path)
        write_zip(path, stem, standard_entries("windows", "webview"))
        self.assertEqual(self.verify(path, platform="windows"), [])

    def test_missing_license_fails(self):
        entries = standard_entries()
        del entries["LICENSE"]
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
        )
        errors = self.verify(archive)
        self.assertTrue(any("LICENSE" in error for error in errors), errors)

    def test_missing_third_party_notices_fails(self):
        entries = standard_entries()
        del entries["THIRD_PARTY_NOTICES.md"]
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
        )
        errors = self.verify(archive)
        self.assertTrue(
            any("THIRD_PARTY_NOTICES.md" in error for error in errors), errors
        )

    def test_missing_binary_fails(self):
        entries = standard_entries()
        del entries["vistora"]
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
        )
        errors = self.verify(archive)
        self.assertTrue(any("vistora" in error for error in errors), errors)

    def test_missing_linux_desktop_members_fail_for_both_channels(self):
        for channel in ("webview", "native"):
            for member in ("vistora.desktop", "vistora.metainfo.xml", "playr.svg"):
                with self.subTest(channel=channel, member=member):
                    entries = standard_entries(channel=channel)
                    del entries[member]
                    archive, _ = self.make_tar(
                        f"vistora-{channel}-1.9.0-linux-x86_64.tar.gz",
                        entries=entries,
                        channel=channel,
                    )
                    errors = self.verify(archive, channel=channel)
                    self.assertTrue(
                        any(member in error for error in errors), errors
                    )

    def test_bundled_libmpv_and_ffmpeg_members_fail(self):
        for library in ("libmpv.so.2", "libavcodec.so.60", "libavformat.so.60"):
            with self.subTest(library=library):
                entries = standard_entries()
                entries[library] = b"bundled"
                archive, _ = self.make_tar(
                    "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
                )
                errors = self.verify(archive)
                self.assertTrue(
                    any("bundled library" in error for error in errors), errors
                )

    def test_bundled_libmpv_fails_for_native_channel_too(self):
        entries = standard_entries(channel="native")
        entries["libmpv.so.2"] = b"bundled"
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz",
            entries=entries,
            channel="native",
        )
        errors = self.verify(archive, channel="native")
        self.assertTrue(
            any("bundled library" in error for error in errors), errors
        )

    def test_bundled_libmpv_fails_for_macos_and_windows_webview(self):
        macos_entries = standard_entries("macos", "webview")
        macos_entries["libmpv.dylib"] = b"bundled"
        macos_archive, _ = self.make_tar(
            "vistora-1.9.0-macos-aarch64.tar.gz",
            entries=macos_entries,
            channel="webview",
            platform="macos",
        )
        macos_errors = self.verify(
            macos_archive, channel="webview", platform="macos"
        )
        self.assertTrue(
            any("bundled library" in error for error in macos_errors),
            macos_errors,
        )

        for library in ("mpv-2.dll", "libavcodec-61.dll", "avcodec-61.dll"):
            with self.subTest(library=library):
                windows_entries = standard_entries("windows", "webview")
                windows_entries[library] = b"bundled"
                windows_archive, _ = self.make_zip(
                    "vistora-1.9.0-windows-x86_64.zip",
                    entries=windows_entries,
                    channel="webview",
                    platform="windows",
                )
                windows_errors = self.verify(
                    windows_archive, channel="webview", platform="windows"
                )
                self.assertTrue(
                    any("bundled library" in error for error in windows_errors),
                    windows_errors,
                )

    def test_bundled_library_in_subdirectory_fails(self):
        for channel in ("webview", "native"):
            with self.subTest(channel=channel):
                entries = standard_entries(channel=channel)
                entries["nested/libmpv.so.2"] = b"bundled"
                archive, _ = self.make_tar(
                    f"vistora-{channel}-1.9.0-linux-x86_64.tar.gz",
                    entries=entries,
                    channel=channel,
                )
                errors = self.verify(archive, channel=channel)
                self.assertTrue(
                    any("bundled library" in error for error in errors),
                    errors,
                )

    def test_macos_native_bundle_layout_failures(self):
        cases = (
            (
                "missing-binary",
                lambda entries: entries.pop(MACOS_APP_BINARY),
                MACOS_APP_BINARY,
            ),
            (
                "missing-info-plist",
                lambda entries: entries.pop(MACOS_INFO_PLIST),
                "Info.plist",
            ),
            (
                "missing-libmpv",
                lambda entries: entries.pop(
                    f"{MACOS_FRAMEWORKS_PREFIX}libmpv.dylib"
                ),
                "libmpv",
            ),
            (
                "libmpv-outside-frameworks",
                lambda entries: entries.__setitem__("libmpv.dylib", b"bundled"),
                "bundled library",
            ),
            (
                "dylib-outside-frameworks",
                lambda entries: entries.__setitem__("libextra.dylib", b"bundled"),
                "bundled library",
            ),
            (
                "non-dylib-in-frameworks",
                lambda entries: entries.__setitem__(
                    f"{MACOS_FRAMEWORKS_PREFIX}libavcodec.61.so", b"bundled"
                ),
                ".dylib",
            ),
        )
        for name, mutate, expected in cases:
            with self.subTest(name=name):
                entries = standard_entries("macos", "native")
                mutate(entries)
                archive, _ = self.make_tar(
                    "vistora-native-1.9.0-macos-aarch64.tar.gz",
                    entries=entries,
                    channel="native",
                    platform="macos",
                )
                errors = self.verify(
                    archive, channel="native", platform="macos"
                )
                self.assertTrue(
                    any(expected in error for error in errors), errors
                )

    def test_windows_native_bundle_layout_failures(self):
        cases = (
            (
                "missing-libmpv",
                lambda entries: entries.pop("mpv-2.dll"),
                "libmpv",
            ),
            (
                "libmpv-in-subdirectory",
                lambda entries: entries.__setitem__(
                    "nested/mpv-2.dll", b"bundled"
                ),
                "archive root",
            ),
            (
                "non-dll-library",
                lambda entries: entries.__setitem__(
                    "libmpv.so.2", b"bundled"
                ),
                ".dll",
            ),
        )
        for name, mutate, expected in cases:
            with self.subTest(name=name):
                entries = standard_entries("windows", "native")
                mutate(entries)
                archive, _ = self.make_zip(
                    "vistora-native-1.9.0-windows-x86_64.zip",
                    entries=entries,
                    channel="native",
                    platform="windows",
                )
                errors = self.verify(
                    archive, channel="native", platform="windows"
                )
                self.assertTrue(
                    any(expected in error for error in errors), errors
                )

    def test_path_traversal_and_absolute_members_fail(self):
        cases = (
            ("vistora-1.9.0-linux-x86_64.tar.gz", "../evil.txt"),
            ("vistora-1.9.0-linux-x86_64.tar.gz", "vistora-1.9.0-linux-x86_64/../evil.txt"),
            ("vistora-1.9.0-linux-x86_64.tar.gz", "/tmp/evil.txt"),
        )
        for name, raw_name in cases:
            with self.subTest(raw_name=raw_name):
                archive, _ = self.make_tar(
                    name, raw_members=[(raw_name, b"bad")]
                )
                errors = self.verify(archive)
                self.assertTrue(len(errors) > 0, errors)

    def test_member_outside_top_level_directory_fails(self):
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz",
            raw_members=[("other-directory/file.txt", b"bad")],
        )
        errors = self.verify(archive)
        self.assertTrue(
            any("top-level directory" in error for error in errors), errors
        )

    def test_symlink_member_fails(self):
        archive = self.root / "vistora-1.9.0-linux-x86_64.tar.gz"
        stem = VERIFIER.archive_stem(archive)
        write_tar(
            archive,
            stem,
            standard_entries(),
            symlinks=[(f"{stem}/vistora-link", "vistora")],
        )
        errors = self.verify(archive)
        self.assertTrue(any("symlink" in error for error in errors), errors)

    def test_symlink_member_in_zip_fails(self):
        path = self.root / "vistora-1.9.0-windows-x86_64.zip"
        stem = VERIFIER.archive_stem(path)
        write_zip(
            path,
            stem,
            standard_entries("windows", "webview"),
            symlinks=["vistora-link"],
        )
        errors = self.verify(path, platform="windows")
        self.assertTrue(any("symlink" in error for error in errors), errors)

    def test_webview_ldd_with_libmpv_fails(self):
        archive, _ = self.make_tar("vistora-1.9.0-linux-x86_64.tar.gz")
        ldd = self.write_ldd("ldd-webview-libmpv.txt", LIBMPV_LDD)
        errors = self.verify(archive, ldd=ldd)
        self.assertTrue(any("libmpv" in error for error in errors), errors)

    def test_webview_ldd_clean_passes(self):
        archive, _ = self.make_tar("vistora-1.9.0-linux-x86_64.tar.gz")
        ldd = self.write_ldd("ldd-webview-clean.txt", CLEAN_LDD)
        self.assertEqual(self.verify(archive, ldd=ldd), [])

    def test_native_ldd_clean_passes(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz", channel="native"
        )
        ldd = self.write_ldd("ldd-native-clean.txt", CLEAN_LDD)
        self.assertEqual(self.verify(archive, channel="native", ldd=ldd), [])

    def test_native_ldd_with_libmpv_fails(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz", channel="native"
        )
        ldd = self.write_ldd("ldd-native-libmpv.txt", LIBMPV_LDD)
        errors = self.verify(archive, channel="native", ldd=ldd)
        self.assertTrue(
            any("libmpv" in error and "native" in error for error in errors),
            errors,
        )

    def test_ldd_parser_handles_arrows_paths_and_not_found(self):
        self.assertEqual(VERIFIER.parse_ldd_libmpv_lines(CLEAN_LDD), [])
        self.assertEqual(
            len(VERIFIER.parse_ldd_libmpv_lines(MISSING_LIBMPV_LDD)), 1
        )
        self.assertEqual(len(VERIFIER.parse_ldd_libmpv_lines(LIBMPV_LDD)), 1)
        path_only = "/usr/lib/libmpv.so.2\n"
        self.assertEqual(len(VERIFIER.parse_ldd_libmpv_lines(path_only)), 1)
        windows_line = "mpv-2.dll => C:\\Windows\\mpv-2.dll\n"
        self.assertEqual(len(VERIFIER.parse_ldd_libmpv_lines(windows_line)), 1)
        unrelated = "libmpv-dev.pc\n"
        self.assertEqual(VERIFIER.parse_ldd_libmpv_lines(unrelated), [])

    def test_is_libmpv_library_name_platform_forms(self):
        for name in (
            "libmpv",
            "libmpv.so.2",
            "/usr/lib/libmpv.so.1",
            "libmpv.dylib",
            "libmpv.2.dylib",
            "libmpv.dll",
            "libmpv-2.dll",
            "mpv-2.dll",
            "MPV-2.DLL",
            "C:\\vistora\\mpv-2.dll",
        ):
            with self.subTest(name=name):
                self.assertTrue(VERIFIER.is_libmpv_library_name(name))
        for name in (
            "libmpv-dev.pc",
            "mpv-2.dll.bak",
            "vistora.exe",
            "libmpv.txt",
            "",
        ):
            with self.subTest(name=name):
                self.assertFalse(VERIFIER.is_libmpv_library_name(name))

    def test_notices_missing_markers_fail(self):
        entries = standard_entries()
        entries["THIRD_PARTY_NOTICES.md"] = b"only libmpv mention\n"
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
        )
        errors = self.verify(archive)
        joined = "\n".join(errors)
        for marker in ("GPL", "LGPL", "hls.js", "Apache"):
            self.assertIn(marker, joined, errors)

    def test_license_without_mit_text_fails(self):
        entries = standard_entries()
        entries["LICENSE"] = b"All rights reserved.\n"
        archive, _ = self.make_tar(
            "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
        )
        errors = self.verify(archive)
        self.assertTrue(any("MIT" in error for error in errors), errors)

    def test_missing_license_text_members_fail(self):
        for member in CANONICAL_LICENSE_PATHS:
            with self.subTest(member=member):
                entries = standard_entries()
                del entries[member]
                archive, _ = self.make_tar(
                    "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
                )
                errors = self.verify(archive)
                self.assertTrue(any(member in error for error in errors), errors)

    def test_license_text_members_missing_markers_fail(self):
        cases = (
            (
                "licenses/Apache-2.0.txt",
                b"",
                ("Apache License", "Version 2.0, January 2004"),
            ),
            (
                "licenses/Fraunces-OFL.txt",
                b"SIL Open Font License\n",
                ("Fraunces",),
            ),
            (
                "licenses/Manrope-OFL.txt",
                b"SIL Open Font License\n",
                ("Manrope",),
            ),
            (
                "licenses/hls.js-LICENSE.txt",
                b"Apache License\n",
                ("Dailymotion",),
            ),
        )
        for member, data, missing_markers in cases:
            with self.subTest(member=member):
                entries = standard_entries()
                entries[member] = data
                archive, _ = self.make_tar(
                    "vistora-1.9.0-linux-x86_64.tar.gz", entries=entries
                )
                errors = self.verify(archive)
                joined = "\n".join(errors)
                self.assertIn(member, joined, errors)
                for marker in missing_markers:
                    self.assertIn(marker, joined, errors)

    def test_unreadable_or_unknown_archive_fails(self):
        missing = self.root / "missing.tar.gz"
        self.assertTrue(self.verify(missing))
        unknown = self.root / "archive.rar"
        unknown.write_bytes(b"not an archive")
        self.assertTrue(self.verify(unknown))
        corrupt = self.root / "vistora-1.9.0-linux-x86_64.zip"
        corrupt.write_bytes(b"not a zip")
        self.assertTrue(self.verify(corrupt))

    def test_main_reports_ok_and_failure(self):
        archive, _ = self.make_tar("vistora-1.9.0-linux-x86_64.tar.gz")
        stdout = io.StringIO()
        stderr = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = VERIFIER.main([str(archive), "--channel", "webview"])
        self.assertEqual(status, 0, stderr.getvalue())
        self.assertIn("OK", stdout.getvalue())
        self.assertEqual(stderr.getvalue(), "")

        ldd = self.write_ldd("ldd-bad.txt", LIBMPV_LDD)
        stdout = io.StringIO()
        stderr = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = VERIFIER.main(
                [
                    str(archive),
                    "--channel",
                    "webview",
                    "--platform",
                    "linux",
                    "--ldd-file",
                    str(ldd),
                ]
            )
        self.assertEqual(status, 1)
        self.assertIn("FAILED", stderr.getvalue())
        self.assertIn("libmpv", stderr.getvalue())

    def test_main_native_ldd_clean_ok_and_linked_fails(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz", channel="native"
        )
        clean = self.write_ldd("ldd-native-cli-clean.txt", CLEAN_LDD)
        stdout = io.StringIO()
        stderr = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = VERIFIER.main(
                [
                    str(archive),
                    "--channel",
                    "native",
                    "--platform",
                    "linux",
                    "--ldd-file",
                    str(clean),
                ]
            )
        self.assertEqual(status, 0, stderr.getvalue())
        self.assertIn("OK", stdout.getvalue())
        self.assertEqual(stderr.getvalue(), "")

        linked = self.write_ldd("ldd-native-cli-linked.txt", LIBMPV_LDD)
        stdout = io.StringIO()
        stderr = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = VERIFIER.main(
                [
                    str(archive),
                    "--channel",
                    "native",
                    "--platform",
                    "linux",
                    "--ldd-file",
                    str(linked),
                ]
            )
        self.assertEqual(status, 1)
        self.assertIn("FAILED", stderr.getvalue())
        self.assertIn("libmpv", stderr.getvalue())
        self.assertIn("native", stderr.getvalue())

    def test_repo_third_party_notices_contains_markers(self):
        notices = (REPO_ROOT / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
        for marker in VERIFIER.NOTICE_MARKERS:
            self.assertIn(marker, notices)
        self.assertIn("MIT", notices)
        self.assertIn("Fraunces", notices)
        self.assertIn("Manrope", notices)
        self.assertIn("hls.js", notices)
        self.assertIn(GENERATOR.BEGIN_MARKER, notices)
        self.assertIn(GENERATOR.END_MARKER, notices)

    def test_repo_license_files_exist_with_expected_markers(self):
        expected = {
            "licenses/Apache-2.0.txt": (
                "Apache License",
                "Version 2.0, January 2004",
            ),
            "licenses/Fraunces-OFL.txt": (
                "SIL Open Font License",
                "Fraunces",
                "The Fraunces Project Authors",
            ),
            "licenses/Manrope-OFL.txt": (
                "SIL Open Font License",
                "Manrope",
                "The Manrope Project Authors",
            ),
            "crates/playr-vistora/assets/vendor/hls/LICENSE": (
                "Dailymotion",
                "Apache",
            ),
        }
        for relative, markers in expected.items():
            path = REPO_ROOT / relative
            with self.subTest(path=relative):
                self.assertTrue(path.is_file(), relative)
                text = path.read_text(encoding="utf-8")
                for marker in markers:
                    self.assertIn(marker, text, relative)


class MacosRuntimeStagerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_parse_otool_dependencies_and_rpaths(self):
        output = (
            "/opt/homebrew/lib/libmpv.dylib:\n"
            "\t@loader_path/libavcodec.61.dylib "
            "(compatibility version 61.0.0, current version 61.3.100)\n"
            "\t/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit "
            "(compatibility version 45.0.0, current version 2487.0.0)\n"
        )
        self.assertEqual(
            MACOS_STAGER.parse_dependencies(output),
            [
                "@loader_path/libavcodec.61.dylib",
                "/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit",
            ],
        )
        rpaths = (
            "Load command 4\n"
            "          cmd LC_RPATH\n"
            "      cmdsize 32\n"
            "         path @loader_path/../lib (offset 12)\n"
        )
        self.assertEqual(
            MACOS_STAGER.parse_rpaths(rpaths), ["@loader_path/../lib"]
        )

    def test_resolve_loader_and_rpath_dependencies(self):
        lib_dir = self.root / "lib"
        owner_dir = self.root / "bin"
        lib_dir.mkdir()
        owner_dir.mkdir()
        owner = owner_dir / "libmpv.dylib"
        dependency = lib_dir / "libavcodec.61.dylib"
        owner.write_bytes(b"owner")
        dependency.write_bytes(b"dep")
        self.assertEqual(
            MACOS_STAGER.resolve_dependency(
                "@loader_path/../lib/libavcodec.61.dylib", owner, ()
            ),
            dependency.resolve(),
        )
        self.assertEqual(
            MACOS_STAGER.resolve_dependency(
                "@rpath/libavcodec.61.dylib",
                owner,
                ("@loader_path/../lib",),
            ),
            dependency.resolve(),
        )
        self.assertTrue(
            MACOS_STAGER.is_system_dependency(
                "/System/Library/Frameworks/AppKit.framework/AppKit"
            )
        )
        with self.assertRaises(MACOS_STAGER.StageError):
            MACOS_STAGER.resolve_dependency(
                "@rpath/missing.dylib", owner, ("@loader_path/../lib",)
            )

    def test_stage_runtime_copies_closure_and_rewrites_install_names(self):
        source_dir = self.root / "brew" / "lib"
        source_dir.mkdir(parents=True)
        libmpv = source_dir / "libmpv.dylib"
        codec = source_dir / "libavcodec.61.dylib"
        libmpv.write_bytes(b"mpv")
        codec.write_bytes(b"codec")
        out_dir = self.root / "staged"
        calls: list[list[str]] = []

        def fake_run(command: list[str]) -> str:
            calls.append(list(command))
            if command[:2] == ["otool", "-L"]:
                if command[2] == str(libmpv):
                    return (
                        "libmpv:\n"
                        f"\t{codec} (compatibility version 61.0.0, current version 61.3.0)\n"
                        "\t/System/Library/Frameworks/AppKit.framework/AppKit "
                        "(compatibility version 45.0.0, current version 2487.0.0)\n"
                    )
                return "codec:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n"
            if command[:2] == ["otool", "-l"]:
                return ""
            if command[0] == "install_name_tool":
                return ""
            raise AssertionError(command)

        original_run = MACOS_STAGER._run
        MACOS_STAGER._run = fake_run
        try:
            staged = MACOS_STAGER.stage_runtime(libmpv, out_dir)
        finally:
            MACOS_STAGER._run = original_run
        self.assertEqual(
            [path.name for path in staged],
            ["libavcodec.61.dylib", "libmpv.dylib"],
        )
        self.assertEqual((out_dir / "libmpv.dylib").read_bytes(), b"mpv")
        self.assertEqual(
            (out_dir / "libavcodec.61.dylib").read_bytes(), b"codec"
        )
        rewrites = [
            call
            for call in calls
            if call[0] == "install_name_tool" and call[1] == "-change"
        ]
        self.assertEqual(len(rewrites), 1)
        self.assertEqual(rewrites[0][2], str(codec))
        self.assertEqual(rewrites[0][3], "@loader_path/libavcodec.61.dylib")


class PackageVistoraTests(unittest.TestCase):
    VERSION_ENV_KEYS = ("INPUT_VERSION", "GITHUB_REF_TYPE", "GITHUB_REF_NAME")

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def write_file(
        self, project: Path, relative: str, content: bytes | str
    ) -> Path:
        path = project / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, str):
            content = content.encode("utf-8")
        path.write_bytes(content)
        return path

    def make_project(
        self, name: str, *, cargo_version: str | None = "1.9.0"
    ) -> Path:
        project = self.root / name
        project.mkdir(parents=True)
        self.write_file(project, "LICENSE", MIT_LICENSE)
        self.write_file(project, "THIRD_PARTY_NOTICES.md", VALID_NOTICES)
        license_sources = {
            "licenses/Apache-2.0.txt": REPO_ROOT
            / "licenses"
            / "Apache-2.0.txt",
            "licenses/Fraunces-OFL.txt": REPO_ROOT
            / "licenses"
            / "Fraunces-OFL.txt",
            "licenses/Manrope-OFL.txt": REPO_ROOT
            / "licenses"
            / "Manrope-OFL.txt",
            "crates/playr-vistora/assets/vendor/hls/LICENSE": REPO_ROOT
            / "crates"
            / "playr-vistora"
            / "assets"
            / "vendor"
            / "hls"
            / "LICENSE",
        }
        for relative, source in license_sources.items():
            self.write_file(
                project, relative, source.read_text(encoding="utf-8")
            )
        for relative, content in (
            ("packaging/vistora.desktop", "[Desktop Entry]\n"),
            ("packaging/vistora.metainfo.xml", "<component/>\n"),
            ("packaging/playr.svg", "<svg/>\n"),
        ):
            self.write_file(project, relative, content)
        if cargo_version is not None:
            self.write_file(
                project,
                "Cargo.toml",
                f'[workspace.package]\nversion = "{cargo_version}"\n',
            )
        return project

    def make_binary(
        self,
        project: Path,
        platform: str = "linux",
        payload: bytes = b"fake binary\n",
    ) -> Path:
        name = "vistora.exe" if platform == "windows" else "vistora"
        path = self.write_file(project, f"target/release/{name}", payload)
        path.chmod(0o755)
        return path

    def run_version(
        self, project: Path, env: dict[str, str]
    ) -> subprocess.CompletedProcess[str]:
        run_env = {
            key: value
            for key, value in os.environ.items()
            if key not in self.VERSION_ENV_KEYS
        }
        run_env.update(env)
        return subprocess.run(
            [
                sys.executable,
                str(PACKAGER_PATH),
                "version",
                "--project-root",
                str(project),
            ],
            cwd=REPO_ROOT,
            env=run_env,
            capture_output=True,
            text=True,
        )

    def run_archive(
        self,
        project: Path,
        out_dir: Path,
        *,
        platform: str = "linux",
        channel: str = "webview",
        version: str = "1.9.0",
        binary: Path | None = None,
        runtime_libs: tuple[Path, ...] = (),
    ) -> tuple[int, str, str]:
        if binary is None:
            binary = self.make_binary(project, platform)
        argv = [
            "archive",
            "--platform",
            platform,
            "--channel",
            channel,
            "--version",
            version,
            "--binary",
            str(binary),
            "--out-dir",
            str(out_dir),
            "--project-root",
            str(project),
        ]
        for runtime_lib in runtime_libs:
            argv.extend(["--runtime-lib", str(runtime_lib)])
        stdout = io.StringIO()
        stderr = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = PACKAGER.main(argv)
        return status, stdout.getvalue(), stderr.getvalue()

    def make_runtime_lib(
        self, project: Path, relative_dir: str, name: str
    ) -> Path:
        return self.write_file(
            project,
            f"{relative_dir}/{name}",
            f"fake runtime library {name}\n",
        )

    def fixture_entries(
        self,
        project: Path,
        platform: str,
        *,
        channel: str = "webview",
        runtime_libs: tuple[Path, ...] = (),
        loader: bytes | None = None,
    ) -> dict[str, bytes]:
        source_map = {
            "LICENSE": "LICENSE",
            "THIRD_PARTY_NOTICES.md": "THIRD_PARTY_NOTICES.md",
            "licenses/Apache-2.0.txt": "licenses/Apache-2.0.txt",
            "licenses/Fraunces-OFL.txt": "licenses/Fraunces-OFL.txt",
            "licenses/Manrope-OFL.txt": "licenses/Manrope-OFL.txt",
            "licenses/hls.js-LICENSE.txt": (
                "crates/playr-vistora/assets/vendor/hls/LICENSE"
            ),
        }
        docs = {
            member: (project / relative).read_bytes()
            for member, relative in source_map.items()
        }
        if channel == "native" and platform == "macos":
            entries = {
                MACOS_APP_BINARY: (
                    project / "target/release/vistora"
                ).read_bytes(),
                MACOS_INFO_PLIST: expected_info_plist(),
            }
            for runtime_lib in runtime_libs:
                entries[f"{MACOS_FRAMEWORKS_PREFIX}{runtime_lib.name}"] = (
                    runtime_lib.read_bytes()
                )
            entries.update(docs)
            return entries
        if channel == "native" and platform == "windows":
            entries = {
                "vistora.exe": (
                    project / "target/release/vistora.exe"
                ).read_bytes(),
            }
            for runtime_lib in runtime_libs:
                entries[runtime_lib.name] = runtime_lib.read_bytes()
            if loader is not None:
                entries["WebView2Loader.dll"] = loader
            entries.update(docs)
            return entries
        binary_name = "vistora.exe" if platform == "windows" else "vistora"
        entries = {
            binary_name: (
                project / "target/release" / binary_name
            ).read_bytes(),
        }
        entries.update(docs)
        if platform == "linux":
            for member, relative in (
                ("vistora.desktop", "packaging/vistora.desktop"),
                ("vistora.metainfo.xml", "packaging/vistora.metainfo.xml"),
                ("playr.svg", "packaging/playr.svg"),
            ):
                entries[member] = (project / relative).read_bytes()
        if platform == "windows" and loader is not None:
            entries["WebView2Loader.dll"] = loader
        return entries

    def assert_archive_contents(
        self,
        archive: Path,
        platform: str,
        entries: dict[str, bytes],
        channel: str = "webview",
    ) -> None:
        stem = VERIFIER.archive_stem(archive)
        expected_names = [f"{stem}/{relative}" for relative in entries]

        def expected_mode(relative: str) -> int:
            if channel == "native" and platform == "macos":
                if relative == MACOS_APP_BINARY or relative.startswith(
                    MACOS_FRAMEWORKS_PREFIX
                ):
                    return 0o755
                return 0o644
            if channel == "native" and platform == "windows":
                if relative == "vistora.exe" or relative.lower().endswith(".dll"):
                    return 0o755
                return 0o644
            return (
                0o755
                if relative in ("vistora", "vistora.exe")
                else 0o644
            )

        if platform == "windows":
            with zipfile.ZipFile(archive) as handle:
                infos = handle.infolist()
                self.assertEqual(
                    [info.filename for info in infos], expected_names
                )
                for info in infos:
                    self.assertFalse(info.is_dir(), info.filename)
                    mode = info.external_attr >> 16
                    self.assertTrue(stat.S_ISREG(mode), info.filename)
                    relative = info.filename.removeprefix(f"{stem}/")
                    self.assertEqual(
                        stat.S_IMODE(mode),
                        expected_mode(relative),
                        info.filename,
                    )
                    self.assertEqual(
                        handle.read(info), entries[relative], info.filename
                    )
            return
        with tarfile.open(archive, "r:gz") as handle:
            members = handle.getmembers()
            self.assertEqual([member.name for member in members], expected_names)
            for member in members:
                self.assertTrue(member.isreg(), member.name)
                self.assertFalse(member.isdir(), member.name)
                self.assertFalse(
                    member.issym() or member.islnk(), member.name
                )
                relative = member.name.removeprefix(f"{stem}/")
                self.assertEqual(
                    member.mode, expected_mode(relative), member.name
                )
                extracted = handle.extractfile(member)
                self.assertIsNotNone(extracted, member.name)
                assert extracted is not None
                self.assertEqual(
                    extracted.read(), entries[relative], member.name
                )

    def test_version_derivation(self):
        project = self.make_project("versions")
        cases = (
            (
                "input",
                {
                    "INPUT_VERSION": "v2.3.4",
                    "GITHUB_REF_TYPE": "tag",
                    "GITHUB_REF_NAME": "v9.9.9",
                },
                "2.3.4",
            ),
            (
                "tag",
                {"GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": "v3.4.5"},
                "3.4.5",
            ),
            (
                "branch-ignored",
                {
                    "GITHUB_REF_TYPE": "branch",
                    "GITHUB_REF_NAME": "v7.0.0",
                },
                "1.9.0",
            ),
            ("fallback-empty", {}, "1.9.0"),
            (
                "fallback-invalid-input",
                {"INPUT_VERSION": "bad version/1"},
                "1.9.0",
            ),
            (
                "fallback-invalid-tag",
                {
                    "GITHUB_REF_TYPE": "tag",
                    "GITHUB_REF_NAME": "v1.0/extra",
                },
                "1.9.0",
            ),
        )
        for name, env, expected in cases:
            with self.subTest(name=name):
                completed = self.run_version(project, env)
                self.assertEqual(completed.returncode, 0, completed.stderr)
                self.assertEqual(completed.stdout, expected + "\n")
                self.assertEqual(completed.stderr, "")
        commented = self.make_project("version-commented", cargo_version=None)
        self.write_file(
            commented,
            "Cargo.toml",
            '[package]\nversion = "4.5.6"\nversion = "9.9.9"\n',
        )
        completed = self.run_version(commented, {})
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stdout, "4.5.6\n")

    def test_version_fails_when_fallback_is_missing_or_empty(self):
        missing = self.make_project("version-missing", cargo_version=None)
        empty = self.make_project("version-empty", cargo_version="")
        for name, project in (("missing", missing), ("empty", empty)):
            with self.subTest(name=name):
                completed = self.run_version(project, {})
                self.assertNotEqual(completed.returncode, 0)
                self.assertEqual(completed.stdout, "")
                self.assertIn(
                    "failed to derive a safe version label",
                    completed.stderr,
                )

    def test_archives_pass_verifier_with_exact_members_modes_and_sidecars(self):
        cases = (
            ("linux", "webview", "vistora-1.9.0-linux-x86_64.tar.gz", ()),
            (
                "macos",
                "webview",
                "vistora-1.9.0-macos-aarch64.tar.gz",
                (),
            ),
            (
                "windows",
                "webview",
                "vistora-1.9.0-windows-x86_64.zip",
                (),
            ),
            (
                "linux",
                "native",
                "vistora-native-1.9.0-linux-x86_64.tar.gz",
                (),
            ),
            (
                "macos",
                "native",
                "vistora-native-1.9.0-macos-aarch64.tar.gz",
                ("libmpv.dylib", "libavcodec.61.dylib"),
            ),
            (
                "windows",
                "native",
                "vistora-native-1.9.0-windows-x86_64.zip",
                ("mpv-2.dll", "avcodec-61.dll"),
            ),
        )
        for platform, channel, filename, runtime_names in cases:
            with self.subTest(platform=platform, channel=channel):
                project = self.make_project(f"archive-{platform}-{channel}")
                out_dir = self.root / f"out-{platform}-{channel}"
                binary = self.make_binary(project, platform)
                runtime_libs = tuple(
                    self.make_runtime_lib(project, "runtime", name)
                    for name in runtime_names
                )
                status, stdout, stderr = self.run_archive(
                    project,
                    out_dir,
                    platform=platform,
                    channel=channel,
                    binary=binary,
                    runtime_libs=runtime_libs,
                )
                self.assertEqual(status, 0, stderr)
                self.assertEqual(stderr, "")
                if platform == "windows":
                    self.assertIn(
                        "WebView2Loader.dll not emitted beside", stdout
                    )
                    self.assertIn("MSVC links WebView2LoaderStatic", stdout)
                else:
                    self.assertEqual(stdout, "")
                archive = out_dir / filename
                sidecar = out_dir / f"{filename}.sha256"
                self.assertEqual(
                    {path.name for path in out_dir.iterdir()},
                    {archive.name, sidecar.name},
                )
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                self.assertEqual(
                    sidecar.read_bytes(),
                    f"{digest}  {filename}\n".encode("utf-8"),
                )
                self.assertEqual(
                    VERIFIER.verify_archive(archive, channel, platform), []
                )
                self.assert_archive_contents(
                    archive,
                    platform,
                    self.fixture_entries(
                        project,
                        platform,
                        channel=channel,
                        runtime_libs=runtime_libs,
                    ),
                    channel=channel,
                )

    def test_macos_native_archive_layout_and_info_plist(self):
        project = self.make_project("macos-native-layout")
        out_dir = self.root / "out-macos-native-layout"
        binary = self.make_binary(project, "macos")
        runtime_names = (
            "libmpv.dylib",
            "libavcodec.61.dylib",
            "libavformat.61.dylib",
        )
        runtime_libs = tuple(
            self.make_runtime_lib(project, "runtime", name)
            for name in runtime_names
        )
        status, stdout, stderr = self.run_archive(
            project,
            out_dir,
            platform="macos",
            channel="native",
            binary=binary,
            runtime_libs=runtime_libs,
        )
        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        archive = out_dir / "vistora-native-1.9.0-macos-aarch64.tar.gz"
        self.assertEqual(
            VERIFIER.verify_archive(archive, "native", "macos"), []
        )
        stem = VERIFIER.archive_stem(archive)
        expected_members = [
            f"{stem}/{MACOS_APP_BINARY}",
            f"{stem}/{MACOS_INFO_PLIST}",
            *(
                f"{stem}/{MACOS_FRAMEWORKS_PREFIX}{name}"
                for name in runtime_names
            ),
            f"{stem}/LICENSE",
            f"{stem}/THIRD_PARTY_NOTICES.md",
            f"{stem}/licenses/Apache-2.0.txt",
            f"{stem}/licenses/Fraunces-OFL.txt",
            f"{stem}/licenses/Manrope-OFL.txt",
            f"{stem}/licenses/hls.js-LICENSE.txt",
        ]
        with tarfile.open(archive, "r:gz") as handle:
            members = handle.getmembers()
            self.assertEqual([member.name for member in members], expected_members)
            by_name = {member.name: member for member in members}
            self.assertEqual(
                by_name[f"{stem}/{MACOS_APP_BINARY}"].mode, 0o755
            )
            self.assertEqual(
                by_name[f"{stem}/{MACOS_INFO_PLIST}"].mode, 0o644
            )
            for name in runtime_names:
                self.assertEqual(
                    by_name[f"{stem}/{MACOS_FRAMEWORKS_PREFIX}{name}"].mode,
                    0o755,
                )
            for relative in (
                "LICENSE",
                "THIRD_PARTY_NOTICES.md",
                "licenses/Apache-2.0.txt",
                "licenses/Fraunces-OFL.txt",
                "licenses/Manrope-OFL.txt",
                "licenses/hls.js-LICENSE.txt",
            ):
                self.assertEqual(by_name[f"{stem}/{relative}"].mode, 0o644)
            info_member = by_name[f"{stem}/{MACOS_INFO_PLIST}"]
            info_handle = handle.extractfile(info_member)
            self.assertIsNotNone(info_handle)
            assert info_handle is not None
            info_bytes = info_handle.read()
        info_text = info_bytes.decode("utf-8")
        self.assertTrue(info_text.startswith("<?xml"))
        for marker in (
            "CFBundleExecutable",
            "CFBundleIdentifier",
            "CFBundleName",
            "CFBundlePackageType",
            "CFBundleShortVersionString",
            "com.playr.vistora",
            "VISTORA",
            "APPL",
        ):
            self.assertIn(marker, info_text)
        self.assertEqual(
            plistlib.loads(info_bytes),
            {
                "CFBundleExecutable": "vistora",
                "CFBundleIdentifier": "com.playr.vistora",
                "CFBundleName": "VISTORA",
                "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": "1.9.0",
            },
        )

    def test_windows_native_runtime_dll_layout(self):
        project = self.make_project("windows-native-layout")
        out_dir = self.root / "out-windows-native-layout"
        binary = self.make_binary(project, "windows")
        runtime_names = ("mpv-2.dll", "avcodec-61.dll", "swscale-7.dll")
        runtime_libs = tuple(
            self.make_runtime_lib(project, "runtime", name)
            for name in runtime_names
        )
        status, stdout, stderr = self.run_archive(
            project,
            out_dir,
            platform="windows",
            channel="native",
            binary=binary,
            runtime_libs=runtime_libs,
        )
        self.assertEqual(status, 0, stderr)
        self.assertIn("WebView2Loader.dll not emitted beside", stdout)
        self.assertEqual(stderr, "")
        archive = out_dir / "vistora-native-1.9.0-windows-x86_64.zip"
        self.assertEqual(
            VERIFIER.verify_archive(archive, "native", "windows"), []
        )
        stem = VERIFIER.archive_stem(archive)
        with zipfile.ZipFile(archive) as handle:
            infos = handle.infolist()
            self.assertEqual(
                [info.filename for info in infos],
                [
                    f"{stem}/vistora.exe",
                    *(f"{stem}/{name}" for name in runtime_names),
                    f"{stem}/LICENSE",
                    f"{stem}/THIRD_PARTY_NOTICES.md",
                    f"{stem}/licenses/Apache-2.0.txt",
                    f"{stem}/licenses/Fraunces-OFL.txt",
                    f"{stem}/licenses/Manrope-OFL.txt",
                    f"{stem}/licenses/hls.js-LICENSE.txt",
                ],
            )
            for info in infos:
                relative = info.filename.removeprefix(f"{stem}/")
                mode = stat.S_IMODE(info.external_attr >> 16)
                expected_mode = (
                    0o755
                    if relative == "vistora.exe"
                    or relative.lower().endswith(".dll")
                    else 0o644
                )
                self.assertEqual(mode, expected_mode, info.filename)

    def test_windows_native_includes_webview2_loader_after_runtime_libs(self):
        project = self.make_project("win-native-loader")
        out_dir = self.root / "out-win-native-loader"
        binary = self.make_binary(project, "windows")
        loader_payload = b"fake WebView2Loader.dll\n"
        loader_path = binary.parent / "WebView2Loader.dll"
        loader_path.write_bytes(loader_payload)
        runtime_libs = (
            self.make_runtime_lib(project, "runtime", "mpv-2.dll"),
            self.make_runtime_lib(project, "runtime", "avcodec-61.dll"),
        )
        status, stdout, stderr = self.run_archive(
            project,
            out_dir,
            platform="windows",
            channel="native",
            binary=binary,
            runtime_libs=runtime_libs,
        )
        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        archive = out_dir / "vistora-native-1.9.0-windows-x86_64.zip"
        self.assertEqual(
            VERIFIER.verify_archive(archive, "native", "windows"), []
        )
        self.assert_archive_contents(
            archive,
            "windows",
            self.fixture_entries(
                project,
                "windows",
                channel="native",
                runtime_libs=runtime_libs,
                loader=loader_payload,
            ),
            channel="native",
        )

    def test_native_runtime_lib_validation_fails_without_artifacts(self):
        cases = (
            (
                "macos-missing-libmpv",
                "macos",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(
                        project, "runtime", "libavcodec.61.dylib"
                    ),
                ),
                "libmpv",
            ),
            (
                "windows-missing-libmpv",
                "windows",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "avcodec-61.dll"),
                ),
                "libmpv",
            ),
            (
                "macos-wrong-extension",
                "macos",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "libmpv.so.2"),
                ),
                ".dylib",
            ),
            (
                "windows-wrong-extension",
                "windows",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "mpv-2.so"),
                ),
                ".dll",
            ),
            (
                "macos-duplicate-basename",
                "macos",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "libs-a", "libmpv.dylib"),
                    self.make_runtime_lib(project, "libs-b", "libmpv.dylib"),
                ),
                "duplicate runtime library basename",
            ),
            (
                "windows-duplicate-basename",
                "windows",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "libs-a", "mpv-2.dll"),
                    self.make_runtime_lib(project, "libs-b", "mpv-2.dll"),
                ),
                "duplicate runtime library basename",
            ),
            (
                "macos-nonexistent",
                "macos",
                "native",
                lambda project, binary: (
                    project / "runtime" / "missing.dylib",
                ),
                "not an existing regular file",
            ),
            (
                "macos-directory-runtime-lib",
                "macos",
                "native",
                lambda project, binary: (
                    project / "runtime" / "libmpv.dylib",
                ),
                "not an existing regular file",
            ),
            (
                "linux-native-runtime-lib",
                "linux",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "libmpv.so.2"),
                ),
                "linux native archive uses system libmpv",
            ),
            (
                "linux-webview-runtime-lib",
                "linux",
                "webview",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "libmpv.so.2"),
                ),
                "webview archive must not bundle runtime libraries",
            ),
            (
                "macos-webview-runtime-lib",
                "macos",
                "webview",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "libmpv.dylib"),
                ),
                "webview archive must not bundle runtime libraries",
            ),
            (
                "windows-webview-runtime-lib",
                "windows",
                "webview",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "mpv-2.dll"),
                ),
                "webview archive must not bundle runtime libraries",
            ),
            (
                "windows-loader-collision",
                "windows",
                "native",
                lambda project, binary: (
                    self.make_runtime_lib(project, "runtime", "mpv-2.dll"),
                    self.write_file(
                        binary.parent,
                        "WebView2Loader.dll",
                        b"fake loader\n",
                    ),
                ),
                "collides with archive member",
            ),
        )
        for name, platform, channel, make_libs, expected in cases:
            with self.subTest(name=name):
                project = self.make_project(f"runtime-error-{name}")
                if name == "macos-directory-runtime-lib":
                    (
                        project / "runtime" / "libmpv.dylib"
                    ).mkdir(parents=True)
                binary = self.make_binary(project, platform)
                runtime_libs = tuple(make_libs(project, binary))
                out_dir = self.root / f"out-runtime-error-{name}"
                status, stdout, stderr = self.run_archive(
                    project,
                    out_dir,
                    platform=platform,
                    channel=channel,
                    binary=binary,
                    runtime_libs=runtime_libs,
                )
                self.assertNotEqual(status, 0)
                self.assertEqual(stdout, "")
                self.assertIn(expected, stderr)
                self.assertFalse(out_dir.exists())

    def test_failed_archive_write_leaves_no_artifacts(self):
        project = self.make_project("write-failure")
        binary = self.make_binary(project)
        out_dir = self.root / "out-write-failure"
        original = PACKAGER._write_archive

        def fail_write(*args, **kwargs):
            del args, kwargs
            raise OSError("simulated write failure")

        PACKAGER._write_archive = fail_write
        try:
            status, stdout, stderr = self.run_archive(
                project, out_dir, binary=binary
            )
        finally:
            PACKAGER._write_archive = original
        self.assertNotEqual(status, 0)
        self.assertEqual(stdout, "")
        self.assertIn("simulated write failure", stderr)
        self.assertEqual(list(out_dir.iterdir()), [])

    def test_windows_webview2_loader_included_when_present(self):
        project_missing = self.make_project("win-no-loader")
        binary_missing = self.make_binary(project_missing, "windows")
        out_missing = self.root / "out-win-no-loader"
        status, stdout, stderr = self.run_archive(
            project_missing,
            out_missing,
            platform="windows",
            binary=binary_missing,
        )
        self.assertEqual(status, 0, stderr)
        self.assertIn("WebView2Loader.dll not emitted beside", stdout)
        archive_missing = (
            out_missing / "vistora-1.9.0-windows-x86_64.zip"
        )
        with zipfile.ZipFile(archive_missing) as handle:
            self.assertNotIn(
                "vistora-1.9.0-windows-x86_64/WebView2Loader.dll",
                handle.namelist(),
            )
        self.assertEqual(
            VERIFIER.verify_archive(archive_missing, "webview", "windows"),
            [],
        )

        project_present = self.make_project("win-loader")
        binary_present = self.make_binary(project_present, "windows")
        loader_payload = b"fake WebView2Loader.dll\n"
        loader_path = binary_present.parent / "WebView2Loader.dll"
        loader_path.write_bytes(loader_payload)
        out_present = self.root / "out-win-loader"
        status, stdout, stderr = self.run_archive(
            project_present,
            out_present,
            platform="windows",
            binary=binary_present,
        )
        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        archive_present = (
            out_present / "vistora-1.9.0-windows-x86_64.zip"
        )
        self.assertEqual(
            VERIFIER.verify_archive(archive_present, "webview", "windows"),
            [],
        )
        entries = self.fixture_entries(
            project_present, "windows", loader=loader_payload
        )
        self.assert_archive_contents(archive_present, "windows", entries)

    def test_invalid_options_fail_without_artifacts(self):
        project = self.make_project("invalid-options")
        binary = self.make_binary(project)
        cases = (
            (
                "platform",
                {"platform": "freebsd", "channel": "webview"},
                "unknown platform",
            ),
            (
                "channel",
                {"platform": "linux", "channel": "beta"},
                "unknown channel",
            ),
            (
                "version",
                {
                    "platform": "linux",
                    "channel": "webview",
                    "version": "../bad",
                },
                "invalid version",
            ),
        )
        for name, overrides, error in cases:
            with self.subTest(name=name):
                out_dir = self.root / f"out-invalid-{name}"
                options = {
                    "platform": "linux",
                    "channel": "webview",
                    "version": "1.9.0",
                    "binary": binary,
                }
                options.update(overrides)
                status, stdout, stderr = self.run_archive(
                    project, out_dir, **options
                )
                self.assertNotEqual(status, 0)
                self.assertEqual(stdout, "")
                self.assertIn(error, stderr)
                self.assertFalse(out_dir.exists())

    def test_missing_required_sources_fail_without_artifacts(self):
        missing_sources = (
            "LICENSE",
            "THIRD_PARTY_NOTICES.md",
            "licenses/Apache-2.0.txt",
            "licenses/Fraunces-OFL.txt",
            "licenses/Manrope-OFL.txt",
            "crates/playr-vistora/assets/vendor/hls/LICENSE",
            "packaging/vistora.desktop",
            "packaging/vistora.metainfo.xml",
            "packaging/playr.svg",
        )
        for index, missing in enumerate(missing_sources):
            with self.subTest(missing=missing):
                project = self.make_project(f"missing-{index}")
                binary = self.make_binary(project)
                (project / missing).unlink()
                out_dir = self.root / f"out-missing-{index}"
                status, stdout, stderr = self.run_archive(
                    project, out_dir, binary=binary
                )
                self.assertNotEqual(status, 0)
                self.assertEqual(stdout, "")
                self.assertIn(str(project / missing), stderr)
                self.assertFalse(out_dir.exists())
        project = self.make_project("missing-binary")
        binary = self.make_binary(project)
        binary.unlink()
        out_dir = self.root / "out-missing-binary"
        status, stdout, stderr = self.run_archive(
            project, out_dir, binary=binary
        )
        self.assertNotEqual(status, 0)
        self.assertEqual(stdout, "")
        self.assertIn(str(binary), stderr)
        self.assertFalse(out_dir.exists())


class RootPackageContentsTests(unittest.TestCase):
    def test_root_package_excludes_non_crate_material(self):
        completed = subprocess.run(
            [
                "cargo",
                "package",
                "--list",
                "--locked",
                "--allow-dirty",
                "--manifest-path",
                str(REPO_ROOT / "Cargo.toml"),
            ],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        # --allow-dirty only bypasses the clean-worktree gate; the listed
        # files still reflect the manifest include rules.
        members = set(completed.stdout.splitlines())
        required = {
            "Cargo.toml",
            "Cargo.lock",
            "src/lib.rs",
            "src/main.rs",
            "tests/cli.rs",
            "tests/snapshots/cli__help_output.snap",
            "README.md",
            "LICENSE",
            "THIRD_PARTY_NOTICES.md",
            "licenses/Apache-2.0.txt",
            "licenses/Fraunces-OFL.txt",
            "licenses/Manrope-OFL.txt",
        }
        self.assertTrue(required <= members, sorted(required - members))
        for prefix in (
            "docs/",
            "tasks/",
            "reference/",
            "scripts/",
            "packaging/",
            "skills/",
            "crates/",
            ".github/",
            ".agents/",
        ):
            with self.subTest(excluded=prefix):
                self.assertFalse(
                    any(member.startswith(prefix) for member in members),
                    prefix,
                )
        for name in (
            "AGENTS.md",
            "DESIGN.md",
            "deny.toml",
            "rustfmt.toml",
            "size-budget.toml",
            "CHANGELOG.md",
        ):
            with self.subTest(excluded=name):
                self.assertNotIn(name, members)
        allowed_generated = {
            ".cargo_vcs_info.json",
            "Cargo.lock",
            "Cargo.toml",
            "Cargo.toml.orig",
            "LICENSE",
            "README.md",
            "THIRD_PARTY_NOTICES.md",
        }
        unexpected = sorted(
            member
            for member in members
            if member not in allowed_generated
            and not member.startswith(("src/", "tests/", "licenses/"))
        )
        self.assertEqual(unexpected, [])


class ThirdPartyNoticesGeneratorTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_render_sorts_excludes_workspace_and_escapes_cells(self):
        block = GENERATOR.render_generated_block(synthetic_metadata())
        self.assertTrue(block.startswith(GENERATOR.BEGIN_MARKER + "\n"))
        self.assertTrue(block.endswith("\n" + GENERATOR.END_MARKER))
        rows = [
            line
            for line in block.splitlines()
            if line.startswith("| ")
            and not line.startswith("| Crate ")
            and not line.startswith("| --- ")
        ]
        self.assertEqual(
            rows,
            [
                "| alpha | 1.0.0 | MIT |",
                "| alpha | 1.2.0 | Apache-2.0 |",
                "| pipe | 0.1.0 | MIT \\| Apache-2.0 |",
                "| zeta | 2.0.0 | MIT OR Apache-2.0 |",
            ],
        )
        self.assertNotIn("| playr |", block)

    def test_missing_license_renders_unknown_and_fails_cli(self):
        metadata = synthetic_metadata()
        metadata["packages"][0]["license"] = None
        metadata["packages"].append(
            {
                "id": "mystery",
                "name": "mystery",
                "version": "0.1.0",
                "license": None,
            }
        )
        self.assertEqual(
            GENERATOR.missing_license_packages(metadata),
            [("mystery", "0.1.0")],
        )
        block = GENERATOR.render_generated_block(metadata)
        self.assertIn("| mystery | 0.1.0 | UNKNOWN |", block)
        metadata_file = self.root / "metadata.json"
        metadata_file.write_text(json.dumps(metadata), encoding="utf-8")
        notices = self.root / "notices.md"
        notices.write_text(notices_template(), encoding="utf-8")
        stderr = io.StringIO()
        with redirect_stderr(stderr):
            status = GENERATOR.main(
                [
                    "--metadata",
                    str(metadata_file),
                    "--output",
                    str(notices),
                    "--check",
                ]
            )
        self.assertEqual(status, 1)
        self.assertIn("missing license metadata", stderr.getvalue())
        self.assertIn("mystery 0.1.0", stderr.getvalue())

    def test_marker_replacement_preserves_surrounding_text(self):
        updated = GENERATOR.render_document(
            notices_template(), synthetic_metadata()
        )
        self.assertIn("# Third-party notices\n\nHand-written intro.\n\n", updated)
        self.assertIn("\n\nHand-written tail.\n", updated)
        self.assertNotIn("stale table", updated)
        self.assertIn("| alpha | 1.0.0 | MIT |", updated)
        self.assertTrue(updated.endswith("\n"))
        self.assertEqual(
            updated, GENERATOR.render_document(updated, synthetic_metadata())
        )
        with self.assertRaises(ValueError):
            GENERATOR.replace_generated_block("no markers\n", "block")
        duplicate = (
            f"{GENERATOR.BEGIN_MARKER}\n{GENERATOR.BEGIN_MARKER}\n"
            f"{GENERATOR.END_MARKER}\n"
        )
        with self.assertRaises(ValueError):
            GENERATOR.replace_generated_block(duplicate, "block")

    def test_cli_update_backfills_missing_newline_and_detects_drift(self):
        metadata_file = self.root / "metadata.json"
        metadata_file.write_text(
            json.dumps(synthetic_metadata()), encoding="utf-8"
        )
        notices = self.root / "notices.md"
        notices.write_text(notices_template(), encoding="utf-8")
        stdout = io.StringIO()
        with redirect_stdout(stdout):
            status = GENERATOR.main(
                [
                    "--metadata",
                    str(metadata_file),
                    "--output",
                    str(notices),
                ]
            )
        self.assertEqual(status, 0, stdout.getvalue())
        written = notices.read_text(encoding="utf-8")
        self.assertTrue(written.endswith("\n"))
        self.assertIn("| zeta | 2.0.0 | MIT OR Apache-2.0 |", written)
        stdout = io.StringIO()
        with redirect_stdout(stdout):
            status = GENERATOR.main(
                [
                    "--metadata",
                    str(metadata_file),
                    "--output",
                    str(notices),
                    "--check",
                ]
            )
        self.assertEqual(status, 0, stdout.getvalue())
        notices.write_text(
            written.replace("| alpha | 1.0.0 | MIT |", "| alpha | 1.0.0 | BSD-3-Clause |"),
            encoding="utf-8",
        )
        stderr = io.StringIO()
        with redirect_stderr(stderr):
            status = GENERATOR.main(
                [
                    "--metadata",
                    str(metadata_file),
                    "--output",
                    str(notices),
                    "--check",
                ]
            )
        self.assertEqual(status, 1)
        self.assertIn("out of date", stderr.getvalue())
        notices.write_text(written.rstrip("\n"), encoding="utf-8")
        stderr = io.StringIO()
        with redirect_stderr(stderr):
            status = GENERATOR.main(
                [
                    "--metadata",
                    str(metadata_file),
                    "--output",
                    str(notices),
                    "--check",
                ]
            )
        self.assertEqual(status, 1)
        self.assertIn("out of date", stderr.getvalue())

    def test_repo_generated_notices_match_cargo_metadata(self):
        completed = subprocess.run(
            [sys.executable, str(GENERATOR_PATH), "--check"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("OK", completed.stdout)
        notices = (REPO_ROOT / "THIRD_PARTY_NOTICES.md").read_text(
            encoding="utf-8"
        )
        self.assertIn(GENERATOR.BEGIN_MARKER, notices)
        self.assertIn(GENERATOR.END_MARKER, notices)
        for crate in ("librqbit", "wgpu", "wry"):
            self.assertIn(f"| {crate} |", notices)

    def test_generated_table_covers_every_locked_non_workspace_package(self):
        lockfile = tomllib.loads(
            (REPO_ROOT / "Cargo.lock").read_text(encoding="utf-8")
        )
        locked = {
            (package["name"], package["version"])
            for package in lockfile["package"]
            if "source" in package
        }
        notices = (REPO_ROOT / "THIRD_PARTY_NOTICES.md").read_text(
            encoding="utf-8"
        )
        block = notices.split(GENERATOR.BEGIN_MARKER, 1)[1].split(
            GENERATOR.END_MARKER, 1
        )[0]
        generated = set()
        for line in block.splitlines():
            cells = [cell.strip() for cell in line.strip("|").split("|")]
            if len(cells) < 3 or cells[0] in {"Crate", "---"}:
                continue
            generated.add((cells[0], cells[1]))
        missing = sorted(locked - generated)
        self.assertEqual(
            missing,
            [],
            f"Cargo.lock packages missing from generated notices: {missing}",
        )


if __name__ == "__main__":
    unittest.main()
