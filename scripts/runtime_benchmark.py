#!/usr/bin/env python3
"""Cross-platform runtime benchmark harness for playr and VISTORA.

Measures startup time, idle CPU, playback CPU/memory, and download
CPU/memory where this host can actually run them. Missing binaries, missing
display sessions, missing platform metric collectors, or missing tools are
reported as BLOCKED/UNTESTED with reasons; no numbers are fabricated.
Python 3.11+ standard library only.

Methods and limits are summarized in the generated markdown report and in
docs/maintainability/verification-checklist.md.
"""

from __future__ import annotations

import argparse
import csv
import functools
import hashlib
import http.server
import io
import json
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.dont_write_bytecode = True

SCHEMA_VERSION = 1
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_RUNS = 5
DEFAULT_TIMEOUT = 30.0
DEFAULT_IDLE_SECONDS = 5.0
DEFAULT_SETTLE_SECONDS = 2.0
DEFAULT_ATTACH_SECONDS = 10.0
DEFAULT_DOWNLOAD_MEGABYTES = 24.0
DEFAULT_DOWNLOAD_MBPS = 6.0
MIN_SAMPLE_SPAN_SECONDS = 0.15
SCENARIOS = (
    "cli-startup",
    "vistora-startup-idle",
    "playback",
    "download",
    "attach",
)
PLAYBACK_MPV_ARGS = (
    "--no-config",
    "--really-quiet",
    "--no-terminal",
    "--hwdec=no",
    "--vo=null",
    "--ao=null",
)
PLAYBACK_VLC_ARGS = (
    "-I",
    "dummy",
    "--no-video-title-show",
    "--avcodec-hw=none",
    "--vout=dummy",
    "--aout=dummy",
    "--play-and-exit",
)
WINDOWS_PROCESS_SCRIPT = (
    "$ErrorActionPreference='Stop'; "
    "$rows = @(Get-CimInstance Win32_Process | ForEach-Object { "
    "[pscustomobject]@{ "
    "pid=[int]$_.ProcessId; "
    "ppid=[int]$_.ParentProcessId; "
    "cpu=([double]$_.UserModeTime + [double]$_.KernelModeTime)/10000000.0; "
    "rss_kb=[double]$_.WorkingSetSize/1024.0 "
    "} }); "
    "$rows | ConvertTo-Json -Compress"
)


class MetricError(RuntimeError):
    """Platform process metrics could not be collected."""


class WindowDetectorError(RuntimeError):
    """A window-ready probe is unavailable or failed."""


def utc_now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def default_sample_interval() -> float:
    return 0.5 if sys.platform == "win32" else 0.1


def summarize_metric(values, digits: int = 3) -> dict | None:
    numeric = [float(value) for value in values if value is not None]
    if not numeric:
        return None
    ordered = sorted(numeric)
    median = statistics.median(ordered)
    return {
        "count": len(ordered),
        "median": round(median, digits),
        "min": round(ordered[0], digits),
        "max": round(ordered[-1], digits),
        "range": round(ordered[-1] - ordered[0], digits),
    }


def display_path(path: Path) -> str:
    try:
        return str(path.resolve().relative_to(REPO_ROOT))
    except ValueError:
        return path.name


def scrub(text: str, replacements) -> str:
    result = text
    for needle, replacement in replacements:
        if needle:
            result = result.replace(str(needle), replacement)
    return result


def read_tail(path: Path, limit: int = 4000) -> str:
    try:
        data = path.read_bytes()[-limit:]
    except OSError:
        return ""
    return data.decode("utf-8", errors="replace").strip()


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


def tool_version(path: Path | None, args, timeout: float = 5.0) -> str | None:
    if path is None:
        return None
    try:
        result = subprocess.run(
            [str(path), *args],
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    text = (result.stdout or result.stderr or "").strip()
    if not text:
        return None
    return text.splitlines()[0][:200]


def isolated_env(root: Path, extra: dict[str, str] | None = None, keep_runtime: bool = False) -> dict[str, str]:
    home = root / "home"
    state = root / "state"
    data = root / "data"
    cache = root / "cache"
    config = root / "config"
    tmp = root / "tmp"
    for directory in (home, state, data, cache, config, tmp):
        directory.mkdir(parents=True, exist_ok=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith("PLAYR_")}
    env.update(
        {
            "HOME": str(home),
            "XDG_STATE_HOME": str(state),
            "XDG_DATA_HOME": str(data),
            "XDG_CACHE_HOME": str(cache),
            "XDG_CONFIG_HOME": str(config),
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
    if not keep_runtime:
        runtime = root / "runtime"
        runtime.mkdir(mode=0o700, parents=True, exist_ok=True)
        env["XDG_RUNTIME_DIR"] = str(runtime)
    for key in ("TMDB_API_KEY", "PLAYR_TMDB_API_KEY"):
        env.pop(key, None)
    if extra:
        env.update(extra)
    return env


def parse_proc_stat_line(line: str) -> tuple[int, int]:
    close = line.rfind(")")
    if close == -1:
        raise ValueError("stat line missing comm terminator")
    fields = line[close + 2 :].split()
    if len(fields) < 15:
        raise ValueError("stat line has too few fields")
    own = int(fields[11]) + int(fields[12])
    reaped = int(fields[13]) + int(fields[14])
    return int(fields[1]), own + reaped


def parse_proc_status_rss_kb(text: str) -> int | None:
    for line in text.splitlines():
        if line.startswith("VmRSS:"):
            parts = line.split()
            if len(parts) >= 2 and parts[1].isdigit():
                return int(parts[1])
    return None


def parse_ps_time(text: str) -> float:
    days = 0
    body = text.strip()
    if "-" in body:
        day_part, body = body.split("-", 1)
        days = int(day_part)
    parts = body.split(":")
    if len(parts) == 2:
        minutes, seconds = parts
        hours = 0
    elif len(parts) == 3:
        hours, minutes, seconds = parts
    else:
        raise ValueError(f"invalid ps time: {text!r}")
    return days * 86400.0 + int(hours) * 3600.0 + int(minutes) * 60.0 + float(seconds)


def build_tree_sum(rows, root_pid: int, timestamp: float) -> dict:
    by_parent: dict[int, list[dict]] = {}
    by_pid: dict[int, dict] = {}
    for row in rows:
        by_pid[row["pid"]] = row
        by_parent.setdefault(row["ppid"], []).append(row)
    if root_pid not in by_pid:
        raise MetricError(f"process {root_pid} is not present in process table")
    stack = [root_pid]
    seen: set[int] = set()
    cpu_values = []
    cpu_available = True
    rss_kb = 0.0
    count = 0
    while stack:
        pid = stack.pop()
        if pid in seen or pid not in by_pid:
            continue
        seen.add(pid)
        row = by_pid[pid]
        count += 1
        rss_kb += float(row.get("rss_kb") or 0.0)
        cpu = row.get("cpu_seconds")
        if cpu is None:
            cpu_available = False
        else:
            cpu_values.append(float(cpu))
        for child in by_parent.get(pid, []):
            stack.append(child["pid"])
    return {
        "timestamp": timestamp,
        "cpu_seconds": sum(cpu_values) if cpu_available else None,
        "rss_kb": rss_kb,
        "process_count": count,
    }


def parse_tasklist_csv(output: str) -> float:
    rows = list(csv.reader(io.StringIO(output)))
    for row in rows:
        if len(row) < 5:
            continue
        if not row[1].strip().isdigit():
            continue
        memory = row[4].strip().replace(",", "").replace(".", "")
        digits = "".join(ch for ch in memory if ch.isdigit())
        if digits:
            return float(digits)
    raise MetricError("tasklist output had no readable memory column")


def parse_ps_time_rows(output: str) -> list[dict]:
    rows = []
    for line in output.splitlines():
        parts = line.split()
        if len(parts) < 4:
            continue
        try:
            rows.append(
                {
                    "pid": int(parts[0]),
                    "ppid": int(parts[1]),
                    "cpu_seconds": parse_ps_time(" ".join(parts[2:-1])),
                    "rss_kb": float(parts[-1]),
                }
            )
        except ValueError:
            continue
    return rows


def parse_windows_rows(payload: str) -> list[dict]:
    data = json.loads(payload)
    if isinstance(data, dict):
        data = [data]
    rows = []
    for item in data:
        try:
            rows.append(
                {
                    "pid": int(item["pid"]),
                    "ppid": int(item["ppid"]),
                    "cpu_seconds": item.get("cpu"),
                    "rss_kb": item.get("rss_kb"),
                }
            )
        except (KeyError, TypeError, ValueError):
            continue
    return rows


def snapshot_linux_tree(pid: int) -> dict:
    clk_tck = os.sysconf("SC_CLK_TCK")
    try:
        entries = [int(name) for name in os.listdir("/proc") if name.isdigit()]
    except OSError as exc:
        raise MetricError(f"cannot read /proc: {exc}") from exc
    rows = []
    for entry in entries:
        try:
            stat_text = Path(f"/proc/{entry}/stat").read_text(encoding="utf-8")
            ppid, ticks = parse_proc_stat_line(stat_text)
        except (OSError, ValueError):
            continue
        rows.append(
            {
                "pid": entry,
                "ppid": ppid,
                "cpu_seconds": ticks / clk_tck,
                "rss_kb": None,
            }
        )
    by_pid = {row["pid"]: row for row in rows}
    if pid not in by_pid:
        raise MetricError(f"process {pid} is not present in /proc")
    for row in rows:
        row["rss_kb"] = 0.0
    stack = [pid]
    seen: set[int] = set()
    by_parent: dict[int, list[int]] = {}
    for row in rows:
        by_parent.setdefault(row["ppid"], []).append(row["pid"])
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        stack.extend(by_parent.get(current, []))
    for current in seen:
        try:
            status = Path(f"/proc/{current}/status").read_text(encoding="utf-8")
        except OSError:
            status = ""
        rss = parse_proc_status_rss_kb(status)
        if rss is not None:
            by_pid[current]["rss_kb"] = float(rss)
    return build_tree_sum(rows, pid, time.monotonic())


def snapshot_macos_tree(pid: int) -> dict:
    try:
        result = subprocess.run(
            ["ps", "-axo", "pid=,ppid=,time=,rss="],
            capture_output=True,
            text=True,
            timeout=5.0,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise MetricError(f"ps failed: {exc}") from exc
    if result.returncode != 0:
        raise MetricError(f"ps failed: {result.stderr.strip() or result.returncode}")
    rows = parse_ps_time_rows(result.stdout)
    return build_tree_sum(rows, pid, time.monotonic())


def snapshot_windows_tree(pid: int) -> dict:
    shell = shutil.which("powershell") or shutil.which("pwsh")
    if shell is not None:
        try:
            result = subprocess.run(
                [shell, "-NoProfile", "-NonInteractive", "-Command", WINDOWS_PROCESS_SCRIPT],
                capture_output=True,
                text=True,
                timeout=10.0,
                check=False,
            )
            if result.returncode == 0 and result.stdout.strip():
                rows = parse_windows_rows(result.stdout)
                return build_tree_sum(rows, pid, time.monotonic())
        except (OSError, subprocess.TimeoutExpired, ValueError, json.JSONDecodeError):
            pass
    tasklist = shutil.which("tasklist")
    if tasklist is not None:
        try:
            result = subprocess.run(
                [tasklist, "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                capture_output=True,
                text=True,
                timeout=10.0,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired) as exc:
            raise MetricError(f"tasklist failed: {exc}") from exc
        if result.returncode != 0:
            raise MetricError(f"tasklist failed: {result.stderr.strip() or result.returncode}")
        rss_kb = parse_tasklist_csv(result.stdout)
        return {
            "timestamp": time.monotonic(),
            "cpu_seconds": None,
            "rss_kb": rss_kb,
            "process_count": 1,
        }
    raise MetricError("no PowerShell or tasklist available for process metrics")


def snapshot_tree(pid: int) -> dict:
    if sys.platform.startswith("linux"):
        return snapshot_linux_tree(pid)
    if sys.platform == "darwin":
        return snapshot_macos_tree(pid)
    if sys.platform == "win32":
        return snapshot_windows_tree(pid)
    raise MetricError(f"unsupported platform for process metrics: {sys.platform}")


def window_detector_name() -> str:
    if sys.platform.startswith("linux"):
        if not (os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")):
            raise WindowDetectorError("no WAYLAND_DISPLAY or DISPLAY in the environment")
        if shutil.which("hyprctl") and os.environ.get("WAYLAND_DISPLAY"):
            return "hyprctl"
        for tool in ("xdotool", "wmctrl"):
            if shutil.which(tool):
                return tool
        raise WindowDetectorError(
            "no supported window query tool (hyprctl, xdotool, wmctrl) is available"
        )
    if sys.platform == "darwin":
        if not shutil.which("osascript"):
            raise WindowDetectorError("osascript is not available")
        return "osascript"
    if sys.platform == "win32":
        return "win32-enum"
    raise WindowDetectorError(f"unsupported platform for window detection: {sys.platform}")


def _window_exists_linux(pid: int, detector: str) -> bool:
    try:
        if detector == "hyprctl":
            result = subprocess.run(
                ["hyprctl", "clients", "-j"],
                capture_output=True,
                text=True,
                timeout=3.0,
                check=False,
            )
            if result.returncode != 0:
                return False
            clients = json.loads(result.stdout or "[]")
            return any(int(client.get("pid", -1)) == pid for client in clients)
        if detector == "xdotool":
            result = subprocess.run(
                ["xdotool", "search", "--pid", str(pid)],
                capture_output=True,
                text=True,
                timeout=3.0,
                check=False,
            )
            return result.returncode == 0 and bool(result.stdout.strip())
        result = subprocess.run(
            ["wmctrl", "-lp"],
            capture_output=True,
            text=True,
            timeout=3.0,
            check=False,
        )
        if result.returncode != 0:
            return False
        for line in result.stdout.splitlines():
            parts = line.split()
            if len(parts) >= 3 and parts[2] == str(pid):
                return True
        return False
    except (OSError, subprocess.TimeoutExpired, ValueError, json.JSONDecodeError):
        return False


def _window_exists_macos(pid: int) -> bool:
    script = (
        'tell application "System Events" to count windows of '
        f'(first process whose unix id is {pid})'
    )
    try:
        result = subprocess.run(
            ["osascript", "-e", script],
            capture_output=True,
            text=True,
            timeout=3.0,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise WindowDetectorError(f"osascript failed: {exc}") from exc
    if result.returncode != 0:
        detail = (result.stderr or "").strip()
        if "not allowed" in detail.lower() or "assistive" in detail.lower():
            raise WindowDetectorError(
                "osascript window query needs Accessibility permission for this terminal"
            )
        return False
    try:
        return int(result.stdout.strip()) > 0
    except ValueError:
        return False


def _window_exists_windows(pid: int) -> bool:
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    found = [False]

    def callback(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd):
            return True
        window_pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(window_pid))
        if window_pid.value == pid:
            found[0] = True
            return False
        return True

    prototype = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows(prototype(callback), 0)
    return found[0]


def window_exists_for_pid(pid: int, detector: str) -> bool:
    if detector == "win32-enum":
        return _window_exists_windows(pid)
    if detector == "osascript":
        return _window_exists_macos(pid)
    return _window_exists_linux(pid, detector)


def wait_for_window(proc: subprocess.Popen, detector: str, timeout: float) -> tuple[bool, str]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            return False, f"process exited early with code {proc.returncode}"
        if window_exists_for_pid(proc.pid, detector):
            return True, "window visible"
        time.sleep(0.05)
    return False, f"no visible window within {timeout:g} s"


def popen_logged(cmd, env: dict[str, str], log_path: Path, cwd=None) -> subprocess.Popen:
    log_path.parent.mkdir(parents=True, exist_ok=True)
    kwargs = {}
    if sys.platform == "win32":
        kwargs["creationflags"] = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    else:
        kwargs["start_new_session"] = True
    with open(log_path, "wb") as output:
        return subprocess.Popen(
            [str(part) for part in cmd],
            env=env,
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            stdout=output,
            stderr=subprocess.STDOUT,
            **kwargs,
        )


def terminate_process_group(proc: subprocess.Popen, grace: float = 3.0) -> bool:
    if proc.poll() is not None:
        return False
    forced = False
    if sys.platform == "win32":
        try:
            proc.terminate()
            proc.wait(timeout=grace)
            return False
        except subprocess.TimeoutExpired:
            forced = True
            try:
                subprocess.run(
                    ["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                    capture_output=True,
                    timeout=5.0,
                    check=False,
                )
            except (OSError, subprocess.TimeoutExpired):
                proc.kill()
            proc.wait(timeout=3.0)
            return forced
        except OSError:
            proc.kill()
            return True
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except OSError:
        proc.terminate()
    try:
        proc.wait(timeout=grace)
        return False
    except subprocess.TimeoutExpired:
        forced = True
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            proc.kill()
        proc.wait(timeout=3.0)
        return forced


def run_timed(cmd, env: dict[str, str], timeout: float, log_path: Path, cwd=None) -> dict:
    start = time.perf_counter()
    proc = popen_logged(cmd, env, log_path, cwd=cwd)
    timed_out = False
    try:
        try:
            returncode = proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            terminate_process_group(proc)
            returncode = proc.poll()
    finally:
        if proc.poll() is None:
            terminate_process_group(proc)
    return {
        "wall_s": time.perf_counter() - start,
        "exit_code": returncode,
        "timed_out": timed_out,
    }


def _metric_summary_from_samples(samples: list[dict], metric_error: str | None) -> dict:
    result = {
        "avg_cpu_cores": None,
        "peak_rss_kb": None,
        "sample_count": len(samples),
        "sample_span_s": None,
        "metric_error": metric_error,
    }
    if len(samples) < 2:
        if metric_error is None:
            result["metric_error"] = "fewer than two process metric samples were collected"
        return result
    first = samples[0]
    last = samples[-1]
    span = last["timestamp"] - first["timestamp"]
    if span <= 0:
        result["metric_error"] = result["metric_error"] or "non-positive sample span"
        return result
    result["sample_span_s"] = round(span, 3)
    rss_values = [sample["rss_kb"] for sample in samples if sample["rss_kb"] is not None]
    if rss_values:
        result["peak_rss_kb"] = round(max(rss_values), 1)
    if first["cpu_seconds"] is None or last["cpu_seconds"] is None:
        result["metric_error"] = result["metric_error"] or "CPU time unavailable from platform collector"
        return result
    delta = last["cpu_seconds"] - first["cpu_seconds"]
    if delta < 0:
        result["metric_error"] = "negative CPU-time delta across samples"
        return result
    if span < MIN_SAMPLE_SPAN_SECONDS:
        result["metric_error"] = f"sample span {span:.3f}s is below {MIN_SAMPLE_SPAN_SECONDS:.2f}s"
        return result
    result["avg_cpu_cores"] = round(delta / span, 3)
    return result


def run_sampled(
    cmd,
    env: dict[str, str],
    timeout: float,
    log_path: Path,
    sample_interval: float,
    cwd=None,
) -> dict:
    start = time.perf_counter()
    proc = popen_logged(cmd, env, log_path, cwd=cwd)
    samples: list[dict] = []
    metric_error: str | None = None
    timed_out = False
    try:
        try:
            samples.append(snapshot_tree(proc.pid))
        except MetricError as exc:
            metric_error = str(exc)
        while proc.poll() is None:
            elapsed = time.perf_counter() - start
            if elapsed > timeout:
                timed_out = True
                terminate_process_group(proc)
                break
            remaining = timeout - elapsed
            time.sleep(min(sample_interval, max(0.0, remaining)))
            if proc.poll() is not None:
                break
            try:
                samples.append(snapshot_tree(proc.pid))
            except MetricError as exc:
                if proc.poll() is None and metric_error is None:
                    metric_error = str(exc)
        returncode = proc.wait(timeout=5.0)
    finally:
        if proc.poll() is None:
            terminate_process_group(proc)
    wall = time.perf_counter() - start
    metrics = _metric_summary_from_samples(samples, metric_error)
    return {
        "wall_s": round(wall, 3),
        "exit_code": returncode,
        "timed_out": timed_out,
        **metrics,
    }


def scenario_result(name: str, status: str, method: str, **fields) -> dict:
    result = {"name": name, "status": status, "method": method}
    result.update(fields)
    return result


def blocked(name: str, method: str, reason: str, **fields) -> dict:
    return scenario_result(name, "BLOCKED", method, reason=reason, **fields)


def fixture_probe(ffmpeg: Path, fixture: Path, timeout: float) -> tuple[bool, str]:
    result = subprocess.run(
        [str(ffmpeg), "-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi",
         "-i", "testsrc2=size=1280x720:rate=30:duration=5",
         "-f", "lavfi", "-i", "sine=frequency=440:duration=5",
         "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30",
         "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "64k",
         "-shortest", "-movflags", "+faststart", str(fixture)],
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    if result.returncode != 0:
        return False, (result.stderr or "").strip()[-1000:] or f"ffmpeg exit {result.returncode}"
    return True, ""


def prepare_fixture(args, work: Path, report_env: dict) -> tuple[Path | None, str | None]:
    if args.fixture:
        fixture = Path(args.fixture).expanduser()
        if not fixture.is_file():
            return None, f"fixture path does not exist: {args.fixture}"
        digest = hashlib.sha256(fixture.read_bytes()).hexdigest()
        report_env["fixture"] = {
            "kind": "user-provided",
            "size_bytes": fixture.stat().st_size,
            "sha256": digest,
        }
        return fixture, None
    ffmpeg = find_tool(args.ffmpeg, None, ["ffmpeg"])
    if ffmpeg is None:
        return None, "ffmpeg is required to generate the synthetic playback fixture"
    fixture = work / "fixtures" / "benchmark-fixture.mp4"
    fixture.parent.mkdir(parents=True, exist_ok=True)
    try:
        ok, detail = fixture_probe(ffmpeg, fixture, max(30.0, args.timeout))
    except (OSError, subprocess.TimeoutExpired) as exc:
        return None, f"ffmpeg fixture generation failed: {exc}"
    if not ok:
        return None, f"ffmpeg fixture generation failed: {detail}"
    digest = hashlib.sha256(fixture.read_bytes()).hexdigest()
    report_env["fixture"] = {
        "kind": "generated",
        "size_bytes": fixture.stat().st_size,
        "sha256": digest,
        "description": "5 s 1280x720 testsrc2 + 440 Hz sine, H.264/AAC, ultrafast CRF 30",
    }
    return fixture, None


def cli_startup_scenario(playr: Path | None, runs: int, timeout: float, work: Path) -> dict:
    method = (
        "Wall time from spawn to exit of `playr --version` with isolated HOME/XDG. "
        "One Python subprocess measurement per run; includes process startup only, not playback."
    )
    if playr is None:
        return blocked("cli-startup", method, "playr binary not found (build target/release/playr or pass --playr)")
    run_rows = []
    failures = []
    for index in range(runs):
        run_root = work / f"cli-startup/run-{index + 1}"
        env = isolated_env(run_root)
        log_path = run_root / "output.log"
        try:
            result = run_timed([str(playr), "--version"], env, timeout, log_path)
        except OSError as exc:
            return scenario_result(
                "cli-startup", "FAIL", method, reason=f"cannot spawn playr: {exc}", runs=run_rows
            )
        text = read_tail(log_path, 300)
        row = {
            "run": index + 1,
            "wall_ms": round(result["wall_s"] * 1000.0, 2),
            "exit_code": result["exit_code"],
            "timed_out": result["timed_out"],
            "output": scrub(text, [(str(run_root), "<TMP>")])[:120],
        }
        run_rows.append(row)
        if result["timed_out"] or result["exit_code"] != 0:
            failures.append(f"run {index + 1}: exit={result['exit_code']} timed_out={result['timed_out']}")
    if failures:
        return scenario_result(
            "cli-startup",
            "FAIL",
            method,
            reason="; ".join(failures),
            runs=run_rows,
            summary={},
        )
    summary = {"startup_ms": summarize_metric([row["wall_ms"] for row in run_rows], 2)}
    return scenario_result(
        "cli-startup",
        "PASS",
        method,
        runs=runs,
        details=run_rows,
        summary=summary,
        notes=["Measures the `--version` process startup floor, not resolver or player startup."],
    )


def vistora_startup_idle_scenario(
    vistora: Path | None,
    runs: int,
    timeout: float,
    settle: float,
    idle_seconds: float,
    sample_interval: float,
    work: Path,
    env_extra: dict[str, str],
) -> dict:
    method = (
        "Launch VISTORA with isolated HOME/XDG; time spawn to first visible window through the "
        "platform window query; wait the settle delay; sample the process tree for idle CPU each "
        f"{sample_interval:g} s over {idle_seconds:g} s; terminate with SIGTERM/terminate "
        "(not a UI close) and remove the temporary state. CPU is process-tree ticks delta divided "
        "by elapsed sample time; RSS is summed resident memory of the process tree."
    )
    if vistora is None:
        return blocked(
            "vistora-startup-idle",
            method,
            "vistora binary not found (build target/release/vistora or pass --vistora)",
        )
    try:
        detector = window_detector_name()
    except WindowDetectorError as exc:
        return blocked("vistora-startup-idle", method, str(exc))
    run_rows = []
    failures = []
    blocked_reason = None
    for index in range(runs):
        run_root = work / f"vistora/run-{index + 1}"
        env = isolated_env(run_root, extra=env_extra, keep_runtime=True)
        log_path = run_root / "vistora.log"
        proc = None
        try:
            start = time.perf_counter()
            proc = popen_logged([str(vistora)], env, log_path)
            ready, detail = wait_for_window(proc, detector, timeout)
            startup = time.perf_counter() - start
            if not ready:
                terminate_process_group(proc)
                failures.append(
                    f"run {index + 1}: {detail}; output={scrub(read_tail(log_path, 400), [(str(run_root), '<TMP>')])!r}"
                )
                break
            time.sleep(settle)
            if proc.poll() is not None:
                failures.append(f"run {index + 1}: process exited after window ready ({proc.returncode})")
                break
            samples = []
            metric_error = None
            try:
                samples.append(snapshot_tree(proc.pid))
                sample_start = time.perf_counter()
                while time.perf_counter() - sample_start < idle_seconds:
                    time.sleep(min(sample_interval, max(0.0, idle_seconds - (time.perf_counter() - sample_start))))
                    if proc.poll() is not None:
                        failures.append(f"run {index + 1}: process exited during idle sample")
                        break
                    samples.append(snapshot_tree(proc.pid))
            except MetricError as exc:
                metric_error = str(exc)
            if failures:
                break
            metrics = _metric_summary_from_samples(samples, metric_error)
            forced = terminate_process_group(proc)
            if forced:
                note = "required SIGKILL/taskkill after graceful timeout"
            else:
                note = ""
            if metrics["avg_cpu_cores"] is None or metrics["peak_rss_kb"] is None:
                blocked_reason = metrics["metric_error"] or "idle metrics unavailable"
                run_rows.append(
                    {
                        "run": index + 1,
                        "window_detector": detector,
                        "startup_s": round(startup, 3),
                        "idle_metrics_error": blocked_reason,
                        "termination_note": note,
                    }
                )
                break
            run_rows.append(
                {
                    "run": index + 1,
                    "window_detector": detector,
                    "startup_s": round(startup, 3),
                    "idle_cpu_cores": metrics["avg_cpu_cores"],
                    "idle_peak_rss_mib": round(metrics["peak_rss_kb"] / 1024.0, 1),
                    "idle_rss_start_mib": round(samples[0]["rss_kb"] / 1024.0, 1),
                    "idle_rss_end_mib": round(samples[-1]["rss_kb"] / 1024.0, 1),
                    "idle_sample_span_s": metrics["sample_span_s"],
                    "idle_sample_count": metrics["sample_count"],
                    "process_count": samples[-1]["process_count"],
                    "termination_note": note,
                }
            )
        except OSError as exc:
            return scenario_result(
                "vistora-startup-idle",
                "FAIL",
                method,
                reason=f"cannot launch vistora: {exc}",
                details=run_rows,
            )
        finally:
            if proc is not None and proc.poll() is None:
                terminate_process_group(proc)
    if blocked_reason and not failures:
        return blocked(
            "vistora-startup-idle",
            method,
            f"process metrics unavailable: {blocked_reason}",
            window_detector=detector,
            details=run_rows,
        )
    if failures:
        return scenario_result(
            "vistora-startup-idle",
            "FAIL",
            method,
            reason="; ".join(failures),
            window_detector=detector,
            details=run_rows,
        )
    if not run_rows:
        return blocked("vistora-startup-idle", method, "no runs completed")
    summary = {
        "startup_s": summarize_metric([row["startup_s"] for row in run_rows], 3),
        "idle_cpu_cores": summarize_metric([row.get("idle_cpu_cores") for row in run_rows], 3),
        "idle_peak_rss_mib": summarize_metric([row.get("idle_peak_rss_mib") for row in run_rows], 1),
    }
    return scenario_result(
        "vistora-startup-idle",
        "PASS",
        method,
        runs=runs,
        window_detector=detector,
        details=run_rows,
        summary=summary,
        notes=[
            "Startup is measured until the window manager reports a visible window; polling resolution is about 50 ms plus window-query latency.",
            "Idle sample uses default isolated profile state; termination is a signal, not the UI close path.",
            "macOS window detection needs Accessibility permission; Windows uses PowerShell/CIM process metrics.",
        ],
    )


def player_entries(playr: Path | None, mpv: Path | None, vlc: Path | None, fixture: Path) -> list[dict]:
    entries = []
    if mpv is not None:
        entries.append(
            {
                "name": "mpv",
                "cmd": [str(mpv), *PLAYBACK_MPV_ARGS, str(fixture)],
                "description": "mpv direct decode with --hwdec=no --vo=null --ao=null",
            }
        )
    if vlc is not None:
        entries.append(
            {
                "name": "vlc",
                "cmd": [str(vlc), *PLAYBACK_VLC_ARGS, str(fixture)],
                "description": "VLC direct decode with -I dummy --avcodec-hw=none --vout=dummy --aout=dummy",
            }
        )
    if playr is not None and mpv is not None:
        if not any(ch.isspace() for ch in str(mpv)):
            mpv_spec = " ".join([str(mpv), *PLAYBACK_MPV_ARGS])
            entries.append(
                {
                    "name": "playr-mpv",
                    "cmd": [
                        str(playr),
                        "--no-ytdlp",
                        "--player",
                        mpv_spec,
                        str(fixture),
                    ],
                    "description": "playr CLI local playback wrapper with software-decoded mpv null output",
                }
            )
    if playr is not None and vlc is not None:
        if not any(ch.isspace() for ch in str(vlc)):
            vlc_spec = " ".join([str(vlc), *PLAYBACK_VLC_ARGS])
            entries.append(
                {
                    "name": "playr-vlc",
                    "cmd": [
                        str(playr),
                        "--no-ytdlp",
                        "--player",
                        vlc_spec,
                        str(fixture),
                    ],
                    "description": "playr CLI local playback wrapper with software-decoded VLC dummy output",
                }
            )
    return entries


def playback_scenarios(
    playr: Path | None,
    mpv: Path | None,
    vlc: Path | None,
    fixture: Path | None,
    fixture_reason: str | None,
    runs: int,
    timeout: float,
    sample_interval: float,
    work: Path,
) -> list[dict]:
    base_method = (
        "Run the player to completion on the same local fixture with dummy/null audio and video "
        "outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none); this is "
        "a decode/resource comparison, not a compositor presentation or audible-audio check. "
        "Sample the process tree every "
        f"{sample_interval:g} s; CPU is ticks delta divided by sample time; "
        "RSS is the peak summed resident memory. Runs are interleaved across players."
    )
    if fixture is None:
        return [blocked("playback", base_method, fixture_reason or "no playback fixture")]
    entries = player_entries(playr, mpv, vlc, fixture)
    if not entries:
        return [
            blocked(
                "playback",
                base_method,
                "none of mpv, VLC, or playr is available for the comparison",
            )
        ]
    results: dict[str, dict] = {
        entry["name"]: scenario_result(
            f"playback:{entry['name']}",
            "UNTESTED",
            base_method,
            description=entry["description"],
            runs=[],
        )
        for entry in entries
    }
    failure_reasons: dict[str, list[str]] = {name: [] for name in results}
    metric_reasons: dict[str, str] = {}
    for run_index in range(runs):
        for entry in entries:
            name = entry["name"]
            run_root = work / f"playback/{name}/run-{run_index + 1}"
            env = isolated_env(run_root)
            log_path = run_root / "player.log"
            try:
                result = run_sampled(
                    entry["cmd"],
                    env,
                    timeout,
                    log_path,
                    sample_interval,
                )
            except OSError as exc:
                failure_reasons[name].append(f"run {run_index + 1}: cannot launch: {exc}")
                continue
            log_tail = scrub(read_tail(log_path, 400), [(str(run_root), "<TMP>")])
            row = {
                "run": run_index + 1,
                "wall_s": result["wall_s"],
                "exit_code": result["exit_code"],
                "timed_out": result["timed_out"],
                "avg_cpu_cores": result["avg_cpu_cores"],
                "peak_rss_mib": (
                    round(result["peak_rss_kb"] / 1024.0, 1)
                    if result["peak_rss_kb"] is not None
                    else None
                ),
                "sample_span_s": result["sample_span_s"],
                "sample_count": result["sample_count"],
            }
            if result["timed_out"]:
                failure_reasons[name].append(f"run {run_index + 1}: timed out after {timeout:g} s")
            elif result["exit_code"] != 0:
                failure_reasons[name].append(
                    f"run {run_index + 1}: exit={result['exit_code']}; output={log_tail!r}"
                )
            elif result["metric_error"]:
                metric_reasons[name] = result["metric_error"]
                row["metric_error"] = result["metric_error"]
            results[name]["runs"].append(row)
    for entry in entries:
        name = entry["name"]
        scenario = results[name]
        if failure_reasons[name]:
            scenario["status"] = "FAIL"
            scenario["reason"] = "; ".join(failure_reasons[name])
            continue
        if metric_reasons.get(name):
            scenario["status"] = "BLOCKED"
            scenario["reason"] = f"process metrics unavailable: {metric_reasons[name]}"
            continue
        rows = scenario["runs"]
        if not rows:
            scenario["status"] = "BLOCKED"
            scenario["reason"] = "no runs completed"
            continue
        scenario["status"] = "PASS"
        scenario["summary"] = {
            "wall_s": summarize_metric([row["wall_s"] for row in rows], 3),
            "avg_cpu_cores": summarize_metric(
                [row["avg_cpu_cores"] for row in rows if row.get("avg_cpu_cores") is not None], 3
            ),
            "peak_rss_mib": summarize_metric(
                [row["peak_rss_mib"] for row in rows if row.get("peak_rss_mib") is not None], 1
            ),
        }
        scenario["notes"] = [
            "Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output.",
            "playr wrappers include the playr process plus the spawned player in the process tree.",
        ]
    return list(results.values())


class _QuietThrottledHandler(http.server.SimpleHTTPRequestHandler):
    rate_bps = 0.0

    def log_message(self, format, *args):  # noqa: A002
        return

    def copyfile(self, source, outputfile):
        while True:
            chunk = source.read(64 * 1024)
            if not chunk:
                break
            try:
                outputfile.write(chunk)
            except (BrokenPipeError, ConnectionResetError):
                return
            if self.rate_bps > 0:
                time.sleep(len(chunk) / self.rate_bps)


class _QuietServer(http.server.ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        return


class _LocalDownloadServer:
    def __init__(self, directory: Path, rate_bps: float):
        handler_cls = type(
            "ThrottledHandler",
            (_QuietThrottledHandler,),
            {"rate_bps": rate_bps},
        )
        handler = functools.partial(handler_cls, directory=str(directory))
        self.server = _QuietServer(("127.0.0.1", 0), handler)
        self.server.daemon_threads = True
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    @property
    def url_base(self) -> str:
        host, port = self.server.server_address[:2]
        return f"http://{host}:{port}"

    def start(self):
        self.thread.start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=3.0)


def _make_payload(path: Path, size_bytes: int) -> str:
    pattern = bytes(range(256))
    digest = hashlib.sha256()
    remaining = size_bytes
    with open(path, "wb") as handle:
        while remaining > 0:
            chunk = (pattern * ((min(remaining, 1024 * 1024) // len(pattern)) + 1))[
                : min(remaining, 1024 * 1024)
            ]
            handle.write(chunk)
            digest.update(chunk)
            remaining -= len(chunk)
    return digest.hexdigest()


def _find_downloaded_file(destination: Path) -> Path | None:
    candidates = [
        path
        for path in destination.rglob("*")
        if path.is_file() and not path.name.endswith(".part")
    ]
    if not candidates:
        return None
    candidates.sort(key=lambda path: path.stat().st_size, reverse=True)
    return candidates[0]


def download_scenario(
    playr: Path | None,
    runs: int,
    timeout: float,
    megabytes: float,
    rate_mbps: float,
    sample_interval: float,
    work: Path,
) -> dict:
    method = (
        "Run `playr --download --to <dir> http://127.0.0.1:<port>/payload.mp4` against a "
        "loopback-only Python HTTP server with a throttled synthetic payload. The process tree "
        "(playr + yt-dlp) is sampled for CPU/RSS; the downloaded file bytes are verified against "
        "the served SHA-256. This exercises the CLI link-download path, not the embedded torrent "
        "engine or VISTORA GUI."
    )
    if playr is None:
        return blocked("download", method, "playr binary not found")
    ytdlp = find_tool(None, "PLAYR_YTDLP", ["yt-dlp"])
    if ytdlp is None:
        return blocked("download", method, "yt-dlp is required for the CLI download probe")
    size_bytes = max(1024, int(megabytes * 1024 * 1024))
    rate_bps = max(1024.0, rate_mbps * 1024 * 1024)
    expected_seconds = size_bytes / rate_bps
    scenario_timeout = max(timeout, expected_seconds * 4.0 + 10.0)
    payload_dir = work / "download-payload"
    payload_dir.mkdir(parents=True, exist_ok=True)
    payload = payload_dir / "payload.mp4"
    try:
        payload_sha = _make_payload(payload, size_bytes)
    except OSError as exc:
        return blocked("download", method, f"cannot create synthetic payload: {exc}")
    server = _LocalDownloadServer(payload_dir, rate_bps)
    try:
        server.start()
        run_rows = []
        failures = []
        metric_reason = None
        for index in range(runs):
            run_root = work / f"download/run-{index + 1}"
            env = isolated_env(run_root)
            destination = run_root / "output"
            destination.mkdir(parents=True, exist_ok=True)
            log_path = run_root / "download.log"
            url = f"{server.url_base}/payload.mp4"
            try:
                result = run_sampled(
                    [str(playr), "--download", "--to", str(destination), url],
                    env,
                    scenario_timeout,
                    log_path,
                    sample_interval,
                )
            except OSError as exc:
                failures.append(f"run {index + 1}: cannot launch: {exc}")
                continue
            downloaded = _find_downloaded_file(destination)
            hash_match = False
            downloaded_bytes = None
            if downloaded is not None:
                downloaded_bytes = downloaded.stat().st_size
                digest = hashlib.sha256()
                with open(downloaded, "rb") as handle:
                    for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                        digest.update(chunk)
                hash_match = digest.hexdigest() == payload_sha
            row = {
                "run": index + 1,
                "wall_s": result["wall_s"],
                "exit_code": result["exit_code"],
                "timed_out": result["timed_out"],
                "avg_cpu_cores": result["avg_cpu_cores"],
                "peak_rss_mib": (
                    round(result["peak_rss_kb"] / 1024.0, 1)
                    if result["peak_rss_kb"] is not None
                    else None
                ),
                "sample_span_s": result["sample_span_s"],
                "sample_count": result["sample_count"],
                "downloaded_bytes": downloaded_bytes,
                "sha256_match": hash_match,
                "effective_mib_per_s": round((downloaded_bytes or 0) / (1024 * 1024) / max(result["wall_s"], 1e-9), 2),
            }
            if result["timed_out"]:
                failures.append(f"run {index + 1}: timed out after {scenario_timeout:.1f} s")
            elif result["exit_code"] != 0:
                failures.append(
                    f"run {index + 1}: exit={result['exit_code']}; output={scrub(read_tail(log_path, 300), [(str(run_root), '<TMP>')])!r}"
                )
            elif downloaded is None:
                failures.append(f"run {index + 1}: no completed download file was created")
            elif not hash_match:
                failures.append(
                    f"run {index + 1}: downloaded bytes do not match the served payload"
                )
            elif result["metric_error"]:
                metric_reason = result["metric_error"]
                row["metric_error"] = metric_reason
            run_rows.append(row)
        if failures:
            return scenario_result(
                "download",
                "FAIL",
                method,
                reason="; ".join(failures),
                runs=runs,
                payload={
                    "size_bytes": size_bytes,
                    "served_sha256": payload_sha,
                    "throttle_mib_per_s": rate_mbps,
                },
                details=run_rows,
            )
        if metric_reason:
            return blocked(
                "download",
                method,
                f"process metrics unavailable: {metric_reason}",
                details=run_rows,
            )
        if not run_rows:
            return blocked("download", method, "no runs completed")
        summary = {
            "wall_s": summarize_metric([row["wall_s"] for row in run_rows], 3),
            "avg_cpu_cores": summarize_metric(
                [row["avg_cpu_cores"] for row in run_rows if row.get("avg_cpu_cores") is not None], 3
            ),
            "peak_rss_mib": summarize_metric(
                [row["peak_rss_mib"] for row in run_rows if row.get("peak_rss_mib") is not None], 1
            ),
            "effective_mib_per_s": summarize_metric(
                [row["effective_mib_per_s"] for row in run_rows], 2
            ),
        }
        return scenario_result(
            "download",
            "PASS",
            method,
            runs=runs,
            payload={
                "size_bytes": size_bytes,
                "served_sha256": payload_sha,
                "throttle_mib_per_s": rate_mbps,
            },
            details=run_rows,
            summary=summary,
            notes=[
                "Synthetic payload is a deterministic byte pattern named payload.mp4 for transfer measurement; it is not playable media.",
                "Embedded torrent downloads and VISTORA GUI download resource use require separate manual measurement (see verification checklist).",
            ],
        )
    finally:
        server.close()


def attach_scenario(
    pid: int,
    seconds: float,
    sample_interval: float,
    work: Path,
) -> dict:
    method = (
        f"Attach to process {pid} and sample its process tree every {sample_interval:g} s for "
        f"{seconds:g} s. Use this after starting a player or VISTORA playback manually. "
        "CPU is ticks delta divided by sample elapsed time; RSS is the peak summed resident memory."
    )
    try:
        first = snapshot_tree(pid)
    except MetricError as exc:
        return blocked("attach", method, str(exc))
    samples = [first]
    start = time.perf_counter()
    try:
        while time.perf_counter() - start < seconds:
            time.sleep(min(sample_interval, max(0.0, seconds - (time.perf_counter() - start))))
            samples.append(snapshot_tree(pid))
    except MetricError as exc:
        return blocked(
            "attach",
            method,
            f"sampling stopped: {exc}",
            details=[{"sample_count": len(samples)}],
        )
    metrics = _metric_summary_from_samples(samples, None)
    if metrics["avg_cpu_cores"] is None or metrics["peak_rss_kb"] is None:
        return blocked(
            "attach",
            method,
            metrics["metric_error"] or "process metrics unavailable",
            details=[{"sample_count": len(samples)}],
        )
    return scenario_result(
        "attach",
        "PASS",
        method,
        runs=1,
        details=[
            {
                "pid": pid,
                "sample_span_s": metrics["sample_span_s"],
                "sample_count": metrics["sample_count"],
                "avg_cpu_cores": metrics["avg_cpu_cores"],
                "peak_rss_mib": round(metrics["peak_rss_kb"] / 1024.0, 1),
                "process_count": samples[-1]["process_count"],
            }
        ],
        summary={
            "avg_cpu_cores": summarize_metric([metrics["avg_cpu_cores"]], 3),
            "peak_rss_mib": summarize_metric([round(metrics["peak_rss_kb"] / 1024.0, 1)], 1),
        },
        notes=["Attach measurement reflects whatever the process was doing during the window; confirm playback/UI state manually."],
    )


def environment_report(args, work: Path) -> dict:
    ffmpeg = find_tool(args.ffmpeg, None, ["ffmpeg"])
    mpv = find_tool(args.mpv, None, ["mpv"])
    vlc = find_tool(args.vlc, None, ["vlc"])
    playr = find_binary(
        args.playr,
        "PLAYR_BIN",
        [REPO_ROOT / "target/release/playr", REPO_ROOT / "target/debug/playr"],
        ["playr"],
    )
    vistora = find_binary(
        args.vistora,
        "VISTORA_BIN",
        [REPO_ROOT / "target/release/vistora", REPO_ROOT / "target/debug/vistora"],
        ["vistora"],
    )
    ytdlp = find_tool(None, "PLAYR_YTDLP", ["yt-dlp"])
    load_average = None
    try:
        load_average = [round(value, 2) for value in os.getloadavg()]
    except OSError:
        pass
    return {
        "platform": {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "cpu_count": os.cpu_count(),
            "load_average": load_average,
        },
        "session": {
            "wayland_display": bool(os.environ.get("WAYLAND_DISPLAY")),
            "x11_display": bool(os.environ.get("DISPLAY")),
            "graphical": bool(os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")) if sys.platform.startswith("linux") else sys.platform in ("darwin", "win32"),
        },
        "binaries": {
            "playr": display_path(playr) if playr else None,
            "vistora": display_path(vistora) if vistora else None,
            "ffmpeg": display_path(ffmpeg) if ffmpeg else None,
            "mpv": display_path(mpv) if mpv else None,
            "vlc": display_path(vlc) if vlc else None,
            "yt_dlp": display_path(ytdlp) if ytdlp else None,
        },
        "versions": {
            "playr": tool_version(playr, ["--version"]),
            "ffmpeg": tool_version(ffmpeg, ["-version"]),
            "mpv": tool_version(mpv, ["--version"]),
            "vlc": tool_version(vlc, ["--version"]),
            "yt_dlp": tool_version(ytdlp, ["--version"]),
        },
    }


def format_metric(summary: dict | None, unit: str = "", digits: int | None = None) -> str:
    if not summary:
        return "not measured"
    if digits is None:
        digits = 2 if unit == "ms" else (1 if unit == "MiB" else 3)
    fmt = f"{{:.{digits}f}}"
    median = fmt.format(summary["median"])
    low = fmt.format(summary["min"])
    high = fmt.format(summary["max"])
    suffix = f" {unit}" if unit else ""
    return f"{median}{suffix} (n={summary['count']}, range {low}-{high}{suffix})"


def markdown_report(report: dict) -> str:
    lines = []
    lines.append("# Runtime benchmark report")
    lines.append("")
    lines.append(f"- Generated: {report['generated_at']}")
    lines.append(f"- Script: `{report['script']}`")
    lines.append(
        f"- Host: {report['environment']['platform']['system']} {report['environment']['platform']['release']} "
        f"{report['environment']['platform']['machine']}, "
        f"{report['environment']['platform']['cpu_count']} CPUs, "
        f"load {report['environment']['platform']['load_average']}"
    )
    binaries = report["environment"]["binaries"]
    versions = report["environment"]["versions"]
    lines.append("- Binaries:")
    for name in ("playr", "vistora", "ffmpeg", "mpv", "vlc", "yt_dlp"):
        value = binaries.get(name)
        version = versions.get(name)
        if value:
            lines.append(f"  - `{name}`: `{value}`" + (f" ({version})" if version else ""))
        else:
            lines.append(f"  - `{name}`: missing")
    if report.get("fixture"):
        fixture = report["fixture"]
        lines.append(
            f"- Fixture: {fixture.get('description', fixture.get('kind'))}; "
            f"size {fixture.get('size_bytes')} bytes; sha256 `{fixture.get('sha256')}`"
        )
    lines.append(f"- Runs per scenario: {report['config']['runs']}; sample interval {report['config']['sample_interval_s']:g} s")
    lines.append("")
    lines.append("## Results")
    lines.append("")
    lines.append("| Scenario | Status | Key measurements | Notes |")
    lines.append("| --- | --- | --- | --- |")
    for scenario in report["scenarios"]:
        summary = scenario.get("summary") or {}
        key_parts = []
        mapping = [
            ("startup_ms", "ms", "startup"),
            ("startup_s", "s", "startup"),
            ("wall_s", "s", "wall"),
            ("avg_cpu_cores", "cores", "avg CPU"),
            ("idle_cpu_cores", "cores", "idle CPU"),
            ("peak_rss_mib", "MiB", "peak RSS"),
            ("idle_peak_rss_mib", "MiB", "idle peak RSS"),
            ("effective_mib_per_s", "MiB/s", "effective rate"),
        ]
        for key, unit, label in mapping:
            if summary.get(key):
                key_parts.append(f"{label} {format_metric(summary[key], unit)}")
        if not key_parts:
            key_parts.append(scenario.get("reason", "not measured"))
        note_parts = []
        if scenario.get("reason"):
            note_parts.append(scenario["reason"])
        for note in scenario.get("notes", [])[:1]:
            note_parts.append(note)
        note = " ".join(note_parts).replace("|", "\\|")
        key_text = "; ".join(key_parts).replace("|", "\\|")
        lines.append(
            f"| `{scenario['name']}` | **{scenario['status']}** | {key_text} | {note} |"
        )
    lines.append("")
    lines.append("## Method and limits")
    lines.append("")
    lines.append(
        "- Startup: wall time from spawn to process exit for `playr --version`; VISTORA startup "
        "is spawn to first visible window reported by the platform window query."
    )
    lines.append(
        "- CPU/RSS: sampled process-tree CPU time delta divided by sample elapsed time (cores, "
        "1.0 = one fully busy core) and summed resident set size in KiB/MiB. Linux reads /proc, "
        "macOS reads ps, Windows reads PowerShell/CIM (tasklist RSS fallback)."
    )
    lines.append(
        "- Playback comparison runs mpv and VLC with null/dummy video and audio outputs and "
        "software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none) on the same local "
        "fixture. It measures software decode/resource behavior, not window presentation or audio output."
    )
    lines.append(
        "- Download measurement runs the CLI link-download path against a throttled loopback HTTP "
        "server with a synthetic payload and verifies the downloaded SHA-256."
    )
    lines.append(
        "- No value is reported for a blocked or failed run. Run-to-run spread is shown as min-max; "
        "treat gaps below that spread as noise."
    )
    lines.append("")
    for scenario in report["scenarios"]:
        lines.append(f"### {scenario['name']} ({scenario['status']})")
        lines.append("")
        lines.append(scenario["method"])
        lines.append("")
        if scenario.get("reason"):
            lines.append(f"Reason: {scenario['reason']}")
            lines.append("")
        if scenario.get("description"):
            lines.append(f"- {scenario['description']}")
        if scenario.get("window_detector"):
            lines.append(f"- Window detector: `{scenario['window_detector']}`")
        for note in scenario.get("notes", []):
            lines.append(f"- Note: {note}")
        rows = scenario.get("details") or scenario.get("runs")
        if isinstance(rows, list) and rows:
            lines.append("")
            headers = list(rows[0].keys())
            lines.append("| " + " | ".join(headers) + " |")
            lines.append("| " + " | ".join("---" for _ in headers) + " |")
            for row in rows:
                lines.append("| " + " | ".join(str(row.get(key, "")) for key in headers) + " |")
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def self_test() -> int:
    checks = 0
    ppid, ticks = parse_proc_stat_line(
        "1234 (vistora native (render)) S 4242 1 1 0 -1 4194304 10 0 0 0 25 7 0 0\n"
    )
    assert ppid == 4242 and ticks == 32
    checks += 1
    ppid, ticks = parse_proc_stat_line(
        "1234 (vistora) S 4242 1 1 0 -1 4194304 10 0 0 0 25 7 3 4\n"
    )
    assert ppid == 4242 and ticks == 39
    checks += 1
    assert parse_proc_status_rss_kb("Name:\tx\nVmRSS:\t  441120 kB\n") == 441120
    checks += 1
    assert parse_proc_status_rss_kb("Name:\tx\n") is None
    checks += 1
    assert parse_ps_time("0:00.50") == 0.5
    assert parse_ps_time("1:02.25") == 62.25
    assert parse_ps_time("2-01:02:03") == 2 * 86400 + 3600 + 123
    checks += 1
    rows = [
        {"pid": 10, "ppid": 1, "cpu_seconds": 1.0, "rss_kb": 100.0},
        {"pid": 11, "ppid": 10, "cpu_seconds": 0.5, "rss_kb": 50.0},
    ]
    tree = build_tree_sum(rows, 10, 100.0)
    assert tree["cpu_seconds"] == 1.5 and tree["rss_kb"] == 150.0 and tree["process_count"] == 2
    checks += 1
    try:
        build_tree_sum(rows, 99, 100.0)
        raise AssertionError("missing root must fail")
    except MetricError:
        checks += 1
    summary = summarize_metric([1.0, 2.0, 3.0], 3)
    assert summary == {"count": 3, "median": 2.0, "min": 1.0, "max": 3.0, "range": 2.0}
    checks += 1
    assert summarize_metric([]) is None
    checks += 1
    samples = [
        {"timestamp": 1.0, "cpu_seconds": 1.0, "rss_kb": 100.0, "process_count": 1},
        {"timestamp": 2.0, "cpu_seconds": 1.5, "rss_kb": 120.0, "process_count": 1},
    ]
    metrics = _metric_summary_from_samples(samples, None)
    assert metrics["avg_cpu_cores"] == 0.5 and metrics["peak_rss_kb"] == 120.0
    checks += 1
    assert parse_tasklist_csv('"name","1","Console","1","12,345 K"\n') == 12345.0
    checks += 1
    assert parse_windows_rows('[{"pid": 1, "ppid": 0, "cpu": 0.25, "rss_kb": 64.0}]')[0]["pid"] == 1
    checks += 1
    print(f"runtime_benchmark self-test: PASS ({checks} checks)")
    return 0


def parse_env_pairs(values) -> dict[str, str]:
    result = {}
    for item in values or []:
        if "=" not in item:
            raise SystemExit(f"error: --vistora-env expects KEY=VALUE, got {item!r}")
        key, value = item.split("=", 1)
        if not key:
            raise SystemExit("error: --vistora-env key must not be empty")
        result[key] = value
    return result


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=(
            "Cross-platform runtime benchmark harness for playr and VISTORA. "
            "Missing prerequisites produce BLOCKED/UNTESTED results, never fabricated numbers."
        )
    )
    parser.add_argument(
        "--scenario",
        action="append",
        choices=SCENARIOS,
        help="Run only this scenario (repeatable). Default: cli-startup, vistora-startup-idle, playback, download.",
    )
    parser.add_argument("--runs", type=int, default=DEFAULT_RUNS, help="Runs per measured scenario (default: 5).")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT, help="Per-operation timeout in seconds (default: 30).")
    parser.add_argument("--fixture", help="Local media fixture for playback comparison; generated with ffmpeg if omitted.")
    parser.add_argument("--ffmpeg", help="ffmpeg executable path for fixture generation.")
    parser.add_argument("--mpv", help="mpv executable path.")
    parser.add_argument("--vlc", help="vlc executable path.")
    parser.add_argument("--playr", help="playr executable path (default: PLAYR_BIN, target/release/playr, target/debug/playr, PATH).")
    parser.add_argument("--vistora", help="vistora executable path (default: VISTORA_BIN, target/release/vistora, target/debug/vistora, PATH).")
    parser.add_argument("--idle-seconds", type=float, default=DEFAULT_IDLE_SECONDS, help="VISTORA idle sample window in seconds (default: 5).")
    parser.add_argument("--settle-seconds", type=float, default=DEFAULT_SETTLE_SECONDS, help="Wait after VISTORA window appears before idle sample (default: 2).")
    parser.add_argument("--sample-interval", type=float, default=None, help="Process metric sample interval in seconds (default: 0.1, Windows 0.5).")
    parser.add_argument("--download-megabytes", type=float, default=DEFAULT_DOWNLOAD_MEGABYTES, help="Synthetic loopback download size in MiB (default: 24).")
    parser.add_argument("--download-rate-mbps", type=float, default=DEFAULT_DOWNLOAD_MBPS, help="Loopback server throttle in MiB/s (default: 6).")
    parser.add_argument("--attach-pid", type=int, help="Sample an existing process tree for the attach scenario.")
    parser.add_argument("--attach-seconds", type=float, default=DEFAULT_ATTACH_SECONDS, help="Attach sampling duration in seconds (default: 10).")
    parser.add_argument("--vistora-env", action="append", default=[], metavar="KEY=VALUE", help="Extra environment for the VISTORA launch (repeatable).")
    parser.add_argument("--json", help="Write the JSON report to this path.")
    parser.add_argument("--markdown", help="Write the markdown report to this path.")
    parser.add_argument("--keep-temp", action="store_true", help="Keep the temporary work directory (prints its path to stderr).")
    parser.add_argument("--self-test", action="store_true", help="Run internal parser/summary self-checks and exit.")
    return parser


def main(argv=None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.runs < 1:
        parser.error("--runs must be at least 1")
    for name in ("timeout", "idle_seconds", "settle_seconds", "attach_seconds", "download_megabytes", "download_rate_mbps"):
        if getattr(args, name) <= 0:
            parser.error(f"--{name.replace('_', '-')} must be positive")
    if args.sample_interval is not None and args.sample_interval <= 0:
        parser.error("--sample-interval must be positive")
    sample_interval = args.sample_interval or default_sample_interval()
    env_extra = parse_env_pairs(args.vistora_env)
    selected = args.scenario
    if selected is None:
        selected = ["attach"] if args.attach_pid is not None else [
            "cli-startup",
            "vistora-startup-idle",
            "playback",
            "download",
        ]
    selected = list(dict.fromkeys(selected))
    work = Path(tempfile.mkdtemp(prefix="playr-bench-"))
    try:
        report = {
            "schema_version": SCHEMA_VERSION,
            "script": "scripts/runtime_benchmark.py",
            "generated_at": utc_now(),
            "config": {
                "runs": args.runs,
                "timeout_s": args.timeout,
                "sample_interval_s": sample_interval,
                "idle_seconds": args.idle_seconds,
                "settle_seconds": args.settle_seconds,
                "download_megabytes": args.download_megabytes,
                "download_rate_mbps": args.download_rate_mbps,
                "vistora_env": sorted(env_extra),
                "scenarios": selected,
            },
            "environment": environment_report(args, work),
            "scenarios": [],
        }
        playr = find_binary(
            args.playr,
            "PLAYR_BIN",
            [REPO_ROOT / "target/release/playr", REPO_ROOT / "target/debug/playr"],
            ["playr"],
        )
        vistora = find_binary(
            args.vistora,
            "VISTORA_BIN",
            [REPO_ROOT / "target/release/vistora", REPO_ROOT / "target/debug/vistora"],
            ["vistora"],
        )
        fixture = None
        fixture_reason = None
        if "playback" in selected:
            fixture, fixture_reason = prepare_fixture(args, work, report["environment"])
            if fixture is not None:
                report["fixture"] = report["environment"].pop("fixture", None)
        if "cli-startup" in selected:
            report["scenarios"].append(cli_startup_scenario(playr, args.runs, args.timeout, work))
        if "vistora-startup-idle" in selected:
            report["scenarios"].append(
                vistora_startup_idle_scenario(
                    vistora,
                    args.runs,
                    args.timeout,
                    args.settle_seconds,
                    args.idle_seconds,
                    sample_interval,
                    work,
                    env_extra,
                )
            )
        if "playback" in selected:
            mpv = find_tool(args.mpv, None, ["mpv"])
            vlc = find_tool(args.vlc, None, ["vlc"])
            report["scenarios"].extend(
                playback_scenarios(
                    playr,
                    mpv,
                    vlc,
                    fixture,
                    fixture_reason,
                    args.runs,
                    args.timeout,
                    sample_interval,
                    work,
                )
            )
        if "download" in selected:
            report["scenarios"].append(
                download_scenario(
                    playr,
                    args.runs,
                    args.timeout,
                    args.download_megabytes,
                    args.download_rate_mbps,
                    sample_interval,
                    work,
                )
            )
        if "attach" in selected:
            if args.attach_pid is None:
                report["scenarios"].append(
                    blocked(
                        "attach",
                        "Attach to an existing process tree and sample CPU/RSS.",
                        "--attach-pid is required for the attach scenario",
                    )
                )
            else:
                report["scenarios"].append(
                    attach_scenario(args.attach_pid, args.attach_seconds, sample_interval, work)
                )
        markdown = markdown_report(report)
        if args.json:
            json_path = Path(args.json)
            json_path.parent.mkdir(parents=True, exist_ok=True)
            json_path.write_text(json.dumps(report, indent=2, sort_keys=False) + "\n", encoding="utf-8")
        if args.markdown:
            markdown_path = Path(args.markdown)
            markdown_path.parent.mkdir(parents=True, exist_ok=True)
            markdown_path.write_text(markdown, encoding="utf-8")
        if not args.json and not args.markdown:
            print(markdown)
        failed = any(scenario["status"] == "FAIL" for scenario in report["scenarios"])
        if args.keep_temp:
            print(f"kept temporary work directory: {work}", file=sys.stderr)
        return 1 if failed else 0
    finally:
        if not args.keep_temp:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
