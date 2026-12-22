#!/usr/bin/env python3
"""Probe A/V sync by sampling video pixels with grim and monitor audio with parec."""

import argparse
import json
import math
import signal
import statistics
import struct
import subprocess
import tempfile
import threading
import time
from pathlib import Path

MONITOR = "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor"
RATE = 48000
CHANNELS = 2
FRAME_BYTES = 4 * CHANNELS
BEEP_HZ = 1200.0
BLOCK = 480
HOP = 240
RATIO_THRESHOLD = 0.20
ENERGY_GATE_FRACTION = 1e-3
BRIGHT_THRESHOLD = 128.0
PAIR_WINDOW = 0.5


def parse_ppm_pixel(path):
    data = Path(path).read_bytes()
    if not data.startswith(b"P6"):
        raise ValueError(f"unexpected ppm header: {data[:16]!r}")
    fields = []
    index = 2
    while len(fields) < 3:
        while index < len(data) and data[index] in b" \t\r\n":
            index += 1
        if index >= len(data):
            raise ValueError("truncated ppm header")
        if data[index:index + 1] == b"#":
            while index < len(data) and data[index] not in b"\r\n":
                index += 1
            continue
        start = index
        while index < len(data) and data[index] not in b" \t\r\n":
            index += 1
        token = data[start:index]
        try:
            fields.append(int(token))
        except ValueError:
            raise ValueError(f"invalid ppm header field: {token!r}") from None
    index += 1
    width, height, maxval = fields
    if width <= 0 or height <= 0 or width * height != 1 or maxval != 255:
        raise ValueError(f"unexpected ppm geometry: {fields}")
    pixel = data[index:index + 3]
    if len(pixel) != 3:
        raise ValueError("truncated ppm pixel")
    r, g, b = pixel
    luma = 0.2126 * r + 0.7152 * g + 0.0722 * b
    return (r, g, b), luma


def threshold_crossings(series, threshold):
    onsets = []
    prev_t = prev_value = None
    for t, value in series:
        if prev_value is not None and prev_value < threshold <= value:
            span = value - prev_value
            frac = (threshold - prev_value) / span if span > 0 else 0.0
            onsets.append(prev_t + frac * (t - prev_t))
        prev_t, prev_value = t, value
    return onsets


def detect_video_onsets(samples):
    return threshold_crossings(
        [(t, luma) for t, _rgb, luma in samples], BRIGHT_THRESHOLD
    )


def goertzel_ratio(samples, freq, rate=RATE):
    n = len(samples)
    if n == 0 or rate <= 0:
        return 0.0
    energy = sum(x * x for x in samples)
    if energy <= 1e-30:
        return 0.0
    w = 2.0 * math.pi * freq / rate
    coeff = 2.0 * math.cos(w)
    s0 = s1 = s2 = 0.0
    for x in samples:
        s0 = x + coeff * s1 - s2
        s2 = s1
        s1 = s0
    mag2 = s1 * s1 + s2 * s2 - coeff * s1 * s2
    if mag2 < 0.0:
        mag2 = 0.0
    return 2.0 * mag2 / (n * energy)


def analyze_audio_mono(mono, rate=RATE, freq=BEEP_HZ):
    windows = []
    for start in range(0, max(0, len(mono) - BLOCK + 1), HOP):
        window = mono[start:start + BLOCK]
        energy = sum(x * x for x in window) / len(window)
        windows.append((start, window, energy))
    max_energy = max((energy for _start, _window, energy in windows), default=0.0)
    gate = max_energy * ENERGY_GATE_FRACTION
    ratios = []
    for start, window, energy in windows:
        center_t = (start + BLOCK / 2.0) / rate
        gated = energy >= gate and energy > 1e-30
        ratio = goertzel_ratio(window, freq, rate) if gated else 0.0
        ratios.append((center_t, ratio))
    return {
        "onsets": threshold_crossings(ratios, RATIO_THRESHOLD),
        "ratios": ratios,
        "max_block_energy": max_energy,
        "energy_gate": gate,
    }


def detect_audio_onsets(mono, rate=RATE, freq=BEEP_HZ):
    return analyze_audio_mono(mono, rate, freq)["onsets"]


def audio_timestamp_model(chunks):
    xs = [byte_offset / FRAME_BYTES for byte_offset, _chunk, _arrival in chunks]
    ys = [arrival for _offset, _chunk, arrival in chunks]
    n = len(xs)
    if n < 2:
        raise RuntimeError(f"parec returned too few chunks: {n}")
    mean_x = statistics.fmean(xs)
    mean_y = statistics.fmean(ys)
    sxx = sum((x - mean_x) ** 2 for x in xs)
    if sxx == 0:
        raise RuntimeError("parec chunks do not span any frames")
    sxy = sum((x - mean_x) * (y - mean_y) for x, y in zip(xs, ys))
    slope = sxy / sxx
    intercept = mean_y - slope * mean_x
    return slope, intercept


def pair_onsets(video_onsets, audio_onsets):
    pairs = []
    used_audio = set()
    for video_onset in video_onsets:
        candidates = [
            (abs(video_onset - audio_onset), index, audio_onset)
            for index, audio_onset in enumerate(audio_onsets)
            if index not in used_audio
            and abs(video_onset - audio_onset) <= PAIR_WINDOW
        ]
        if not candidates:
            continue
        _distance, index, audio_onset = min(candidates)
        used_audio.add(index)
        pairs.append({
            "video_onset_s": round(video_onset, 6),
            "audio_onset_s": round(audio_onset, 6),
            "offset_ms": round((video_onset - audio_onset) * 1000.0, 3),
        })
    return pairs


def summarize(pairs):
    if not pairs:
        return {"count": 0}
    offsets = [pair["offset_ms"] for pair in pairs]
    return {
        "count": len(offsets),
        "mean_ms": round(statistics.fmean(offsets), 3),
        "median_ms": round(statistics.median(offsets), 3),
        "min_ms": round(min(offsets), 3),
        "max_ms": round(max(offsets), 3),
        "spread_ms": round(max(offsets) - min(offsets), 3),
        "stdev_ms": round(statistics.stdev(offsets), 3) if len(offsets) > 1 else 0.0,
    }


def decode_mono(chunks):
    mono = []
    for _offset, chunk, _arrival in chunks:
        count = len(chunk) // FRAME_BYTES
        vals = struct.unpack(f"<{count * CHANNELS}f", chunk)
        for i in range(count):
            mono.append(0.5 * (vals[2 * i] + vals[2 * i + 1]))
    return mono


class AudioCapture:
    def __init__(self, monitor):
        self.monitor = monitor
        self.cmd = [
            "parec",
            f"--device={monitor}",
            "--raw",
            "--format=float32le",
            f"--rate={RATE}",
            f"--channels={CHANNELS}",
            "--latency-msec=10",
        ]
        self.chunk_bytes = FRAME_BYTES * 240
        self.chunks = []
        self.proc = None
        self.thread = None
        self.error = None
        self.stderr = ""
        self.stderr_file = None
        self.stopping = False

    def _read_loop(self):
        total = 0
        try:
            while True:
                buf = bytearray()
                while len(buf) < self.chunk_bytes:
                    part = self.proc.stdout.read(self.chunk_bytes - len(buf))
                    if not part:
                        return
                    buf.extend(part)
                t_arrival = time.monotonic()
                self.chunks.append((total, bytes(buf), t_arrival))
                total += len(buf)
        except Exception as exc:
            self.error = repr(exc)

    def start(self):
        self.stderr_file = tempfile.TemporaryFile()
        try:
            self.proc = subprocess.Popen(
                self.cmd,
                stdout=subprocess.PIPE,
                stderr=self.stderr_file,
            )
        except OSError as exc:
            self.stderr_file.close()
            self.stderr_file = None
            raise RuntimeError(f"cannot start parec: {exc}") from exc
        self.thread = threading.Thread(target=self._read_loop, daemon=True)
        self.thread.start()

    def check(self):
        if self.error is not None:
            raise RuntimeError(f"parec reader failed: {self.error}")
        if self.proc is not None and self.proc.poll() is not None and not self.stopping:
            self._read_stderr()
            detail = self.stderr or f"exit code {self.proc.returncode}"
            raise RuntimeError(
                f"parec exited early for monitor {self.monitor}: {detail}"
            )

    def _read_stderr(self):
        if self.stderr_file is None:
            return
        try:
            self.stderr_file.flush()
            self.stderr_file.seek(0)
            self.stderr = self.stderr_file.read().decode(
                errors="replace"
            ).strip()
        except (OSError, ValueError):
            pass

    def stop(self):
        self.stopping = True
        if self.proc is not None and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=1.0)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        if self.thread is not None:
            self.thread.join(timeout=1.0)
        self._read_stderr()
        if self.stderr_file is not None:
            self.stderr_file.close()
            self.stderr_file = None


def capture_video_samples(point, duration, interval, tmp_ppm, audio=None, csv_path=None):
    x, y = point
    geometry = f"{x},{y} 1x1"
    samples = []
    start = time.monotonic()
    csv_file = open(csv_path, "w", encoding="utf-8") if csv_path else None
    try:
        if csv_file is not None:
            csv_file.write("t_mono,luma,r,g,b\n")
        while True:
            t_before = time.monotonic()
            if t_before - start >= duration:
                break
            if audio is not None:
                audio.check()
            try:
                proc = subprocess.run(
                    ["grim", "-g", geometry, "-t", "ppm", str(tmp_ppm)],
                    capture_output=True,
                    text=True,
                    timeout=2.0,
                )
            except FileNotFoundError as exc:
                raise RuntimeError("grim not found; install grim") from exc
            except subprocess.TimeoutExpired as exc:
                raise RuntimeError("grim timed out") from exc
            t_arrival = time.monotonic()
            if proc.returncode != 0:
                detail = proc.stderr.strip() or f"exit code {proc.returncode}"
                raise RuntimeError(f"grim failed: {detail}")
            rgb, luma = parse_ppm_pixel(tmp_ppm)
            samples.append((t_arrival, rgb, luma))
            if csv_file is not None:
                csv_file.write(
                    f"{t_arrival:.6f},{luma:.3f},{rgb[0]},{rgb[1]},{rgb[2]}\n"
                )
            elapsed = time.monotonic() - t_before
            remaining = interval - elapsed
            if remaining > 0:
                time.sleep(remaining)
    finally:
        if csv_file is not None:
            csv_file.close()
    return samples


def run_probe(
    x,
    y,
    duration=8.0,
    interval=0.018,
    monitor=MONITOR,
    beep_freq=BEEP_HZ,
    raw_out=None,
):
    if duration <= 0:
        raise ValueError("--duration must be positive")
    if interval <= 0:
        raise ValueError("--interval must be positive")
    if beep_freq <= 0:
        raise ValueError("--beep-freq must be positive")
    raw_dir = Path(raw_out) if raw_out else None
    if raw_dir is not None:
        raw_dir.mkdir(parents=True, exist_ok=True)
    video_csv = raw_dir / "video.csv" if raw_dir is not None else None
    audio_csv = raw_dir / "audio.csv" if raw_dir is not None else None
    with tempfile.TemporaryDirectory(prefix="av_sync_probe_") as tmp_dir:
        tmp_ppm = Path(tmp_dir) / "sample.ppm"
        audio = AudioCapture(monitor)
        base = time.monotonic()
        audio.start()
        try:
            samples = capture_video_samples(
                (x, y),
                duration,
                interval,
                tmp_ppm,
                audio=audio,
                csv_path=video_csv,
            )
        finally:
            probe_end = time.monotonic()
            audio.stop()
        if audio.error is not None:
            raise RuntimeError(f"parec reader failed: {audio.error}")
        if audio.proc is not None and audio.proc.returncode not in (
            0,
            -signal.SIGTERM,
        ):
            detail = audio.stderr or f"exit code {audio.proc.returncode}"
            raise RuntimeError(f"parec failed for monitor {monitor}: {detail}")
        chunks = audio.chunks
        if len(chunks) < 2:
            detail = f": {audio.stderr}" if audio.stderr else ""
            raise RuntimeError(
                f"parec returned too few chunks ({len(chunks)}) for monitor "
                f"{monitor}{detail}"
            )
        if not samples:
            raise RuntimeError("grim returned no video samples")
        slope, intercept = audio_timestamp_model(chunks)
        video_onsets_abs = detect_video_onsets(samples)
        mono = decode_mono(chunks)
        audio_analysis = analyze_audio_mono(mono, RATE, beep_freq)
        audio_ratios_abs = [
            (slope * (t * RATE) + intercept, ratio)
            for t, ratio in audio_analysis["ratios"]
        ]
        audio_onsets_abs = [
            slope * (t * RATE) + intercept
            for t in audio_analysis["onsets"]
        ]
        if audio_csv is not None:
            with open(audio_csv, "w", encoding="utf-8") as handle:
                handle.write("center_t_mono,ratio\n")
                for t, ratio in audio_ratios_abs:
                    handle.write(f"{t:.6f},{ratio:.6f}\n")
        video_onsets = [t - base for t in video_onsets_abs]
        audio_onsets = [t - base for t in audio_onsets_abs]
        pairs = pair_onsets(video_onsets, audio_onsets)
        stats = summarize(pairs)
        luma_values = [luma for _t, _rgb, luma in samples]
        observed_interval_ms = (
            round(
                1000.0
                * (samples[-1][0] - samples[0][0])
                / (len(samples) - 1),
                3,
            )
            if len(samples) > 1
            else None
        )
        capture_rate_hz = (
            (chunks[-1][0] + len(chunks[-1][1]))
            / FRAME_BYTES
            / (chunks[-1][2] - chunks[0][2])
            if chunks[-1][2] > chunks[0][2]
            else None
        )
        audio_stats = {
            "chunks": len(chunks),
            "frames": len(mono),
            "slope_s_per_frame": slope,
            "intercept_mono": intercept,
            "first_chunk_mono": chunks[0][2],
            "last_chunk_mono": chunks[-1][2],
            "max_block_energy": audio_analysis["max_block_energy"],
            "energy_gate": audio_analysis["energy_gate"],
            "energy_gate_fraction": ENERGY_GATE_FRACTION,
            "capture_rate_hz": capture_rate_hz,
        }
        return {
            "point": [x, y],
            "duration_s": duration,
            "sample_interval_s": interval,
            "probe_start_mono": base,
            "probe_end_mono": probe_end,
            "monitor": monitor,
            "duration": duration,
            "video_samples": len(samples),
            "video_bright_onsets": [round(t, 6) for t in video_onsets],
            "audio_onsets": [round(t, 6) for t in audio_onsets],
            "video": {
                "samples": len(samples),
                "observed_interval_ms": observed_interval_ms,
                "min_luma": round(min(luma_values), 3) if luma_values else None,
                "max_luma": round(max(luma_values), 3) if luma_values else None,
                "onsets_s": [round(t, 6) for t in video_onsets],
            },
            "audio": {
                "onsets_s": [round(t, 6) for t in audio_onsets],
                "stats": audio_stats,
            },
            "pair_window_s": PAIR_WINDOW,
            "pairs": pairs,
            "stats": stats,
            "offset_mean_ms": stats.get("mean_ms"),
            "offset_median_ms": stats.get("median_ms"),
            "offset_min_ms": stats.get("min_ms"),
            "offset_max_ms": stats.get("max_ms"),
            "offset_spread_ms": stats.get("spread_ms"),
            "offset_convention": (
                "video_onset_minus_audio_onset_ms; positive means video appears "
                "late relative to audio"
            ),
            "detection": {
                "beep_hz": beep_freq,
                "goertzel_block": BLOCK,
                "goertzel_hop": HOP,
                "goertzel_ratio_threshold": RATIO_THRESHOLD,
                "bright_threshold": BRIGHT_THRESHOLD,
                "video_time": (
                    "arrival monotonic time after grim exits, threshold crossing "
                    "interpolated"
                ),
                "audio_time": (
                    "OLS arrival-time model over parec chunks, absolute monotonic "
                    "time; frame = byte offset / 8; Goertzel block center, ratio "
                    "crossing interpolated"
                ),
                "concurrent": True,
            },
        }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--x", type=int, required=True, help="logical screen x")
    parser.add_argument("--y", type=int, required=True, help="logical screen y")
    parser.add_argument("--duration", type=float, default=8.0)
    parser.add_argument("--interval", type=float, default=0.018)
    parser.add_argument("--monitor", default=MONITOR)
    parser.add_argument("--beep-freq", type=float, default=BEEP_HZ)
    parser.add_argument(
        "--raw-out",
        help="directory for raw video and audio CSV samples",
    )
    parser.add_argument("--out", help="path to write the probe JSON")
    args = parser.parse_args(argv)
    try:
        result = run_probe(
            args.x,
            args.y,
            duration=args.duration,
            interval=args.interval,
            monitor=args.monitor,
            beep_freq=args.beep_freq,
            raw_out=args.raw_out,
        )
    except (RuntimeError, ValueError) as exc:
        raise SystemExit(f"error: {exc}") from exc
    text = json.dumps(result, indent=2)
    if args.out:
        out_path = Path(args.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    main()
