#!/usr/bin/env python3
"""Generate the reproducible playback benchmark fixtures with ffmpeg."""

import argparse
import shlex
import subprocess
from pathlib import Path

BACKGROUND_COLOR = "0a1c30"
BAR_COLOR = "8b4513"
BEEP_HZ = 1200
AUDIO_RATE = 48000
FLASH_SECONDS = 0.2
VIEWPORT_FILENAME = "Viewport Test (2026).mp4"
ORIENTATION_FILENAME = "Orientation Test (2026).mp4"


def _num(value):
    return f"{value:g}"


def _validate(seconds, width, height, fps, label):
    if seconds <= 0:
        raise ValueError(f"{label} seconds must be positive, got {seconds}")
    if width <= 0 or height <= 0:
        raise ValueError(
            f"{label} dimensions must be positive, got {width}x{height}"
        )
    if width % 2 or height % 2:
        raise ValueError(
            f"{label} dimensions must be even for yuv420p, got {width}x{height}"
        )
    if fps <= 0:
        raise ValueError(f"{label} fps must be positive, got {fps}")


def fixture_ffmpeg_args(path, seconds=120, width=1920, height=1080, fps=30):
    _validate(seconds, width, height, fps, "fixture")
    duration = _num(seconds)
    bar_width = max(1, width // 12)
    bar_height = max(1, height // 12)
    bar_speed = max(1, width // 8)
    period_frames = max(1, round(fps))
    flash_frames = max(1, round(FLASH_SECONDS * fps))
    video_filter = (
        f"drawbox=x='mod(t*{bar_speed},iw-{bar_width})'"
        f":y='(ih-{bar_height})/2':w={bar_width}:h={bar_height}"
        f":color=0x{BAR_COLOR}:t=fill,"
        f"drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill"
        f":enable='lt(mod(n,{period_frames}),{flash_frames})'"
    )
    audio_source = (
        f"aevalsrc=exprs='if(lt(mod(t,1),{FLASH_SECONDS}),"
        f"0.5*sin(2*PI*{BEEP_HZ}*t),0)'"
        f":s={AUDIO_RATE}:d={duration}:c=stereo"
    )
    return [
        "ffmpeg",
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        f"color=c=0x{BACKGROUND_COLOR}:s={width}x{height}"
        f":r={_num(fps)}:d={duration}",
        "-f",
        "lavfi",
        "-i",
        audio_source,
        "-vf",
        video_filter,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "28",
        "-pix_fmt",
        "yuv420p",
        "-g",
        str(max(1, round(fps))),
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-ac",
        "2",
        "-ar",
        str(AUDIO_RATE),
        "-t",
        duration,
        "-movflags",
        "+faststart",
        str(path),
    ]


def orientation_ffmpeg_args(path, seconds=10, width=1920, height=1080, fps=30):
    _validate(seconds, width, height, fps, "orientation")
    duration = _num(seconds)
    video_filter = "drawbox=x=0:y=ih/2:w=iw:h=ih/2:color=green:t=fill"
    return [
        "ffmpeg",
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        f"color=c=red:s={width}x{height}:r={_num(fps)}:d={duration}",
        "-f",
        "lavfi",
        "-i",
        f"anullsrc=r={AUDIO_RATE}:cl=stereo",
        "-vf",
        video_filter,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "28",
        "-pix_fmt",
        "yuv420p",
        "-g",
        str(max(1, round(fps))),
        "-c:a",
        "aac",
        "-b:a",
        "64k",
        "-ar",
        str(AUDIO_RATE),
        "-ac",
        "2",
        "-t",
        duration,
        "-movflags",
        "+faststart",
        str(path),
    ]


def run_ffmpeg(command):
    try:
        result = subprocess.run(
            command, capture_output=True, text=True, check=False
        )
    except OSError as exc:
        raise RuntimeError(f"cannot run ffmpeg: {exc}") from exc
    if result.returncode != 0:
        detail = result.stderr.strip() or f"exit code {result.returncode}"
        raise RuntimeError(f"ffmpeg failed: {detail}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", required=True)
    parser.add_argument("--seconds", type=float, default=120.0)
    parser.add_argument("--orientation-seconds", type=float, default=10.0)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--skip-orientation", action="store_true")
    args = parser.parse_args(argv)
    try:
        out_dir = Path(args.out_dir)
        commands = [
            (
                out_dir / VIEWPORT_FILENAME,
                fixture_ffmpeg_args(
                    out_dir / VIEWPORT_FILENAME, seconds=args.seconds
                ),
            )
        ]
        if not args.skip_orientation:
            commands.append((
                out_dir / ORIENTATION_FILENAME,
                orientation_ffmpeg_args(
                    out_dir / ORIENTATION_FILENAME,
                    seconds=args.orientation_seconds,
                ),
            ))
        if not args.dry_run:
            out_dir.mkdir(parents=True, exist_ok=True)
        for path, command in commands:
            if args.dry_run:
                print(shlex.join(command))
            else:
                run_ffmpeg(command)
                print(path)
    except (RuntimeError, ValueError) as exc:
        raise SystemExit(f"error: {exc}") from exc


if __name__ == "__main__":
    main()
