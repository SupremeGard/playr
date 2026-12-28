# Runtime benchmark report

- Generated: 2026-12-28T15:07:27Z
- Script: `scripts/runtime_benchmark.py`
- Host: Linux 7.3.10-6-omarchy x86_64, 12 CPUs, load [4.35, 8.39, 6.4]
- Binaries:
  - `playr`: `target/release/playr` (playr 1.9.0)
  - `vistora`: `target/release/vistora`
  - `ffmpeg`: `ffmpeg` (ffmpeg version n9.1 Copyright (c) 2000-2026 the FFmpeg developers)
  - `mpv`: `mpv` (mpv v0.42.0 Copyright © 2000-2026 mpv/MPlayer/mplayer2 projects)
  - `vlc`: `vlc` (VLC version 3.0.24 Vetinari (3.0.24-0-g6de05adcba))
  - `yt_dlp`: `yt-dlp` (2026.12.14.235905)
- Fixture: 5 s 1280x720 testsrc2 + 440 Hz sine, H.264/AAC, ultrafast CRF 30; size 2966824 bytes; sha256 `5fc5a1141783cc772b33873a77ae228f752b4363d5ad6202c4c92ec371c5e737`
- Runs per scenario: 5; sample interval 0.1 s

## Results

| Scenario | Status | Key measurements | Notes |
| --- | --- | --- | --- |
| `cli-startup` | **PASS** | startup 4.22 ms (n=5, range 3.94-4.92 ms) | Measures the `--version` process startup floor, not resolver or player startup. |
| `vistora-startup-idle` | **PASS** | startup 1.603 s (n=5, range 1.564-1.655 s); idle CPU 0.000 cores (n=5, range 0.000-0.000 cores); idle peak RSS 200.4 MiB (n=5, range 200.1-200.8 MiB) | Startup is measured until the window manager reports a visible window; polling resolution is about 50 ms plus window-query latency. |
| `playback:mpv` | **PASS** | wall 5.297 s (n=5, range 5.287-5.386 s); avg CPU 0.138 cores (n=5, range 0.132-0.141 cores); peak RSS 122.5 MiB (n=5, range 122.4-122.8 MiB) | Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output. |
| `playback:vlc` | **PASS** | wall 5.176 s (n=5, range 5.137-5.209 s); avg CPU 0.091 cores (n=5, range 0.087-0.094 cores); peak RSS 101.4 MiB (n=5, range 101.3-101.4 MiB) | Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output. |
| `playback:playr-mpv` | **PASS** | wall 5.298 s (n=5, range 5.282-5.322 s); avg CPU 0.137 cores (n=5, range 0.136-0.141 cores); peak RSS 130.4 MiB (n=5, range 130.2-130.4 MiB) | Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output. |
| `playback:playr-vlc` | **PASS** | wall 5.224 s (n=5, range 5.194-5.254 s); avg CPU 0.097 cores (n=5, range 0.096-0.100 cores); peak RSS 109.0 MiB (n=5, range 108.6-109.2 MiB) | Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output. |
| `download` | **PASS** | wall 8.208 s (n=5, range 8.064-8.466 s); avg CPU 0.745 cores (n=5, range 0.738-0.750 cores); peak RSS 82.8 MiB (n=5, range 82.5-83.5 MiB); effective rate 1.950 MiB/s (n=5, range 1.890-1.980 MiB/s) | Synthetic payload is a deterministic byte pattern named payload.mp4 for transfer measurement; it is not playable media. |

## Method and limits

- Startup: wall time from spawn to process exit for `playr --version`; VISTORA startup is spawn to first visible window reported by the platform window query.
- CPU/RSS: sampled process-tree CPU time delta divided by sample elapsed time (cores, 1.0 = one fully busy core) and summed resident set size in KiB/MiB. Linux reads /proc, macOS reads ps, Windows reads PowerShell/CIM (tasklist RSS fallback).
- Playback comparison runs mpv and VLC with null/dummy video and audio outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none) on the same local fixture. It measures software decode/resource behavior, not window presentation or audio output.
- Download measurement runs the CLI link-download path against a throttled loopback HTTP server with a synthetic payload and verifies the downloaded SHA-256.
- No value is reported for a blocked or failed run. Run-to-run spread is shown as min-max; treat gaps below that spread as noise.

### cli-startup (PASS)

Wall time from spawn to exit of `playr --version` with isolated HOME/XDG. One Python subprocess measurement per run; includes process startup only, not playback.

- Note: Measures the `--version` process startup floor, not resolver or player startup.

| run | wall_ms | exit_code | timed_out | output |
| --- | --- | --- | --- | --- |
| 1 | 4.92 | 0 | False | playr 1.9.0 |
| 2 | 4.22 | 0 | False | playr 1.9.0 |
| 3 | 3.94 | 0 | False | playr 1.9.0 |
| 4 | 4.04 | 0 | False | playr 1.9.0 |
| 5 | 4.46 | 0 | False | playr 1.9.0 |

### vistora-startup-idle (PASS)

Launch VISTORA with isolated HOME/XDG; time spawn to first visible window through the platform window query; wait the settle delay; sample the process tree for idle CPU each 0.1 s over 5 s; terminate with SIGTERM/terminate (not a UI close) and remove the temporary state. CPU is process-tree ticks delta divided by elapsed sample time; RSS is summed resident memory of the process tree.

- Window detector: `hyprctl`
- Note: Startup is measured until the window manager reports a visible window; polling resolution is about 50 ms plus window-query latency.
- Note: Idle sample uses default isolated profile state; termination is a signal, not the UI close path.
- Note: macOS window detection needs Accessibility permission; Windows uses PowerShell/CIM process metrics.

| run | window_detector | startup_s | idle_cpu_cores | idle_peak_rss_mib | idle_rss_start_mib | idle_rss_end_mib | idle_sample_span_s | idle_sample_count | process_count | termination_note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | hyprctl | 1.655 | 0.0 | 200.5 | 200.5 | 200.5 | 5.03 | 41 | 1 |  |
| 2 | hyprctl | 1.595 | 0.0 | 200.1 | 200.1 | 200.1 | 5.02 | 41 | 1 |  |
| 3 | hyprctl | 1.603 | 0.0 | 200.8 | 200.8 | 200.8 | 5.03 | 41 | 1 |  |
| 4 | hyprctl | 1.564 | 0.0 | 200.3 | 200.3 | 200.3 | 5.031 | 41 | 1 |  |
| 5 | hyprctl | 1.617 | 0.0 | 200.4 | 200.4 | 200.4 | 5.003 | 40 | 1 |  |

### playback:mpv (PASS)

Run the player to completion on the same local fixture with dummy/null audio and video outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none); this is a decode/resource comparison, not a compositor presentation or audible-audio check. Sample the process tree every 0.1 s; CPU is ticks delta divided by sample time; RSS is the peak summed resident memory. Runs are interleaved across players.

- mpv direct decode with --hwdec=no --vo=null --ao=null
- Note: Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output.
- Note: playr wrappers include the playr process plus the spawned player in the process tree.

| run | wall_s | exit_code | timed_out | avg_cpu_cores | peak_rss_mib | sample_span_s | sample_count |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 5.315 | 0 | False | 0.139 | 122.5 | 5.182 | 42 |
| 2 | 5.287 | 0 | False | 0.134 | 122.5 | 5.158 | 42 |
| 3 | 5.386 | 0 | False | 0.141 | 122.8 | 5.26 | 42 |
| 4 | 5.297 | 0 | False | 0.132 | 122.4 | 5.165 | 42 |
| 5 | 5.292 | 0 | False | 0.138 | 122.7 | 5.163 | 42 |

### playback:vlc (PASS)

Run the player to completion on the same local fixture with dummy/null audio and video outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none); this is a decode/resource comparison, not a compositor presentation or audible-audio check. Sample the process tree every 0.1 s; CPU is ticks delta divided by sample time; RSS is the peak summed resident memory. Runs are interleaved across players.

- VLC direct decode with -I dummy --avcodec-hw=none --vout=dummy --aout=dummy
- Note: Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output.
- Note: playr wrappers include the playr process plus the spawned player in the process tree.

| run | wall_s | exit_code | timed_out | avg_cpu_cores | peak_rss_mib | sample_span_s | sample_count |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 5.145 | 0 | False | 0.094 | 101.4 | 5.021 | 41 |
| 2 | 5.137 | 0 | False | 0.092 | 101.4 | 5.108 | 41 |
| 3 | 5.209 | 0 | False | 0.091 | 101.4 | 5.073 | 41 |
| 4 | 5.198 | 0 | False | 0.091 | 101.3 | 5.069 | 42 |
| 5 | 5.176 | 0 | False | 0.087 | 101.4 | 5.053 | 42 |

### playback:playr-mpv (PASS)

Run the player to completion on the same local fixture with dummy/null audio and video outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none); this is a decode/resource comparison, not a compositor presentation or audible-audio check. Sample the process tree every 0.1 s; CPU is ticks delta divided by sample time; RSS is the peak summed resident memory. Runs are interleaved across players.

- playr CLI local playback wrapper with software-decoded mpv null output
- Note: Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output.
- Note: playr wrappers include the playr process plus the spawned player in the process tree.

| run | wall_s | exit_code | timed_out | avg_cpu_cores | peak_rss_mib | sample_span_s | sample_count |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 5.298 | 0 | False | 0.137 | 130.4 | 5.168 | 42 |
| 2 | 5.307 | 0 | False | 0.137 | 130.3 | 5.186 | 42 |
| 3 | 5.322 | 0 | False | 0.14 | 130.4 | 5.198 | 42 |
| 4 | 5.285 | 0 | False | 0.141 | 130.4 | 5.263 | 43 |
| 5 | 5.282 | 0 | False | 0.136 | 130.2 | 5.156 | 42 |

### playback:playr-vlc (PASS)

Run the player to completion on the same local fixture with dummy/null audio and video outputs and software decoding forced (mpv --hwdec=no, VLC --avcodec-hw=none); this is a decode/resource comparison, not a compositor presentation or audible-audio check. Sample the process tree every 0.1 s; CPU is ticks delta divided by sample time; RSS is the peak summed resident memory. Runs are interleaved across players.

- playr CLI local playback wrapper with software-decoded VLC dummy output
- Note: Decode-only: null/dummy output settings are used for both players so the comparison reflects decode/resource behavior, not window presentation or audio output.
- Note: playr wrappers include the playr process plus the spawned player in the process tree.

| run | wall_s | exit_code | timed_out | avg_cpu_cores | peak_rss_mib | sample_span_s | sample_count |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 5.205 | 0 | False | 0.097 | 108.7 | 5.076 | 41 |
| 2 | 5.244 | 0 | False | 0.096 | 108.6 | 5.117 | 41 |
| 3 | 5.254 | 0 | False | 0.098 | 109.2 | 5.126 | 42 |
| 4 | 5.224 | 0 | False | 0.1 | 109.2 | 5.096 | 42 |
| 5 | 5.194 | 0 | False | 0.097 | 109.0 | 5.069 | 41 |

### download (PASS)

Run `playr --download --to <dir> http://127.0.0.1:<port>/payload.mp4` against a loopback-only Python HTTP server with a throttled synthetic payload. The process tree (playr + yt-dlp) is sampled for CPU/RSS; the downloaded file bytes are verified against the served SHA-256. This exercises the CLI link-download path, not the embedded torrent engine or VISTORA GUI.

- Note: Synthetic payload is a deterministic byte pattern named payload.mp4 for transfer measurement; it is not playable media.
- Note: Embedded torrent downloads and VISTORA GUI download resource use require separate manual measurement (see verification checklist).

| run | wall_s | exit_code | timed_out | avg_cpu_cores | peak_rss_mib | sample_span_s | sample_count | downloaded_bytes | sha256_match | effective_mib_per_s |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 8.208 | 0 | False | 0.74 | 82.7 | 8.076 | 65 | 16777216 | True | 1.95 |
| 2 | 8.205 | 0 | False | 0.745 | 82.8 | 8.175 | 66 | 16777216 | True | 1.95 |
| 3 | 8.466 | 0 | False | 0.75 | 83.5 | 8.345 | 68 | 16777216 | True | 1.89 |
| 4 | 8.35 | 0 | False | 0.747 | 82.5 | 8.331 | 67 | 16777216 | True | 1.92 |
| 5 | 8.064 | 0 | False | 0.738 | 83.1 | 7.943 | 64 | 16777216 | True | 1.98 |

---

## Additional real-window VISTORA measurements (manual `attach` runs)

These were not part of the interleaved generated benchmark above. Each used a real isolated
VISTORA window on the native-player release with a generated fixture and `PLAYR_LOG=info`.
Raw reports are `attach-1080p.json/.md`, `attach-4k-startup.json/.md`, and
`attach-4k-steady.json/.md`; logs are under `logs/`.

| Measurement | Context | Result |
| --- | --- | --- |
| 1080p native playback steady state | `Probe Film (2026).mp4` (1280x720, 30 s, H.264/AAC), 5 s attach window after playback markers + 2 s; Wayland GPU + VAAPI (`logs/vistora-1080p-attach.log`) | 0.066 cores, peak RSS 299.4 MiB (`attach-1080p.json`); PipeWire sink input present (`sink-inputs-1080p.txt`), host sink muted |
| 4K native playback startup window | `FourK Film (2026).mp4` (3840x2160, 10 s), first 3 s after playback start; Wayland GPU + VAAPI (`logs/vistora-4k-attach.log`) | 3.646 cores, peak RSS 724.6 MiB (`attach-4k-startup.json`) — includes decoder/init transient |
| 4K native playback steady state | Same 4K playback, next 3 s window after startup transient | 0.037 cores, peak RSS 328.5 MiB (`attach-4k-steady.json`) |

Load average around these runs was roughly 3.2-4.4 on the 12-CPU shared host (see logs and
`environment.txt`). The generated benchmark ran from 15:07:27 UTC to 15:10:40 UTC with load
average 4.35/8.39/6.40 at start and 3.62/5.99/5.81 at end (`benchmark-timing.txt`). CPU/RSS
values are short sampled windows of the VISTORA process tree; they are not long-soak results
and the 4K display was 1920x1080 scaled, not a native 4K panel.

