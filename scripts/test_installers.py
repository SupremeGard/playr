#!/usr/bin/env python3
from __future__ import annotations

import hashlib
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
CLI_INSTALLER = REPO_ROOT / "scripts" / "install.sh"
VLC_INSTALLER = REPO_ROOT / "packaging" / "vlc" / "install.sh"
PYTHON = str(Path(sys.executable).absolute())
SYSTEM_TOOLS = (
    "awk",
    "cat",
    "chmod",
    "cp",
    "dirname",
    "mkdir",
    "mktemp",
    "mv",
    "pwd",
    "rm",
    "tr",
)
sys.dont_write_bytecode = True

FAKE_UNAME = r"""#!/bin/sh
case "${1:-}" in
    -s) printf '%s\n' "${FAKE_UNAME_S:-Linux}" ;;
    -m) printf '%s\n' "${FAKE_UNAME_M:-x86_64}" ;;
    *) printf '%s\n' "${FAKE_UNAME_S:-Linux}" ;;
esac
"""

FAKE_CURL = r"""import os
import posixpath
import sys
from pathlib import Path
from urllib.parse import urlparse

args = sys.argv[1:]
out = None
write_format = None
urls = []
index = 0
while index < len(args):
    arg = args[index]
    if arg == "-o":
        index += 1
        out = args[index]
    elif arg == "-w":
        index += 1
        write_format = args[index]
    elif not arg.startswith("-"):
        urls.append(arg)
    index += 1

if not urls:
    sys.stderr.write("fake curl: missing URL\n")
    sys.exit(2)
url = urls[-1]
log_path = os.environ.get("FAKE_CURL_LOG")
if log_path:
    with open(log_path, "a", encoding="utf-8") as log:
        log.write(url + "\n")

if write_format is not None:
    effective = os.environ.get("FAKE_CURL_EFFECTIVE_URL", "")
    if "%{url_effective}" not in write_format or not effective:
        sys.stderr.write("fake curl: missing latest redirect fixture\n")
        sys.exit(22)
    sys.stdout.write(effective)
    sys.exit(0)

source = Path(os.environ["FAKE_CURL_ROOT"]) / posixpath.basename(
    urlparse(url).path
)
if not source.is_file():
    sys.stderr.write(f"curl: (22) fake download missing for {url}\n")
    sys.exit(22)
if out is None or out == "-":
    sys.stdout.write(source.read_text(encoding="utf-8"))
    sys.exit(0)
Path(out).write_bytes(source.read_bytes())
"""

FAKE_CHECKSUM = r"""import hashlib
import os
import sys
from pathlib import Path

log_path = os.environ.get("FAKE_CHECKSUM_LOG")
if log_path:
    with open(log_path, "a", encoding="utf-8") as log:
        log.write("__TOOL__\n")
path = Path(sys.argv[-1])
digest = hashlib.sha256(path.read_bytes()).hexdigest()
print(f"{digest}  {path}")
"""


def fake_playr(version: str) -> bytes:
    return (
        "#!/bin/sh\n"
        'if [ "${1:-}" = "--version" ]; then\n'
        f"  printf 'playr {version}\\n'\n"
        "  exit 0\n"
        "fi\n"
        "exit 1\n"
    ).encode("utf-8")


def write_python_tool(path: Path, source: str) -> None:
    path.write_text(f"#!{PYTHON}\n{source}", encoding="utf-8")
    path.chmod(0o755)


def write_shell_tool(path: Path, source: str) -> None:
    path.write_text(source, encoding="utf-8")
    path.chmod(0o755)


class Sandbox:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.home = root / "home"
        self.tmpdir = root / "tmp"
        self.bin = root / "bin"
        self.curl_root = root / "curl"
        self.curl_log = root / "curl.log"
        self.checksum_log = root / "checksum.log"
        for directory in (self.home, self.tmpdir, self.bin, self.curl_root):
            directory.mkdir(parents=True)
        for tool in SYSTEM_TOOLS:
            source = shutil.which(tool)
            if source is None:
                raise RuntimeError(f"required tool not found in PATH: {tool}")
            (self.bin / tool).symlink_to(source)
        write_shell_tool(self.bin / "uname", FAKE_UNAME)
        write_python_tool(self.bin / "curl", FAKE_CURL)
        for name in ("sha256sum", "shasum"):
            write_python_tool(
                self.bin / name, FAKE_CHECKSUM.replace("__TOOL__", name)
            )

    def remove_tool(self, name: str) -> None:
        (self.bin / name).unlink()

    def reset_logs(self) -> None:
        for path in (self.curl_log, self.checksum_log):
            if path.exists():
                path.unlink()

    def env(self, **overrides: str | None) -> dict[str, str]:
        values: dict[str, str | None] = {
            "PATH": str(self.bin),
            "HOME": str(self.home),
            "TMPDIR": str(self.tmpdir),
            "LC_ALL": "C",
            "FAKE_UNAME_S": "Linux",
            "FAKE_UNAME_M": "x86_64",
            "FAKE_CURL_ROOT": str(self.curl_root),
            "FAKE_CURL_LOG": str(self.curl_log),
            "FAKE_CHECKSUM_LOG": str(self.checksum_log),
        }
        values.update(overrides)
        return {key: value for key, value in values.items() if value is not None}

    def add_release(
        self, version: str, target: str, payload: bytes
    ) -> tuple[str, str]:
        asset = f"playr-{version}-{target}"
        (self.curl_root / asset).write_bytes(payload)
        digest = hashlib.sha256(payload).hexdigest()
        (self.curl_root / f"{asset}.sha256").write_text(
            f"{digest}  {asset}\n", encoding="utf-8"
        )
        return asset, digest

    def curl_requests(self) -> list[str]:
        if not self.curl_log.exists():
            return []
        return self.curl_log.read_text(encoding="utf-8").splitlines()

    def checksum_tools_used(self) -> list[str]:
        if not self.checksum_log.exists():
            return []
        return self.checksum_log.read_text(encoding="utf-8").splitlines()


class InstallerTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.addCleanup(self.tempdir.cleanup)
        self.root = Path(self.tempdir.name)
        self.sandbox = Sandbox(self.root)

    def run_script(
        self, script: Path, env: dict[str, str], *args: str
    ) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["/bin/sh", str(script), *args],
            cwd=self.root,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )


class CliInstallerTests(InstallerTestCase):
    def setUp(self) -> None:
        super().setUp()
        self.install_dir = self.root / "install"
        self.base_url = "https://example.invalid/playr/releases"
        self.target = "x86_64-unknown-linux-musl"

    def cli_env(self, **overrides: str | None) -> dict[str, str]:
        values: dict[str, str | None] = {
            "PLAYR_INSTALL_BASE_URL": self.base_url,
            "PLAYR_INSTALL_DIR": str(self.install_dir),
            "PLAYR_VERSION": "v1.2.3",
        }
        values.update(overrides)
        return self.sandbox.env(**values)

    def run_cli(
        self, **overrides: str | None
    ) -> subprocess.CompletedProcess[str]:
        return self.run_script(CLI_INSTALLER, self.cli_env(**overrides))

    def add_default_release(
        self, version: str = "1.2.3"
    ) -> tuple[str, bytes, str]:
        payload = fake_playr(version)
        asset, digest = self.sandbox.add_release(
            version, self.target, payload
        )
        return asset, payload, digest

    def test_pinned_version_installs_verified_executable_without_temp_files(
        self,
    ):
        asset, payload, digest = self.add_default_release()
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stderr, "")
        asset_url = f"{self.base_url}/download/v1.2.3/{asset}"
        self.assertEqual(
            self.sandbox.curl_requests(),
            [asset_url, f"{asset_url}.sha256"],
        )
        installed = self.install_dir / "playr"
        self.assertTrue(installed.is_file())
        self.assertEqual(installed.read_bytes(), payload)
        self.assertTrue(
            stat.S_IMODE(installed.stat().st_mode) & stat.S_IXUSR
        )
        self.assertIn(f"Downloading {asset} (v1.2.3)", completed.stdout)
        self.assertIn(f"Checksum verified: {digest}", completed.stdout)
        self.assertIn(f"Installed playr to {installed}", completed.stdout)
        self.assertIn("playr 1.2.3", completed.stdout)
        self.assertEqual(list(self.install_dir.iterdir()), [installed])
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])

    def test_latest_release_resolves_redirect_tag(self):
        asset, payload, _ = self.add_default_release("2.4.0")
        effective = (
            "https://github.com/SupremeGard/playr/releases/tag/v2.4.0"
        )
        completed = self.run_cli(
            PLAYR_VERSION=None,
            FAKE_CURL_EFFECTIVE_URL=effective,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        asset_url = f"{self.base_url}/download/v2.4.0/{asset}"
        self.assertEqual(
            self.sandbox.curl_requests(),
            [f"{self.base_url}/latest", asset_url, f"{asset_url}.sha256"],
        )
        installed = self.install_dir / "playr"
        self.assertEqual(installed.read_bytes(), payload)
        self.assertIn("playr 2.4.0", completed.stdout)
        self.assertEqual(list(self.install_dir.iterdir()), [installed])
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])

    def test_checksum_mismatch_refuses_install_and_leaves_no_binary(self):
        asset, _, digest = self.add_default_release()
        wrong = ("0" if digest[0] != "0" else "1") + digest[1:]
        (self.sandbox.curl_root / f"{asset}.sha256").write_text(
            f"{wrong}  {asset}\n", encoding="utf-8"
        )
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 1)
        self.assertIn("checksum mismatch", completed.stderr)
        self.assertIn(
            "refusing to install; nothing was installed.", completed.stderr
        )
        self.assertNotIn("Checksum verified", completed.stdout)
        self.assertFalse(self.install_dir.exists())
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])

    def test_missing_checksum_sidecar_fails(self):
        asset, _, _ = self.add_default_release()
        checksum_url = (
            f"{self.base_url}/download/v1.2.3/{asset}.sha256"
        )
        (self.sandbox.curl_root / f"{asset}.sha256").unlink()
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 1)
        self.assertIn(
            f"download failed: {checksum_url}", completed.stderr
        )
        self.assertIn(
            "refusing to install an unverified binary.", completed.stderr
        )
        self.assertFalse(self.install_dir.exists())
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])

    def test_malformed_checksum_sidecar_fails(self):
        asset, _, _ = self.add_default_release()
        (self.sandbox.curl_root / f"{asset}.sha256").write_text(
            "   \n", encoding="utf-8"
        )
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 1)
        self.assertIn(
            "checksum sidecar is empty or malformed", completed.stderr
        )
        self.assertIn(
            "refusing to install an unverified binary.", completed.stderr
        )
        self.assertFalse(self.install_dir.exists())
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])

    def test_unsupported_platform_fails_clearly(self):
        for os_name, arch in (
            ("Linux", "riscv64"),
            ("Darwin", "x86_64"),
            ("FreeBSD", "amd64"),
        ):
            with self.subTest(os=os_name, arch=arch):
                self.sandbox.reset_logs()
                completed = self.run_cli(
                    FAKE_UNAME_S=os_name, FAKE_UNAME_M=arch
                )
                self.assertEqual(completed.returncode, 1)
                self.assertIn(
                    f"unsupported platform: OS='{os_name}' arch='{arch}'",
                    completed.stderr,
                )
                self.assertIn(
                    "supported: Linux x86_64/aarch64 (musl) and "
                    "macOS arm64 (aarch64-apple-darwin).",
                    completed.stderr,
                )
                self.assertEqual(self.sandbox.curl_requests(), [])
                self.assertFalse(self.install_dir.exists())

    def test_windows_msys_and_cygwin_are_refused(self):
        for os_name in (
            "MINGW64_NT-10.0",
            "MSYS_NT-10.0",
            "CYGWIN_NT-10.0",
        ):
            with self.subTest(os=os_name):
                self.sandbox.reset_logs()
                completed = self.run_cli(
                    FAKE_UNAME_S=os_name, FAKE_UNAME_M="x86_64"
                )
                self.assertEqual(completed.returncode, 1)
                self.assertIn(
                    "does not support Windows/MSYS/Cygwin", completed.stderr
                )
                self.assertIn(
                    f"(detected OS: {os_name})", completed.stderr
                )
                self.assertIn(
                    "x86_64-pc-windows-msvc .exe asset", completed.stderr
                )
                self.assertEqual(self.sandbox.curl_requests(), [])
                self.assertFalse(self.install_dir.exists())

    def test_missing_curl_fails_clearly(self):
        self.sandbox.remove_tool("curl")
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 1)
        self.assertIn(
            "curl is required but was not found in PATH.", completed.stderr
        )
        self.assertIn("download playr manually from:", completed.stderr)
        self.assertFalse(self.install_dir.exists())

    def test_shasum_fallback_when_sha256sum_is_absent(self):
        self.sandbox.remove_tool("sha256sum")
        _, payload, digest = self.add_default_release()
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn(f"Checksum verified: {digest}", completed.stdout)
        self.assertEqual(self.sandbox.checksum_tools_used(), ["shasum"])
        installed = self.install_dir / "playr"
        self.assertEqual(installed.read_bytes(), payload)

    def test_missing_checksum_tools_fails_clearly(self):
        self.sandbox.remove_tool("sha256sum")
        self.sandbox.remove_tool("shasum")
        self.add_default_release()
        completed = self.run_cli()
        self.assertEqual(completed.returncode, 1)
        self.assertIn(
            "neither sha256sum nor shasum was found in PATH",
            completed.stderr,
        )
        self.assertIn(
            "refusing to install an unverified binary.", completed.stderr
        )
        self.assertFalse(self.install_dir.exists())
        self.assertEqual(list(self.sandbox.tmpdir.iterdir()), [])


class VlcInstallerTests(InstallerTestCase):
    def setUp(self) -> None:
        super().setUp()
        self.source_dir = self.root / "sources"
        self.source_dir.mkdir()
        self.source = self.write_source(
            "playr.lua", b"-- fixture playr.lua\n"
        )
        self.dest = self.root / "vlc" / "extensions"

    def write_source(
        self, name: str, content: bytes, mode: int = 0o644
    ) -> Path:
        path = self.source_dir / name
        path.write_bytes(content)
        path.chmod(mode)
        return path

    def vlc_env(self, **overrides: str | None) -> dict[str, str]:
        values: dict[str, str | None] = {
            "VLC_LUA_EXT_DIR": str(self.dest),
            "PLAYR_LUA_SRC": str(self.source),
        }
        values.update(overrides)
        return self.sandbox.env(**values)

    def run_vlc(
        self, *args: str, **overrides: str | None
    ) -> subprocess.CompletedProcess[str]:
        return self.run_script(
            VLC_INSTALLER, self.vlc_env(**overrides), *args
        )

    def test_install_creates_destination_and_copies_with_mode_644(self):
        source = self.write_source(
            "custom.lua", b"-- custom lua\n", mode=0o755
        )
        completed = self.run_vlc(
            str(source), VLC_LUA_EXT_DIR=str(self.dest)
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stderr, "")
        target = self.dest / "playr.lua"
        self.assertTrue(target.is_file())
        self.assertEqual(target.read_bytes(), b"-- custom lua\n")
        self.assertEqual(stat.S_IMODE(target.stat().st_mode), 0o644)
        self.assertIn(f"Installed: {target}", completed.stdout)
        self.assertIn("Restart VLC", completed.stdout)
        self.assertEqual(list(self.dest.iterdir()), [target])

    def test_dry_run_changes_nothing(self):
        completed = self.run_vlc("--dry-run")
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stderr, "")
        self.assertFalse(self.dest.exists())
        target = self.dest / "playr.lua"
        self.assertIn(
            "Dry run: would run the following commands (changing nothing):",
            completed.stdout,
        )
        self.assertIn(f"  mkdir -p {self.dest}\n", completed.stdout)
        self.assertIn(f"  cp {self.source} {target}\n", completed.stdout)
        self.assertIn(f"  chmod 644 {target}\n", completed.stdout)
        self.assertIn(f"Source:      {self.source}\n", completed.stdout)
        self.assertIn(f"Destination: {target}\n", completed.stdout)

        existing = self.root / "existing"
        existing.mkdir()
        stale = existing / "playr.lua"
        stale.write_bytes(b"stale\n")
        completed = self.run_vlc(
            "--dry-run", VLC_LUA_EXT_DIR=str(existing)
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(stale.read_bytes(), b"stale\n")
        self.assertEqual(list(existing.iterdir()), [stale])

    def test_missing_source_fails(self):
        missing = self.root / "missing.lua"
        completed = self.run_vlc(str(missing))
        self.assertEqual(completed.returncode, 1)
        self.assertIn(f"playr.lua not found: {missing}", completed.stderr)
        self.assertIn(
            "Expected the single-file VLC extension there.", completed.stderr
        )
        self.assertFalse(self.dest.exists())

    def test_unknown_option_fails(self):
        completed = self.run_vlc("--unknown")
        self.assertEqual(completed.returncode, 1)
        self.assertIn("unknown option: --unknown", completed.stderr)
        self.assertIn(
            "Usage: install.sh [--dry-run] [SOURCE]", completed.stderr
        )
        self.assertFalse(self.dest.exists())

    def test_extra_argument_fails(self):
        completed = self.run_vlc(str(self.source), "extra.lua")
        self.assertEqual(completed.returncode, 1)
        self.assertIn(
            "unexpected extra argument: extra.lua", completed.stderr
        )
        self.assertIn(
            "Usage: install.sh [--dry-run] [SOURCE]", completed.stderr
        )
        self.assertFalse(self.dest.exists())

    def test_help_exits_zero(self):
        for flag in ("-h", "--help"):
            with self.subTest(flag=flag):
                completed = self.run_vlc(flag)
                self.assertEqual(completed.returncode, 0)
                self.assertEqual(completed.stderr, "")
                self.assertIn(
                    "Usage: install.sh [--dry-run] [SOURCE]",
                    completed.stdout,
                )
                self.assertIn("--dry-run", completed.stdout)
                self.assertIn("-h, --help", completed.stdout)
                self.assertFalse(self.dest.exists())

    def test_positional_source_and_vlc_destination_take_precedence(self):
        positional = self.write_source(
            "positional.lua", b"-- positional\n"
        )
        env_source = self.write_source("env.lua", b"-- env\n")
        explicit_dest = self.root / "explicit"
        xdg = self.root / "xdg"
        completed = self.run_vlc(
            str(positional),
            PLAYR_LUA_SRC=str(env_source),
            VLC_LUA_EXT_DIR=str(explicit_dest),
            XDG_DATA_HOME=str(xdg),
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        target = explicit_dest / "playr.lua"
        self.assertEqual(target.read_bytes(), b"-- positional\n")
        self.assertFalse((xdg / "vlc").exists())

    def test_env_source_and_xdg_destination_take_precedence_over_home(self):
        env_source = self.write_source("env.lua", b"-- env source\n")
        xdg = self.root / "xdg"
        completed = self.run_vlc(
            PLAYR_LUA_SRC=str(env_source),
            VLC_LUA_EXT_DIR=None,
            XDG_DATA_HOME=str(xdg),
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        target = xdg / "vlc" / "lua" / "extensions" / "playr.lua"
        self.assertEqual(target.read_bytes(), b"-- env source\n")
        self.assertFalse((self.sandbox.home / ".local").exists())

    def test_home_destination_fallback_on_linux(self):
        env_source = self.write_source(
            "env.lua", b"-- home fallback\n"
        )
        completed = self.run_vlc(
            PLAYR_LUA_SRC=str(env_source),
            VLC_LUA_EXT_DIR=None,
            XDG_DATA_HOME=None,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        target = (
            self.sandbox.home
            / ".local"
            / "share"
            / "vlc"
            / "lua"
            / "extensions"
            / "playr.lua"
        )
        self.assertEqual(target.read_bytes(), b"-- home fallback\n")


if __name__ == "__main__":
    unittest.main()
