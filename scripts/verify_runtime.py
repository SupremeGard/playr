#!/usr/bin/env python3
"""Safe automated runtime verification probes for the playr CLI.

Every probe runs with a temporary HOME/XDG environment and locally generated
fixtures; user configuration, history, media, profiles, and network services
are never touched. The only network use is a loopback-only HTTP server for
the download probe. Missing tools or fixtures are reported as BLOCKED with
the reason and manual follow-up steps; no result is fabricated.
Python 3.11+ standard library only.
"""

from __future__ import annotations

import argparse
import functools
import hashlib
import http.server
import json
import os
import platform
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
from pathlib import Path

sys.dont_write_bytecode = True

SCHEMA_VERSION = 1
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_TIMEOUT = 20.0
DOWNLOAD_TIMEOUT = 45.0
FIXTURE_NAME = "Probe Film (2026).mp4"
FOURK_NAME = "FourK Film (2026).mp4"
SUBTITLE_NAME = "Probe Film (2026).srt"


def utc_now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def display_path(path: Path) -> str:
    try:
        return str(path.resolve().relative_to(REPO_ROOT))
    except ValueError:
        return path.name


def find_binary(explicit: str | None, env_name: str, candidates, names) -> Path | None:
    if explicit:
        path = Path(explicit).expanduser()
        return path if path.is_file() else None
    env_value = os.environ.get(env_name)
    if env_value:
        path = Path(env_value).expanduser()
        if path.is_file():
            return path
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    for name in names:
        found = shutil.which(name)
        if found:
            return Path(found)
    return None


def find_tool(explicit: str | None, env_name: str | None, names) -> Path | None:
    if explicit:
        path = Path(explicit).expanduser()
        return path if path.is_file() else None
    if env_name and os.environ.get(env_name):
        path = Path(os.environ[env_name]).expanduser()
        if path.is_file():
            return path
    for name in names:
        found = shutil.which(name)
        if found:
            return Path(found)
    return None


def isolated_env(root: Path, extra: dict[str, str] | None = None) -> dict[str, str]:
    home = root / "home"
    state = root / "state"
    data = root / "data"
    cache = root / "cache"
    config = root / "config"
    runtime = root / "runtime"
    tmp = root / "tmp"
    for directory in (home, state, data, cache, config, runtime, tmp):
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith("PLAYR_")}
    env.update(
        {
            "HOME": str(home),
            "XDG_STATE_HOME": str(state),
            "XDG_DATA_HOME": str(data),
            "XDG_CACHE_HOME": str(cache),
            "XDG_CONFIG_HOME": str(config),
            "XDG_RUNTIME_DIR": str(runtime),
            "TMPDIR": str(tmp),
            "TEMP": str(tmp),
            "TMP": str(tmp),
            "PLAYR_NO_AUTO_DOWNLOAD": "1",
        }
    )
    if sys.platform == "win32":
        env["USERPROFILE"] = str(home)
        env["APPDATA"] = str(config)
        env["LOCALAPPDATA"] = str(data)
    for key in ("TMDB_API_KEY", "PLAYR_TMDB_API_KEY"):
        env.pop(key, None)
    if extra:
        env.update(extra)
    return env


def scrub(text: str, root: Path, extra_replacements=None) -> str:
    replacements = [
        (str(root), "<TMP>"),
        (str(REPO_ROOT), "<REPO>"),
    ]
    if extra_replacements:
        replacements.extend(extra_replacements)
    result = text
    for needle, replacement in replacements:
        result = result.replace(needle, replacement)
    return result


def command_text(cmd, root: Path) -> str:
    parts = []
    for part in cmd:
        text = str(part)
        text = scrub(text, root)
        if any(ch.isspace() for ch in text) or not text:
            parts.append(shlex.quote(text))
        else:
            parts.append(text)
    return " ".join(parts)


def terminate_process_group(proc: subprocess.Popen, grace: float = 2.0) -> None:
    if proc.poll() is not None:
        return
    if sys.platform == "win32":
        try:
            proc.terminate()
            proc.wait(timeout=grace)
            return
        except (subprocess.TimeoutExpired, OSError):
            try:
                subprocess.run(
                    ["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                    capture_output=True,
                    timeout=5.0,
                    check=False,
                )
            except (OSError, subprocess.TimeoutExpired):
                proc.kill()
            return
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except OSError:
        proc.terminate()
    try:
        proc.wait(timeout=grace)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            proc.kill()
        try:
            proc.wait(timeout=2.0)
        except subprocess.TimeoutExpired:
            pass


def run_bounded(cmd, env: dict[str, str], timeout: float, cwd=None) -> dict:
    start = time.perf_counter()
    kwargs = {}
    if sys.platform == "win32":
        kwargs["creationflags"] = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    else:
        kwargs["start_new_session"] = True
    try:
        proc = subprocess.Popen(
            [str(part) for part in cmd],
            env=env,
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            **kwargs,
        )
    except OSError as exc:
        return {
            "exit_code": None,
            "timed_out": False,
            "stdout": "",
            "stderr": "",
            "error": str(exc),
            "duration_ms": 0.0,
        }
    timed_out = False
    try:
        stdout_bytes, stderr_bytes = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        timed_out = True
        terminate_process_group(proc)
        try:
            stdout_bytes, stderr_bytes = proc.communicate(timeout=3.0)
        except subprocess.TimeoutExpired:
            stdout_bytes, stderr_bytes = b"", b""
    duration = (time.perf_counter() - start) * 1000.0
    return {
        "exit_code": proc.returncode,
        "timed_out": timed_out,
        "stdout": (stdout_bytes or b"").decode("utf-8", errors="replace"),
        "stderr": (stderr_bytes or b"").decode("utf-8", errors="replace"),
        "error": "",
        "duration_ms": round(duration, 1),
    }


def probe(name: str, status: str, method: str, **fields) -> dict:
    entry = {"name": name, "status": status, "method": method}
    entry.update(fields)
    return entry


def blocked(name: str, method: str, reason: str) -> dict:
    return probe(name, "BLOCKED", method, reason=reason)


def clipped(text: str, limit: int = 500) -> str:
    text = text.strip()
    return text if len(text) <= limit else text[:limit] + "..."


def failed_record(name: str, method: str, root: Path, cmd, result: dict, expect: str) -> dict:
    output = clipped(
        scrub((result.get("stderr") or "") + "\n" + (result.get("stdout") or ""), root)
    )
    if result.get("error"):
        reason = f"spawn failed: {result['error']}"
    elif result.get("timed_out"):
        reason = f"timed out; expected {expect}; output={output!r}"
    else:
        reason = f"exit {result.get('exit_code')}; expected {expect}; output={output!r}"
    return probe(
        name,
        "FAIL",
        method,
        reason=reason,
        command=command_text(cmd, root),
        exit_code=result.get("exit_code"),
        duration_ms=result.get("duration_ms"),
    )


def pass_record(name: str, method: str, root: Path, cmd, result: dict, **fields) -> dict:
    return probe(
        name,
        "PASS",
        method,
        command=command_text(cmd, root),
        exit_code=result.get("exit_code"),
        duration_ms=result.get("duration_ms"),
        **fields,
    )


def simple_probe(
    name: str,
    method: str,
    cmd,
    root: Path,
    env: dict[str, str],
    timeout: float,
    check,
    expect: str,
):
    result = run_bounded(cmd, env, timeout)
    ok, detail = check(result)
    if ok:
        return pass_record(name, method, root, cmd, result, detail=detail)
    return failed_record(name, method, root, cmd, result, expect)


def generate_fixtures(ffmpeg: Path, ffprobe: Path | None, fixture_dir: Path, root: Path, env: dict[str, str]) -> dict:
    method = (
        "Generate short synthetic H.264/AAC fixtures with ffmpeg (testsrc2 + sine), "
        "write a sidecar SRT, and probe dimensions with ffprobe when available."
    )
    fixture = fixture_dir / FIXTURE_NAME
    fourk = fixture_dir / FOURK_NAME
    subtitle = fixture_dir / SUBTITLE_NAME
    fixture_dir.mkdir(parents=True, exist_ok=True)
    commands = []
    for target, duration, size in ((fixture, 2, "640x360"), (fourk, 1, "3840x2160")):
        cmd = [
            str(ffmpeg),
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            f"testsrc2=size={size}:rate=30:duration={duration}",
            "-f",
            "lavfi",
            "-i",
            f"sine=frequency=440:duration={duration}",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "32",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
            "-shortest",
            "-movflags",
            "+faststart",
            str(target),
        ]
        commands.append(command_text(cmd, root))
        result = run_bounded(cmd, env, 30.0)
        if result["exit_code"] != 0 or result["timed_out"]:
            return failed_record("fixture-generation", method, root, cmd, result, "ffmpeg exit 0")
        if not target.is_file() or target.stat().st_size == 0:
            return probe(
                "fixture-generation",
                "FAIL",
                method,
                reason=f"{target.name} was not created or is empty",
                commands=commands,
            )
    subtitle.write_text(
        "1\n00:00:00,200 --> 00:00:01,800\nVistora subtitle probe\n",
        encoding="utf-8",
    )
    details = {
        "fixture_bytes": fixture.stat().st_size,
        "fourk_bytes": fourk.stat().st_size,
        "subtitle": True,
        "commands": commands,
    }
    probe_note = "ffprobe unavailable; dimensions not probe-verified"
    if ffprobe is not None:
        checked = {}
        for label, path, expected_w, expected_h in (
            ("fixture", fixture, 640, 360),
            ("fourk", fourk, 3840, 2160),
        ):
            cmd = [
                str(ffprobe),
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name,width,height",
                "-of",
                "json",
                str(path),
            ]
            result = run_bounded(cmd, env, 10.0)
            if result["exit_code"] != 0 or result["timed_out"]:
                return failed_record("fixture-generation", method, root, cmd, result, "ffprobe exit 0")
            try:
                stream = json.loads(result["stdout"] or "{}").get("streams", [])[0]
            except (ValueError, IndexError):
                return probe(
                    "fixture-generation",
                    "FAIL",
                    method,
                    reason=f"ffprobe returned no video stream for {label}",
                    commands=commands,
                )
            if stream.get("width") != expected_w or stream.get("height") != expected_h:
                return probe(
                    "fixture-generation",
                    "FAIL",
                    method,
                    reason=(
                        f"{label} dimensions {stream.get('width')}x{stream.get('height')} "
                        f"do not match {expected_w}x{expected_h}"
                    ),
                    commands=commands,
                )
            checked[label] = {
                "codec": stream.get("codec_name"),
                "width": stream.get("width"),
                "height": stream.get("height"),
            }
        details["ffprobe"] = checked
        probe_note = "fixtures generated and ffprobe dimensions match"
    return probe(
        "fixture-generation",
        "PASS",
        method,
        commands=details["commands"],
        detail=probe_note,
        fixture_bytes=details["fixture_bytes"],
        fourk_bytes=details["fourk_bytes"],
        ffprobe=details.get("ffprobe"),
    )


def cli_basic_probes(playr: Path, root: Path) -> list[dict]:
    results = []
    env = isolated_env(root / "basic")

    def help_check(result):
        text = result["stdout"]
        has_usage = "Usage: playr" in text
        has_gate = "PLAYR_MODERATION_ADMIN=1" in text
        return has_usage and has_gate, f"usage={has_usage} allow_adult_gate={has_gate}"

    results.append(
        simple_probe(
            "cli-help",
            "Run `playr --help` and check the usage line and documented --allow-adult gate.",
            [str(playr), "--help"],
            root,
            env,
            DEFAULT_TIMEOUT,
            help_check,
            "exit 0 with usage and PLAYR_MODERATION_ADMIN=1 help text",
        )
    )

    def version_check(result):
        text = result["stdout"].strip()
        return bool(re.match(r"^playr \d+\.\d+", text)), text

    results.append(
        simple_probe(
            "cli-version",
            "Run `playr --version` in an isolated environment.",
            [str(playr), "--version"],
            root,
            env,
            DEFAULT_TIMEOUT,
            version_check,
            "exit 0 with playr version",
        )
    )

    def doctor_check(result):
        try:
            data = json.loads(result["stdout"])
        except ValueError as exc:
            return False, f"invalid JSON: {exc}"
        required = {"features", "ffmpeg", "history", "player", "playr_version", "vpn", "ytdlp"}
        missing = sorted(required - set(data))
        if missing:
            return False, f"missing keys {missing}"
        history_path = data.get("history", {}).get("path", "")
        isolated = str((root / "basic" / "state" / "playr") / "history.json")
        return history_path == isolated, f"history_path_isolated={history_path == isolated}"

    results.append(
        simple_probe(
            "cli-doctor-json",
            "Run `playr doctor --json` with isolated HOME/XDG and parse the JSON report.",
            [str(playr), "doctor", "--json"],
            root,
            env,
            DEFAULT_TIMEOUT,
            doctor_check,
            "exit 0 and valid JSON with required keys and an isolated history path",
        )
    )

    def history_check(result):
        try:
            data = json.loads(result["stdout"])
        except ValueError as exc:
            return False, f"invalid JSON: {exc}"
        return data.get("entries") == [], f"entries={data.get('entries')!r}"

    results.append(
        simple_probe(
            "cli-history-empty",
            "Run `playr history --json` with isolated state and verify an empty list.",
            [str(playr), "history", "--json"],
            root,
            env,
            DEFAULT_TIMEOUT,
            history_check,
            "exit 0 and empty entries",
        )
    )

    def error_check(expected_message):
        def check(result):
            combined = result["stdout"] + result["stderr"]
            ok = (
                result["exit_code"] == 2
                and not result["timed_out"]
                and expected_message in combined
            )
            return ok, f"exit={result['exit_code']} message_present={expected_message in combined}"

        return check

    results.append(
        simple_probe(
            "cli-continue-empty",
            "Run `playr --continue` with isolated empty state; expect the documented usage error.",
            [str(playr), "--continue"],
            root,
            env,
            DEFAULT_TIMEOUT,
            error_check("no watched episode to continue from"),
            "exit 2 with the no-watched-episode message",
        )
    )
    results.append(
        simple_probe(
            "cli-next-empty",
            "Run `playr --next` with isolated empty state; expect the documented usage error.",
            [str(playr), "--next"],
            root,
            env,
            DEFAULT_TIMEOUT,
            error_check("no watched episode to continue from"),
            "exit 2 with the no-watched-episode message",
        )
    )
    magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"

    def magnet_check(result):
        combined = result["stdout"] + result["stderr"]
        ok = (
            result["exit_code"] == 2
            and not result["timed_out"]
            and "VPN is not connected" in combined
        )
        return ok, f"exit={result['exit_code']} vpn_refusal={'VPN is not connected' in combined}"

    results.append(
        simple_probe(
            "cli-torrent-vpn-gate",
            "Run a synthetic magnet with a missing --vpn-iface; verify the fail-closed VPN refusal before any transfer.",
            [str(playr), "--vpn-iface", "verify-no-such-vpn0", magnet],
            root,
            env,
            DEFAULT_TIMEOUT,
            magnet_check,
            "exit 2 with the VPN-not-connected refusal",
        )
    )
    return results


def fixture_cli_probes(
    playr: Path,
    fixture: Path,
    fixture_dir: Path,
    mpv: Path | None,
    root: Path,
) -> list[dict]:
    results = []
    env = isolated_env(root / "fixture")

    def print_url_check(result):
        output = result["stdout"].strip()
        ok = result["exit_code"] == 0 and output == str(fixture)
        return ok, "direct path printed" if ok else f"stdout={output!r}"

    results.append(
        simple_probe(
            "cli-local-print-url",
            "Run `playr --no-ytdlp --print-url <fixture>`; expect the local path on stdout without a player.",
            [str(playr), "--no-ytdlp", "--print-url", str(fixture)],
            root,
            env,
            DEFAULT_TIMEOUT,
            print_url_check,
            "exit 0 and the fixture path on stdout",
        )
    )

    def serve_check(result):
        lines = result["stdout"].strip().splitlines()
        ok = (
            result["exit_code"] == 0
            and len(lines) == 2
            and lines[0] == str(fixture)
            and re.fullmatch(r"PID \d+", lines[1]) is not None
        )
        return ok, f"lines={len(lines)} pid_line={len(lines) == 2 and lines[1].startswith('PID ')}"

    results.append(
        simple_probe(
            "cli-serve-direct",
            "Run `playr --no-ytdlp --serve <fixture>`; direct targets print the path and PID and exit.",
            [str(playr), "--no-ytdlp", "--serve", str(fixture)],
            root,
            env,
            DEFAULT_TIMEOUT,
            serve_check,
            "exit 0 with path and PID line",
        )
    )
    dry_dest = root / "dry-destination"

    def dry_download_check(result):
        ok = (
            result["exit_code"] == 0
            and "yt-dlp" in result["stdout"]
            and not dry_dest.exists()
        )
        return ok, f"dest_created={dry_dest.exists()}"

    results.append(
        simple_probe(
            "cli-download-dry-run",
            "Run `playr --dry-run --download --to <absent-dir> https://example.com/video.mp4`; expect the yt-dlp plan and no destination.",
            [
                str(playr),
                "--dry-run",
                "--download",
                "--to",
                str(dry_dest),
                "https://example.com/video.mp4",
            ],
            root,
            env,
            DEFAULT_TIMEOUT,
            dry_download_check,
            "exit 0 with a yt-dlp command and no destination created",
        )
    )
    if fixture.is_file():
        if any(ch.isspace() for ch in sys.executable):
            results.append(
                blocked(
                    "cli-local-playback-handoff",
                    "Run playr on the local fixture with a Python stub player and verify the fixture path reaches the player.",
                    f"Python executable path contains whitespace, which playr --player splits on: {sys.executable!r}",
                )
            )
        else:
            stub = fixture_dir / "verify_player.py"
            stub.write_text(
                "import json, os, sys\n"
                "log = os.environ.get('PLAYR_VERIFY_PLAYER_LOG')\n"
                "if log:\n"
                "    with open(log, 'w', encoding='utf-8') as handle:\n"
                "        json.dump(sys.argv[1:], handle)\n",
                encoding="utf-8",
            )
            log_path = root / "player-args.json"
            player_env = isolated_env(
                root / "handoff",
                extra={"PLAYR_VERIFY_PLAYER_LOG": str(log_path)},
            )
            spec = f"{sys.executable} {stub}"

            def handoff_check(result):
                if result["exit_code"] != 0 or not log_path.is_file():
                    return False, f"exit={result['exit_code']} log_exists={log_path.is_file()}"
                try:
                    args = json.loads(log_path.read_text(encoding="utf-8"))
                except ValueError as exc:
                    return False, f"invalid stub log: {exc}"
                ok = any(str(fixture) == str(arg) for arg in args)
                return ok, f"args_reach_fixture={ok}"

            results.append(
                simple_probe(
                    "cli-local-playback-handoff",
                    "Run `playr --no-ytdlp --player '<python> <stub>' <fixture>` with a stub player that records argv.",
                    [str(playr), "--no-ytdlp", "--player", spec, str(fixture)],
                    root,
                    player_env,
                    DEFAULT_TIMEOUT,
                    handoff_check,
                    "exit 0 and the fixture path in the player arguments",
                )
            )
        if mpv is None:
            results.append(
                blocked(
                    "cli-local-external-player",
                    "Run `playr --no-ytdlp --player 'mpv ...null outputs...' <fixture>` against the generated fixture.",
                    "mpv is not installed",
                )
            )
        elif any(ch.isspace() for ch in str(mpv)):
            results.append(
                blocked(
                    "cli-local-external-player",
                    "Run `playr --no-ytdlp --player 'mpv ...null outputs...' <fixture>` against the generated fixture.",
                    "mpv path contains whitespace, which playr --player splits on",
                )
            )
        else:
            mpv_spec = (
                f"{mpv} --no-config --really-quiet --no-terminal --vo=null --ao=null --length=1"
            )
            cmd = [str(playr), "--no-ytdlp", "--player", mpv_spec, str(fixture)]

            def external_check(result):
                ok = result["exit_code"] == 0 and not result["timed_out"]
                return ok, "external player exited 0" if ok else "external player failed"

            results.append(
                simple_probe(
                    "cli-local-external-player",
                    "Run playr local playback handoff to real mpv with null audio/video for one second.",
                    cmd,
                    root,
                    env,
                    15.0,
                    external_check,
                    "exit 0 from playr and mpv",
                )
            )
    else:
        results.append(
            blocked(
                "cli-local-playback-handoff",
                "Run local playback probes against the generated fixture.",
                "the generated fixture is unavailable",
            )
        )
        results.append(
            blocked(
                "cli-local-external-player",
                "Run local playback handoff through mpv against the generated fixture.",
                "the generated fixture is unavailable",
            )
        )
    return results


def profile_probes(playr: Path, root: Path) -> list[dict]:
    results = []
    env = isolated_env(root / "profiles")
    state = root / "profiles" / "state" / "playr"
    (state / "profiles" / "alpha").mkdir(parents=True, exist_ok=True)
    (state / "history.json").write_text(
        json.dumps(
            {
                "version": 1,
                "entries": [{"title": "Probe Default", "kind": "movie", "played_at": 100}],
            }
        ),
        encoding="utf-8",
    )
    (state / "profiles" / "alpha" / "history.json").write_text(
        json.dumps(
            {
                "version": 1,
                "entries": [{"title": "Probe Alpha", "kind": "movie", "played_at": 200}],
            }
        ),
        encoding="utf-8",
    )
    method = (
        "Seed isolated history files for the default profile and profile `alpha`, then run "
        "`playr history --json` for default, alpha, and beta to verify profile scoping."
    )
    checks = []

    def history_titles(profile: str | None):
        run_env = dict(env)
        if profile is None:
            run_env.pop("PLAYR_PROFILE", None)
        else:
            run_env["PLAYR_PROFILE"] = profile
        result = run_bounded([str(playr), "history", "--json"], run_env, DEFAULT_TIMEOUT)
        if result["exit_code"] != 0:
            return None, result
        try:
            data = json.loads(result["stdout"])
        except ValueError:
            return None, result
        return [entry.get("title") for entry in data.get("entries", [])], result

    default_titles, default_result = history_titles(None)
    alpha_titles, alpha_result = history_titles("alpha")
    beta_titles, beta_result = history_titles("beta")
    ok = (
        default_titles == ["Probe Default"]
        and alpha_titles == ["Probe Alpha"]
        and beta_titles == []
    )
    if ok:
        results.append(
            probe(
                "cli-profile-scoping",
                "PASS",
                method,
                detail="default=Probe Default; alpha=Probe Alpha; beta=empty",
            )
        )
    else:
        results.append(
            probe(
                "cli-profile-scoping",
                "FAIL",
                method,
                reason=(
                    "profile-specific history did not match: "
                    f"default={default_titles!r}, alpha={alpha_titles!r}, beta={beta_titles!r}"
                ),
                exit_codes=[
                    default_result["exit_code"],
                    alpha_result["exit_code"],
                    beta_result["exit_code"],
                ],
            )
        )
    env_export = isolated_env(root / "backup")
    seed_state = root / "backup" / "state" / "playr"
    seed_state.mkdir(parents=True, exist_ok=True)
    (seed_state / "history.json").write_text(
        json.dumps(
            {
                "version": 1,
                "entries": [{"title": "Backup Probe", "kind": "movie", "played_at": 300}],
            }
        ),
        encoding="utf-8",
    )
    backup_path = root / "backup" / "backup.json"
    export = run_bounded(
        [str(playr), "backup", "export", str(backup_path)], env_export, DEFAULT_TIMEOUT
    )
    backup_method = (
        "Seed isolated history, export a v2 backup, import it into a fresh isolated state, "
        "and verify the restored history entry."
    )
    if export["exit_code"] != 0 or export["timed_out"] or not backup_path.is_file():
        results.append(
            failed_record(
                "cli-backup-roundtrip",
                backup_method,
                root,
                [str(playr), "backup", "export", str(backup_path)],
                export,
                "exit 0 and backup file",
            )
        )
    else:
        try:
            backup = json.loads(backup_path.read_text(encoding="utf-8"))
        except ValueError as exc:
            results.append(
                probe(
                    "cli-backup-roundtrip",
                    "FAIL",
                    backup_method,
                    reason=f"backup is not valid JSON: {exc}",
                )
            )
            return results
        version_ok = backup.get("version") == 2 and backup.get("app") == "playr"
        history = backup.get("history") or {}
        entries = history.get("entries") or []
        export_ok = version_ok and len(entries) == 1 and entries[0].get("title") == "Backup Probe"
        import_root = root / "backup-import"
        import_env = isolated_env(import_root)
        imported = run_bounded(
            [str(playr), "backup", "import", str(backup_path), "--force"],
            import_env,
            DEFAULT_TIMEOUT,
        )
        restored_path = import_root / "state" / "playr" / "history.json"
        restored_titles = None
        if imported["exit_code"] == 0 and restored_path.is_file():
            try:
                restored_titles = [
                    entry.get("title")
                    for entry in json.loads(restored_path.read_text(encoding="utf-8")).get(
                        "entries", []
                    )
                ]
            except ValueError:
                restored_titles = None
        ok = export_ok and imported["exit_code"] == 0 and restored_titles == ["Backup Probe"]
        if ok:
            results.append(
                probe(
                    "cli-backup-roundtrip",
                    "PASS",
                    backup_method,
                    detail="v2 backup exported and restored history entry",
                )
            )
        else:
            results.append(
                probe(
                    "cli-backup-roundtrip",
                    "FAIL",
                    backup_method,
                    reason=(
                        f"export_ok={export_ok} import_exit={imported['exit_code']} "
                        f"restored={restored_titles!r}"
                    ),
                )
            )
    return results


def download_probe(playr: Path, fixture: Path, fixture_dir: Path, ytdlp: Path | None, root: Path) -> dict:
    method = (
        "Serve the generated fixture from a loopback-only Python HTTP server and run "
        "`playr --download --to <tmp> http://127.0.0.1:<port>/...`; verify the downloaded "
        "file's SHA-256 matches the served fixture."
    )
    if ytdlp is None:
        return blocked(
            "cli-download-loopback",
            method,
            "yt-dlp is not available for the CLI link-download probe",
        )
    if not fixture.is_file():
        return blocked("cli-download-loopback", method, "the generated fixture is unavailable")

    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def log_message(self, format, *args):  # noqa: A002
            return

    class QuietServer(http.server.ThreadingHTTPServer):
        def handle_error(self, request, client_address):
            return

    handler = functools.partial(QuietHandler, directory=str(fixture_dir))
    server = QuietServer(("127.0.0.1", 0), handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        host, port = server.server_address[:2]
        quoted = urllib.parse.quote(fixture.name)
        url = f"http://{host}:{port}/{quoted}"
        destination = root / "download" / "out"
        destination.mkdir(parents=True, exist_ok=True)
        env = isolated_env(root / "download")
        cmd = [str(playr), "--download", "--to", str(destination), url]
        result = run_bounded(cmd, env, DOWNLOAD_TIMEOUT)
        if result["exit_code"] != 0 or result["timed_out"]:
            return failed_record(
                "cli-download-loopback",
                method,
                root,
                cmd,
                result,
                "exit 0 and a matching downloaded file",
            )
        served_hash = hashlib.sha256(fixture.read_bytes()).hexdigest()
        files = [
            path
            for path in destination.rglob("*")
            if path.is_file() and not path.name.endswith(".part")
        ]
        if not files:
            return probe(
                "cli-download-loopback",
                "FAIL",
                method,
                reason="download command exited 0 but produced no completed file",
                command=command_text(cmd, root),
                exit_code=result["exit_code"],
            )
        files.sort(key=lambda path: path.stat().st_size, reverse=True)
        downloaded = files[0]
        downloaded_hash = hashlib.sha256(downloaded.read_bytes()).hexdigest()
        if downloaded_hash != served_hash:
            return probe(
                "cli-download-loopback",
                "FAIL",
                method,
                reason=(
                    f"downloaded SHA-256 does not match served fixture: "
                    f"{downloaded.stat().st_size} bytes"
                ),
                command=command_text(cmd, root),
                exit_code=result["exit_code"],
            )
        return pass_record(
            "cli-download-loopback",
            method,
            root,
            cmd,
            result,
            detail="loopback download SHA-256 matches the served fixture",
            downloaded_bytes=downloaded.stat().st_size,
        )
    except OSError as exc:
        return blocked("cli-download-loopback", method, f"cannot run loopback server: {exc}")
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3.0)


def markdown_report(report: dict) -> str:
    lines = []
    lines.append("# Runtime verification report")
    lines.append("")
    lines.append(f"- Generated: {report['generated_at']}")
    lines.append(f"- Script: `{report['script']}`")
    lines.append(
        f"- Host: {report['environment']['system']} {report['environment']['release']} "
        f"{report['environment']['machine']}, Python {report['environment']['python']}, "
        f"{report['environment']['cpu_count']} CPUs"
    )
    binaries = report["environment"]["binaries"]
    lines.append("- Binaries: " + ", ".join(
        f"`{name}`={value if value else 'missing'}" for name, value in binaries.items()
    ))
    lines.append("")
    lines.append("## Probes")
    lines.append("")
    lines.append("| Probe | Status | Detail |")
    lines.append("| --- | --- | --- |")
    for item in report["probes"]:
        detail = item.get("reason") or item.get("detail") or ""
        escaped = detail.replace("|", "\\|")
        lines.append(f"| `{item['name']}` | **{item['status']}** | {escaped} |")
    lines.append("")
    lines.append("## Safety")
    lines.append("")
    lines.append(
        "- Every playr probe uses a fresh temporary HOME/XDG environment and removes it afterwards; "
        "real user state and media are never read or written."
    )
    lines.append(
        "- Fixtures are synthetic ffmpeg test patterns and SRT text. The download probe uses a "
        "loopback HTTP server on 127.0.0.1 with port 0 only."
    )
    lines.append("")
    for item in report["probes"]:
        lines.append(f"### {item['name']} ({item['status']})")
        lines.append("")
        lines.append(item["method"])
        lines.append("")
        if item.get("reason"):
            lines.append(f"Reason: {item['reason']}")
            lines.append("")
        if item.get("command"):
            lines.append(f"- Command: `{item['command']}`")
        if item.get("duration_ms") is not None:
            lines.append(f"- Duration: {item['duration_ms']} ms")
        if item.get("detail"):
            lines.append(f"- Detail: {item['detail']}")
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def self_test() -> int:
    checks = 0
    with tempfile.TemporaryDirectory(prefix="playr-verify-selftest-") as tmp:
        root = Path(tmp)
        env = isolated_env(root, extra={"PLAYR_PROFILE": "x", "PLAYR_VERIFY": "1"})
        assert env["HOME"] == str(root / "home")
        assert env["XDG_STATE_HOME"] == str(root / "state")
        assert env["PLAYR_NO_AUTO_DOWNLOAD"] == "1"
        assert env["PLAYR_PROFILE"] == "x"
        assert "TMDB_API_KEY" not in env
        checks += 1
        assert scrub(f"path {root}/x /home/user", root) == "path <TMP>/x /home/user"
        checks += 1
        cmd = ["tool", "arg with space"]
        assert command_text(cmd, root) == "tool 'arg with space'"
        checks += 1
        assert clipped("a" * 10, 5) == "aaaaa..."
        checks += 1
    print(f"verify_runtime self-test: PASS ({checks} checks)")
    return 0


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description=(
            "Run safe automated playr CLI runtime probes with temporary HOME/XDG state, "
            "generated fixtures, and a loopback-only download server. Missing tools are "
            "reported as BLOCKED; no user data is touched."
        )
    )
    parser.add_argument("--playr", help="playr binary path (default: PLAYR_BIN, target/release/playr, target/debug/playr, PATH).")
    parser.add_argument("--ffmpeg", help="ffmpeg executable path for fixture generation.")
    parser.add_argument("--ffprobe", help="ffprobe executable path for fixture verification.")
    parser.add_argument("--mpv", help="mpv executable path for the optional real-player handoff probe.")
    parser.add_argument("--json", help="Write the JSON report to this path.")
    parser.add_argument("--markdown", help="Write the markdown report to this path.")
    parser.add_argument("--keep-temp", action="store_true", help="Keep the temporary directory and print its path.")
    parser.add_argument("--strict", action="store_true", help="Exit nonzero when any probe is BLOCKED as well as FAIL.")
    parser.add_argument("--self-test", action="store_true", help="Run internal self-checks and exit.")
    return parser.parse_args(argv)


def main(argv=None) -> int:
    args = parse_args(argv)
    if args.self_test:
        return self_test()
    work = Path(tempfile.mkdtemp(prefix="playr-verify-"))
    try:
        playr = find_binary(
            args.playr,
            "PLAYR_BIN",
            [REPO_ROOT / "target/release/playr", REPO_ROOT / "target/debug/playr"],
            ["playr"],
        )
        ffmpeg = find_tool(args.ffmpeg, None, ["ffmpeg"])
        ffprobe = find_tool(args.ffprobe, None, ["ffprobe"])
        mpv = find_tool(args.mpv, None, ["mpv"])
        ytdlp = find_tool(None, "PLAYR_YTDLP", ["yt-dlp"])
        probes = []
        fixture = None
        fixture_dir = work / "fixtures"
        if ffmpeg is None:
            probes.append(
                blocked(
                    "fixture-generation",
                    "Generate synthetic ffmpeg fixtures.",
                    "ffmpeg is not installed",
                )
            )
        else:
            fixture_env = isolated_env(work / "fixture-gen")
            generation = generate_fixtures(ffmpeg, ffprobe, fixture_dir, work, fixture_env)
            probes.append(generation)
            if generation["status"] == "PASS":
                fixture = fixture_dir / FIXTURE_NAME
        if playr is None:
            probes.append(
                blocked(
                    "cli-probes",
                    "Run safe playr CLI probes in an isolated HOME/XDG environment.",
                    "playr binary not found (build target/release/playr or pass --playr)",
                )
            )
        else:
            probes.extend(cli_basic_probes(playr, work))
            probes.extend(fixture_cli_probes(playr, fixture, fixture_dir, mpv, work))
            probes.extend(profile_probes(playr, work))
            probes.append(download_probe(playr, fixture, fixture_dir, ytdlp, work))
        environment = {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "cpu_count": os.cpu_count(),
            "binaries": {
                "playr": display_path(playr) if playr else None,
                "ffmpeg": display_path(ffmpeg) if ffmpeg else None,
                "ffprobe": display_path(ffprobe) if ffprobe else None,
                "mpv": display_path(mpv) if mpv else None,
                "yt_dlp": display_path(ytdlp) if ytdlp else None,
            },
        }
        report = {
            "schema_version": SCHEMA_VERSION,
            "script": "scripts/verify_runtime.py",
            "generated_at": utc_now(),
            "environment": environment,
            "probes": probes,
        }
        markdown = markdown_report(report)
        if args.json:
            path = Path(args.json)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        if args.markdown:
            path = Path(args.markdown)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(markdown, encoding="utf-8")
        if not args.json and not args.markdown:
            print(markdown)
        has_failure = any(item["status"] == "FAIL" for item in probes)
        has_blocked = any(item["status"] == "BLOCKED" for item in probes)
        if args.keep_temp:
            print(f"kept temporary directory: {work}", file=sys.stderr)
        return 1 if has_failure or (args.strict and has_blocked) else 0
    finally:
        if not args.keep_temp:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
