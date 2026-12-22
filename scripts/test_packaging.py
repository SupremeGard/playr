#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import io
import json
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


VERIFIER = load_verifier()
GENERATOR = load_generator()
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
    binary = "vistora.exe" if platform == "windows" else "vistora"
    entries: dict[str, bytes] = {
        binary: b"fake binary\n",
        "LICENSE": MIT_LICENSE.encode("utf-8"),
        "THIRD_PARTY_NOTICES.md": VALID_NOTICES.encode("utf-8"),
    }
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

    def test_native_ldd_without_libmpv_fails(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz", channel="native"
        )
        ldd = self.write_ldd("ldd-native-clean.txt", CLEAN_LDD)
        errors = self.verify(archive, channel="native", ldd=ldd)
        self.assertTrue(any("libmpv" in error for error in errors), errors)

    def test_native_ldd_with_libmpv_passes(self):
        archive, _ = self.make_tar(
            "vistora-native-1.9.0-linux-x86_64.tar.gz", channel="native"
        )
        ldd = self.write_ldd("ldd-native-libmpv.txt", LIBMPV_LDD)
        self.assertEqual(
            self.verify(archive, channel="native", ldd=ldd), []
        )

    def test_ldd_parser_handles_arrows_paths_and_not_found(self):
        self.assertEqual(VERIFIER.parse_ldd_libmpv_lines(CLEAN_LDD), [])
        self.assertEqual(
            len(VERIFIER.parse_ldd_libmpv_lines(MISSING_LIBMPV_LDD)), 1
        )
        self.assertEqual(len(VERIFIER.parse_ldd_libmpv_lines(LIBMPV_LDD)), 1)
        path_only = "/usr/lib/libmpv.so.2\n"
        self.assertEqual(len(VERIFIER.parse_ldd_libmpv_lines(path_only)), 1)
        unrelated = "libmpv-dev.pc\n"
        self.assertEqual(VERIFIER.parse_ldd_libmpv_lines(unrelated), [])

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
