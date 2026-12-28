# Runtime benchmark report

- Generated: 2026-12-28T15:11:58Z
- Script: `scripts/runtime_benchmark.py`
- Host: Linux 7.3.10-6-omarchy x86_64, 12 CPUs, load [3.27, 5.33, 5.59]
- Binaries:
  - `playr`: `target/release/playr` (playr 1.9.0)
  - `vistora`: `target/release/vistora`
  - `ffmpeg`: `ffmpeg` (ffmpeg version n9.1 Copyright (c) 2000-2026 the FFmpeg developers)
  - `mpv`: `mpv` (mpv v0.42.0 Copyright © 2000-2026 mpv/MPlayer/mplayer2 projects)
  - `vlc`: `vlc` (VLC version 3.0.24 Vetinari (3.0.24-0-g6de05adcba))
  - `yt_dlp`: `yt-dlp` (2026.12.14.235905)
- Runs per scenario: 5; sample interval 0.1 s

## Results

| Scenario | Status | Key measurements | Notes |
| --- | --- | --- | --- |
| `attach` | **PASS** | avg CPU 3.646 cores (n=1, range 3.646-3.646 cores); peak RSS 724.6 MiB (n=1, range 724.6-724.6 MiB) | Attach measurement reflects whatever the process was doing during the window; confirm playback/UI state manually. |

## Method and limits

- Startup: wall time from spawn to process exit for `playr --version`; VISTORA startup is spawn to first visible window reported by the platform window query.
- CPU/RSS: sampled process-tree CPU time delta divided by sample elapsed time (cores, 1.0 = one fully busy core) and summed resident set size in KiB/MiB. Linux reads /proc, macOS reads ps, Windows reads PowerShell/CIM (tasklist RSS fallback).
- Playback comparison runs mpv and VLC with null/dummy video and audio outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none) on the same local fixture. It measures software decode/resource behavior, not window presentation or audio output.
- Download measurement runs the CLI link-download path against a throttled loopback HTTP server with a synthetic payload and verifies the downloaded SHA-256.
- No value is reported for a blocked or failed run. Run-to-run spread is shown as min-max; treat gaps below that spread as noise.

### attach (PASS)

Attach to process 377742 and sample its process tree every 0.1 s for 3 s. Use this after starting a player or VISTORA playback manually. CPU is ticks delta divided by sample elapsed time; RSS is the peak summed resident memory.

- Note: Attach measurement reflects whatever the process was doing during the window; confirm playback/UI state manually.

| pid | sample_span_s | sample_count | avg_cpu_cores | peak_rss_mib | process_count |
| --- | --- | --- | --- | --- | --- |
| 377742 | 3.023 | 24 | 3.646 | 724.6 | 1 |
