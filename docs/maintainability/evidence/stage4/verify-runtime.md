# Runtime verification report

- Generated: 2026-12-28T14:54:41Z
- Script: `scripts/verify_runtime.py`
- Host: Linux 7.3.10-6-omarchy x86_64, Python 3.14.10, 12 CPUs
- Binaries: `playr`=target/release/playr, `ffmpeg`=ffmpeg, `ffprobe`=ffprobe, `mpv`=mpv, `yt_dlp`=yt-dlp

## Probes

| Probe | Status | Detail |
| --- | --- | --- |
| `fixture-generation` | **PASS** | fixtures generated and ffprobe dimensions match |
| `cli-help` | **PASS** | usage=True allow_adult_gate=True |
| `cli-version` | **PASS** | playr 1.9.0 |
| `cli-doctor-json` | **PASS** | history_path_isolated=True |
| `cli-history-empty` | **PASS** | entries=[] |
| `cli-continue-empty` | **PASS** | exit=2 message_present=True |
| `cli-next-empty` | **PASS** | exit=2 message_present=True |
| `cli-torrent-vpn-gate` | **PASS** | exit=2 vpn_refusal=True |
| `cli-local-print-url` | **PASS** | direct path printed |
| `cli-serve-direct` | **PASS** | lines=2 pid_line=True |
| `cli-download-dry-run` | **PASS** | dest_created=False |
| `cli-local-playback-handoff` | **PASS** | args_reach_fixture=True |
| `cli-local-external-player` | **PASS** | external player exited 0 |
| `cli-profile-scoping` | **PASS** | default=Probe Default; alpha=Probe Alpha; beta=empty |
| `cli-backup-roundtrip` | **PASS** | v2 backup exported and restored history entry |
| `cli-download-loopback` | **PASS** | loopback download SHA-256 matches the served fixture |

## Safety

- Every playr probe uses a fresh temporary HOME/XDG environment and removes it afterwards; real user state and media are never read or written.
- Fixtures are synthetic ffmpeg test patterns and SRT text. The download probe uses a loopback HTTP server on 127.0.0.1 with port 0 only.

### fixture-generation (PASS)

Generate short synthetic H.264/AAC fixtures with ffmpeg (testsrc2 + sine), write a sidecar SRT, and probe dimensions with ffprobe when available.

- Detail: fixtures generated and ffprobe dimensions match

### cli-help (PASS)

Run `playr --help` and check the usage line and documented --allow-adult gate.

- Command: `<REPO>/target/release/playr --help`
- Duration: 4.1 ms
- Detail: usage=True allow_adult_gate=True

### cli-version (PASS)

Run `playr --version` in an isolated environment.

- Command: `<REPO>/target/release/playr --version`
- Duration: 3.1 ms
- Detail: playr 1.9.0

### cli-doctor-json (PASS)

Run `playr doctor --json` with isolated HOME/XDG and parse the JSON report.

- Command: `<REPO>/target/release/playr doctor --json`
- Duration: 1508.4 ms
- Detail: history_path_isolated=True

### cli-history-empty (PASS)

Run `playr history --json` with isolated state and verify an empty list.

- Command: `<REPO>/target/release/playr history --json`
- Duration: 5.3 ms
- Detail: entries=[]

### cli-continue-empty (PASS)

Run `playr --continue` with isolated empty state; expect the documented usage error.

- Command: `<REPO>/target/release/playr --continue`
- Duration: 25.3 ms
- Detail: exit=2 message_present=True

### cli-next-empty (PASS)

Run `playr --next` with isolated empty state; expect the documented usage error.

- Command: `<REPO>/target/release/playr --next`
- Duration: 25.0 ms
- Detail: exit=2 message_present=True

### cli-torrent-vpn-gate (PASS)

Run a synthetic magnet with a missing --vpn-iface; verify the fail-closed VPN refusal before any transfer.

- Command: `<REPO>/target/release/playr --vpn-iface verify-no-such-vpn0 magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567`
- Duration: 25.6 ms
- Detail: exit=2 vpn_refusal=True

### cli-local-print-url (PASS)

Run `playr --no-ytdlp --print-url <fixture>`; expect the local path on stdout without a player.

- Command: `<REPO>/target/release/playr --no-ytdlp --print-url '<TMP>/fixtures/Probe Film (2026).mp4'`
- Duration: 25.4 ms
- Detail: direct path printed

### cli-serve-direct (PASS)

Run `playr --no-ytdlp --serve <fixture>`; direct targets print the path and PID and exit.

- Command: `<REPO>/target/release/playr --no-ytdlp --serve '<TMP>/fixtures/Probe Film (2026).mp4'`
- Duration: 25.5 ms
- Detail: lines=2 pid_line=True

### cli-download-dry-run (PASS)

Run `playr --dry-run --download --to <absent-dir> https://example.com/video.mp4`; expect the yt-dlp plan and no destination.

- Command: `<REPO>/target/release/playr --dry-run --download --to <TMP>/dry-destination https://example.com/video.mp4`
- Duration: 24.9 ms
- Detail: dest_created=False

### cli-local-playback-handoff (PASS)

Run `playr --no-ytdlp --player '<python> <stub>' <fixture>` with a stub player that records argv.

- Command: `<REPO>/target/release/playr --no-ytdlp --player '/usr/bin/python3 <TMP>/fixtures/verify_player.py' '<TMP>/fixtures/Probe Film (2026).mp4'`
- Duration: 74.7 ms
- Detail: args_reach_fixture=True

### cli-local-external-player (PASS)

Run playr local playback handoff to real mpv with null audio/video for one second.

- Command: `<REPO>/target/release/playr --no-ytdlp --player '/usr/bin/mpv --no-config --really-quiet --no-terminal --vo=null --ao=null --length=1' '<TMP>/fixtures/Probe Film (2026).mp4'`
- Duration: 1266.7 ms
- Detail: external player exited 0

### cli-profile-scoping (PASS)

Seed isolated history files for the default profile and profile `alpha`, then run `playr history --json` for default, alpha, and beta to verify profile scoping.

- Detail: default=Probe Default; alpha=Probe Alpha; beta=empty

### cli-backup-roundtrip (PASS)

Seed isolated history, export a v2 backup, import it into a fresh isolated state, and verify the restored history entry.

- Detail: v2 backup exported and restored history entry

### cli-download-loopback (PASS)

Serve the generated fixture from a loopback-only Python HTTP server and run `playr --download --to <tmp> http://127.0.0.1:<port>/...`; verify the downloaded file's SHA-256 matches the served fixture.

- Command: `<REPO>/target/release/playr --download --to <TMP>/download/out http://127.0.0.1:41757/Probe%20Film%20%282026%29.mp4`
- Duration: 6225.7 ms
- Detail: loopback download SHA-256 matches the served fixture
