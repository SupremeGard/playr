use std::io;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::Command;
#[cfg(unix)]
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::error::Error;

use super::commands::{Probe, YtDlp, parse_probe_urls};
use super::output::join_reader;
#[cfg(unix)]
use super::output::{StderrMode, WaitPolicy, run_child, run_spawned, run_streaming};
use super::pump::{
    MAX_CAPTURED_STDERR, StderrPump, is_outdated, outdated_line, segment_is_outdated,
};

#[test]
fn outdated_markers_are_case_insensitive() {
    assert!(is_outdated(
        "WARNING: You are using an outdated version of yt-dlp"
    ));
    assert!(is_outdated("Please update yt-dlp to the latest version"));
    assert!(is_outdated("ERROR: please UPDATE now"));
    assert!(!is_outdated("ERROR: Unsupported URL: https://x"));
    assert!(!is_outdated(""));
    assert_eq!(
        outdated_line("noise\nPlease update yt-dlp\nother").as_deref(),
        Some("Please update yt-dlp")
    );
}

#[test]
fn pump_forwards_cr_progress_immediately() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"[download]  42.0% of 10MiB\r", &mut sink);
    assert_eq!(sink, b"[download]  42.0% of 10MiB\r");
    pump.feed(b"[download] 100.0% of 10MiB\n", &mut sink);
    assert_eq!(
        sink,
        b"[download]  42.0% of 10MiB\r[download] 100.0% of 10MiB\n"
    );
    let (captured, _outdated_segment) = pump.finish(&mut sink);
    assert_eq!(captured, sink);
}

#[test]
fn pump_holds_back_outdated_segments_split_across_feeds() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"WARNING: You are using an out", &mut sink);
    pump.feed(b"dated version of yt-dlp. Please update.\n", &mut sink);
    pump.feed(b"[download] healed progress\n", &mut sink);
    let (captured, _outdated_segment) = pump.finish(&mut sink);
    assert_eq!(sink, b"[download] healed progress\n");
    assert!(String::from_utf8_lossy(&captured).contains("outdated version"));
}

#[test]
fn pump_captures_everything_and_flushes_unterminated_tail() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"ERROR: HTTP Error 403: Forbidden", &mut sink);
    assert!(sink.is_empty(), "no delimiter yet, nothing forwarded");
    let (captured, _outdated_segment) = pump.finish(&mut sink);
    assert_eq!(sink, b"ERROR: HTTP Error 403: Forbidden");
    assert_eq!(captured, sink);
}

#[test]
fn segment_outdated_match_is_case_insensitive() {
    assert!(segment_is_outdated(b"ERROR: PLEASE UPDATE now\n"));
    assert!(segment_is_outdated(b"OutDated yt-dlp\n"));
    assert!(!segment_is_outdated(b"[download] 100%\n"));
}

#[test]
fn pump_retains_first_outdated_segment_after_capture_drains_past_cap() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(
        b"WARNING: You are using an outdated version of yt-dlp\n",
        &mut sink,
    );
    let mut progress = vec![b'x'; 1024];
    progress.push(b'\n');
    for _ in 0..300 {
        pump.feed(&progress, &mut sink);
    }
    let (captured, outdated_segment) = pump.finish(&mut sink);
    assert!(
        captured.len() <= MAX_CAPTURED_STDERR,
        "capture grew to {} bytes",
        captured.len()
    );
    assert!(
        !String::from_utf8_lossy(&captured).contains("outdated version"),
        "outdated segment drained from the bounded capture"
    );
    assert_eq!(
        outdated_segment.as_deref(),
        Some("WARNING: You are using an outdated version of yt-dlp")
    );
}

#[test]
fn pump_retains_only_first_outdated_segment() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"WARNING: outdated version (first)\n", &mut sink);
    pump.feed(b"WARNING: Please update yt-dlp (second)\n", &mut sink);
    let (_captured, outdated_segment) = pump.finish(&mut sink);
    assert_eq!(
        outdated_segment.as_deref(),
        Some("WARNING: outdated version (first)")
    );
}

#[test]
fn pump_returns_no_outdated_segment_when_none_was_held_back() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"[download] 100.0% of 10MiB\n", &mut sink);
    let (_captured, outdated_segment) = pump.finish(&mut sink);
    assert_eq!(outdated_segment, None);
}

#[test]
fn pump_retained_outdated_segment_has_no_trailing_cr_or_lf() {
    let mut pump = StderrPump::default();
    let mut sink: Vec<u8> = Vec::new();
    pump.feed(b"WARNING: outdated version of yt-dlp\r", &mut sink);
    pump.feed(b"Please update yt-dlp\r\n", &mut sink);
    let (_captured, outdated_segment) = pump.finish(&mut sink);
    assert_eq!(
        outdated_segment.as_deref(),
        Some("WARNING: outdated version of yt-dlp")
    );
    assert!(!outdated_segment.unwrap().ends_with(['\r', '\n']));
}

#[test]
fn parse_probe_urls_handles_zero_one_and_many_lines() {
    assert_eq!(parse_probe_urls(""), Vec::<String>::new());
    assert_eq!(parse_probe_urls("\n  \n\n"), Vec::<String>::new());
    assert_eq!(
        parse_probe_urls("https://cdn.example.com/a.mp4\n"),
        ["https://cdn.example.com/a.mp4"]
    );
    assert_eq!(
        parse_probe_urls(
            "  https://cdn.example.com/video.mp4  \n\nhttps://cdn.example.com/audio.m4a\n"
        ),
        [
            "https://cdn.example.com/video.mp4",
            "https://cdn.example.com/audio.m4a"
        ]
    );
    assert_eq!(
        Probe::Merge(vec![
            "https://cdn.example.com/video.mp4".to_string(),
            "https://cdn.example.com/audio.m4a".to_string(),
        ]),
        Probe::Merge(vec![
            "https://cdn.example.com/video.mp4".to_string(),
            "https://cdn.example.com/audio.m4a".to_string(),
        ])
    );
}

#[test]
fn with_bin_swaps_only_the_executable() {
    let ytdlp = YtDlp::new("yt-dlp", vec!["--cookies-from-browser".to_string()]);
    let swapped = ytdlp.with_bin("/data/playr/tools/yt-dlp");
    assert_eq!(swapped.bin(), "/data/playr/tools/yt-dlp");
    assert_eq!(ytdlp.bin(), "yt-dlp");
}

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::io::Write as _;

    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn script writer");
    {
        let mut stdin = writer.stdin.take().expect("script writer stdin");
        stdin
            .write_all(body.as_bytes())
            .expect("write fixture script");
    }
    assert!(
        writer.wait().expect("wait script writer").success(),
        "script writer failed"
    );
}

#[cfg(unix)]
fn script_command(bin: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg(bin);
    command
}

#[cfg(unix)]
fn fake_ytdlp(label: &str, body: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("playr-ytdlp-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create fake dir");
    let bin = dir.join("fake-ytdlp");
    write_executable_script(&bin, &format!("#!/bin/sh\n{body}"));
    (dir, bin)
}

#[cfg(unix)]
#[test]
fn hung_probe_and_formats_are_killed_at_deadline() {
    let (dir, bin) = fake_ytdlp("hung-capture", "exec sleep 10\n");
    let ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new())
        .with_limits(Duration::from_millis(100), Duration::from_secs(5));

    let started = Instant::now();
    let error = ytdlp
        .probe_with_selector("https://example.com/watch/1", "best")
        .expect_err("hung probe must time out");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "probe timeout took {:?}",
        started.elapsed()
    );

    let started = Instant::now();
    let error = ytdlp
        .formats("https://example.com/watch/1")
        .expect_err("hung formats must time out");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "formats timeout took {:?}",
        started.elapsed()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn streaming_kills_silently_stalled_child_by_inactivity() {
    let (dir, bin) = fake_ytdlp("stream-stall", "printf 'start\\n'\nexec sleep 10\n");
    let mut command = script_command(&bin);
    let started = Instant::now();
    let error = run_streaming(&mut command, Duration::from_millis(120))
        .expect_err("stalled stream must time out");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "inactivity timeout took {:?}",
        started.elapsed()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn streaming_survives_activity_past_inactivity_window() {
    let body = r#"
i=0
while [ "$i" -lt 20 ]; do
printf 'progress\n'
i=$((i + 1))
sleep 0.02
done
"#;
    let (dir, bin) = fake_ytdlp("stream-active", body);
    let mut command = script_command(&bin);
    let output = run_streaming(&mut command, Duration::from_millis(200))
        .expect("actively progressing stream must not time out");
    assert!(output.status.success(), "{}", output.status);
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("progress"),
        "stdout must still be captured"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn process_exists(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run kill -0")
        .success()
}

#[cfg(unix)]
fn descendant_script(dir: &Path, label: &str, pid_file: &Path) -> Command {
    let bin = dir.join(label);
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$$\" > '{}'\nsleep 1 &\nexit 0\n",
            pid_file.display()
        ),
    )
    .expect("write fake yt-dlp");
    script_command(&bin)
}

#[cfg(unix)]
fn spawn_piped_child(pid_file: &Path, pipe_stdout: bool) -> Child {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(format!(
        "printf '%s\\n' $$ > '{}'; exec sleep 10",
        pid_file.display()
    ));
    if pipe_stdout {
        command.stdout(Stdio::piped());
    } else {
        command.stderr(Stdio::piped());
    }
    let child = command.spawn().expect("spawn piped child");
    let deadline = Instant::now() + Duration::from_secs(2);
    while !pid_file.exists() {
        assert!(Instant::now() < deadline, "child did not write pid file");
        std::thread::sleep(Duration::from_millis(5));
    }
    child
}

#[cfg(unix)]
#[test]
fn deadline_returns_when_descendant_holds_pipes_and_reaps_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("child.pid");
    let mut command = descendant_script(dir.path(), "fake-yt-dlp", &pid_file);
    let started = Instant::now();
    let error = run_child(
        &mut command,
        WaitPolicy::Deadline(Duration::from_millis(150)),
        StderrMode::Capture,
    )
    .expect_err("descendant holding pipes must still time out");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
        "{error:?}"
    );
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "deadline timeout took {:?}",
        started.elapsed()
    );
    let pid = std::fs::read_to_string(&pid_file).expect("child pid file");
    assert!(
        !process_exists(pid.trim()),
        "direct child {} remained",
        pid.trim()
    );
}

#[cfg(unix)]
#[test]
fn streaming_returns_when_descendant_holds_pipes_and_reaps_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("child.pid");
    let mut command = descendant_script(dir.path(), "fake-yt-dlp", &pid_file);
    let started = Instant::now();
    let error = run_streaming(&mut command, Duration::from_millis(120))
        .expect_err("descendant holding pipes must still stall out");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
        "{error:?}"
    );
    assert!(error.to_string().contains("stalled"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "inactivity timeout took {:?}",
        started.elapsed()
    );
    let pid = std::fs::read_to_string(&pid_file).expect("child pid file");
    assert!(
        !process_exists(pid.trim()),
        "direct child {} remained",
        pid.trim()
    );
}

#[cfg(unix)]
#[test]
fn streaming_rejects_oversized_stdout() {
    let (dir, bin) = fake_ytdlp("stream-cap", "yes x | head -c 1100000\n");
    let mut command = script_command(&bin);
    let error = run_streaming(&mut command, Duration::from_secs(5))
        .expect_err("oversized stdout must fail");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
        "{error:?}"
    );
    assert!(error.to_string().contains("stdout"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn spawn_reader_failure_reaps_child_and_detaches_started_reader() {
    for (label, pipe_stdout, expected) in [
        ("stdout", false, "stdout was piped but missing"),
        ("stderr", true, "stderr was piped but missing"),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let pid_file = dir.path().join(format!("child-{label}.pid"));
        let child = spawn_piped_child(&pid_file, pipe_stdout);
        let started = Instant::now();
        let error = run_spawned(
            child,
            WaitPolicy::Deadline(Duration::from_secs(5)),
            StderrMode::Capture,
        )
        .expect_err("missing reader pipe must fail setup");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::Other),
            "{error:?}"
        );
        assert!(error.to_string().contains(expected), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "reader setup failure took {:?}",
            started.elapsed()
        );
        let pid = std::fs::read_to_string(&pid_file).expect("child pid file");
        assert!(!process_exists(pid.trim()), "child {} remained", pid.trim());
    }
}

#[cfg(unix)]
#[test]
fn probe_and_formats_reject_oversized_stdout() {
    let (dir, bin) = fake_ytdlp("capture-cap", "yes x | head -c 1100000\n");
    let ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());

    let error = ytdlp
        .probe_with_selector("https://example.com/watch/1", "best")
        .expect_err("oversized probe stdout must fail");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
        "{error:?}"
    );

    let error = ytdlp
        .formats("https://example.com/watch/1")
        .expect_err("oversized formats stdout must fail");
    assert!(
        matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
        "{error:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn probe_outdated_failure_surfaces_outdated_line() {
    let (dir, bin) = fake_ytdlp(
        "probe-outdated",
        "echo 'WARNING: You are using an outdated version of yt-dlp' >&2\n\
         echo 'ERROR: extractor unavailable' >&2\nexit 1\n",
    );
    let ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());

    let error = ytdlp
        .probe_with_selector("https://example.com/watch/1", "best")
        .expect_err("outdated probe must fail");
    assert!(
        matches!(&error, Error::YtDlpFailed { detail } if detail.contains("outdated version")),
        "{error:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pump_keeps_bounded_tail_after_many_progress_segments() {
    let mut pump = StderrPump::default();
    let mut sink = io::sink();
    let mut progress = vec![b'x'; 1024];
    progress.push(b'\n');
    let started = Instant::now();
    for _ in 0..20_000 {
        pump.feed(&progress, &mut sink);
    }
    let (captured, outdated_segment) = pump.finish(&mut sink);
    assert!(
        captured.len() <= MAX_CAPTURED_STDERR,
        "capture grew to {} bytes",
        captured.len()
    );
    assert!(captured.ends_with(&progress), "tail segment must be kept");
    assert_eq!(outdated_segment, None);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "pump trimming took {:?}",
        started.elapsed()
    );
}

#[test]
fn pump_thread_join_failure_is_reported() {
    let (tx, rx) = std::sync::mpsc::channel::<io::Result<(Vec<u8>, Option<String>)>>();
    drop(tx);
    let handle = std::thread::spawn(|| panic!("simulated stderr pump panic"));
    let error = join_reader(handle, None, &rx, "stderr")
        .expect_err("join failure must surface as an error");
    assert!(matches!(&error, Error::Io(_)), "{error:?}");
    assert!(
        error.to_string().contains("stderr reader panicked"),
        "{error}"
    );
}

fn assert_target_after_separator(command: &Command, target: &str) {
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.len() >= 2 && args[args.len() - 2] == "--" && args[args.len() - 1] == target,
        "target not separated by `--`: {args:?}"
    );
}

#[test]
fn ytdlp_commands_separate_option_like_targets_with_end_of_options() {
    let ytdlp = YtDlp::new("yt-dlp", Vec::new());
    let target = "-dash-target";
    let spec = crate::media::FormatSpec::default();
    let selector = spec.merge();
    let dir = Path::new("/tmp");

    for command in [
        ytdlp.probe_command(target, &selector),
        ytdlp.formats_command(target),
        ytdlp.download_command(target, &selector, dir),
        ytdlp.fetch_command(target, &selector, dir),
    ] {
        assert_target_after_separator(&command, target);
    }
    assert_target_after_separator(&ytdlp.stream_command(target, &spec), target);
}

#[test]
fn download_command_requests_line_buffered_progress_and_final_path() {
    let ytdlp = YtDlp::new("yt-dlp", Vec::new());
    let spec = crate::media::FormatSpec::default();
    let command = ytdlp.download_command(
        "https://example.com/video",
        &spec.merge(),
        Path::new("/tmp"),
    );
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.iter().any(|arg| arg == "--progress"),
        "--print implies --quiet, so --progress is required for live progress: {args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "--newline"),
        "line buffering keeps progress readable over pipes: {args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "after_move:filepath"),
        "final output path must be printed: {args:?}"
    );
}
