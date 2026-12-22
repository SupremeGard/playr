#!/usr/bin/env python3
"""Sample per-thread CPU ticks and RSS for a Linux process over a fixed window."""

import argparse
import json
import os
import time
from pathlib import Path

CLK_TCK = os.sysconf("SC_CLK_TCK")


def parse_stat_ticks(stat_text):
    close = stat_text.rfind(")")
    if close == -1:
        raise ValueError("stat line missing comm terminator")
    fields = stat_text[close + 1:].split()
    if len(fields) < 13:
        raise ValueError("stat line has too few fields")
    return int(fields[11]) + int(fields[12])


def parse_vm_rss_kb(status_text):
    for line in status_text.splitlines():
        if line.startswith("VmRSS:"):
            parts = line.split()
            if len(parts) < 2:
                raise ValueError(f"invalid VmRSS line: {line!r}")
            return int(parts[1])
    return None


def read_total_ticks(pid):
    return parse_stat_ticks(
        Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
    )


def read_rss_kb(pid):
    return parse_vm_rss_kb(
        Path(f"/proc/{pid}/status").read_text(encoding="utf-8")
    )


def snapshot(pid):
    threads = {}
    task_dir = Path(f"/proc/{pid}/task")
    for task in task_dir.iterdir():
        try:
            tid = int(task.name)
            comm = (task / "comm").read_text(encoding="utf-8").strip()
            ticks = parse_stat_ticks(
                (task / "stat").read_text(encoding="utf-8")
            )
            threads[tid] = {"comm": comm, "ticks": ticks}
        except (FileNotFoundError, ProcessLookupError, PermissionError, ValueError):
            continue
    return {
        "mono": time.monotonic(),
        "total_ticks": read_total_ticks(pid),
        "rss_kb": read_rss_kb(pid),
        "threads": threads,
    }


def compute_deltas(first, second, clk_tck=CLK_TCK):
    elapsed = second["mono"] - first["mono"]
    if elapsed <= 0:
        raise ValueError("second snapshot must be later than first")
    rows = []
    tids = set(first["threads"]) | set(second["threads"])
    for tid in tids:
        before = first["threads"].get(tid)
        after = second["threads"].get(tid)
        comm = after["comm"] if after is not None else before["comm"]
        before_ticks = before["ticks"] if before is not None else 0
        after_ticks = (
            after["ticks"] if after is not None else before["ticks"]
        )
        delta = after_ticks - before_ticks
        rows.append({
            "tid": tid,
            "comm": comm,
            "ticks_delta": delta,
            "ticks_per_s": round(delta / clk_tck / elapsed, 3),
        })
    rows.sort(key=lambda row: (-row["ticks_delta"], row["tid"]))
    return rows


def summarize(pid, first, second, clk_tck=CLK_TCK):
    elapsed = second["mono"] - first["mono"]
    deltas = compute_deltas(first, second, clk_tck)
    process_ticks = second["total_ticks"] - first["total_ticks"]
    main_thread = next((row for row in deltas if row["tid"] == pid), None)
    render_threads = [
        row for row in deltas if row["comm"].startswith("vistora-native")
    ]
    return {
        "pid": pid,
        "duration_s": round(elapsed, 3),
        "clk_tck": clk_tck,
        "process_core_sum": round(
            process_ticks / clk_tck / elapsed, 3
        ),
        "rss_kb_start": first["rss_kb"],
        "rss_kb_end": second["rss_kb"],
        "threads_total": len(deltas),
        "main_thread": main_thread,
        "render_threads": render_threads,
        "render_thread_ticks_per_s_sum": round(
            sum(row["ticks_per_s"] for row in render_threads), 3
        ),
        "top_threads": deltas[:15],
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--duration", type=float, default=5.0)
    parser.add_argument("--out", required=True)
    args = parser.parse_args(argv)
    if args.duration <= 0:
        raise SystemExit("error: --duration must be positive")
    try:
        first = snapshot(args.pid)
        time.sleep(args.duration)
        second = snapshot(args.pid)
    except FileNotFoundError as exc:
        raise SystemExit(
            f"error: process {args.pid} is not readable: {exc}"
        ) from exc
    result = summarize(args.pid, first, second)
    text = json.dumps(result, indent=2)
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    main()
