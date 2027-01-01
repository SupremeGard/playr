use super::*;

#[test]
fn tail_chars_keeps_the_requested_last_characters() {
    assert_eq!(tail_chars(b"hello", 5), "hello");
    assert_eq!(tail_chars(b"hello", 3), "llo");
    assert_eq!(tail_chars("a\u{e9}\u{1f600}z".as_bytes(), 2), "\u{1f600}z");
    assert_eq!(tail_chars(b"", 3), "");
}

#[cfg(unix)]
fn fake_script(label: &str, body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join(format!("fake-{label}"));
    std::fs::write(&bin, format!("#!/bin/sh\n{body}")).expect("write fake script");
    (dir, bin)
}

#[cfg(unix)]
fn script_command(bin: &std::path::Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg(bin);
    command
}

#[cfg(unix)]
#[test]
fn deadline_kills_and_reaps_a_hung_child() {
    let (_dir, bin) = fake_script("hung-deadline", "exec sleep 10\n");
    let mut command = script_command(&bin);
    let started = Instant::now();
    let error = run(
        &mut command,
        Bounds::deadline(
            Duration::from_millis(150),
            Capture::Head(1024),
            Capture::Tail(1024),
        ),
    )
    .expect_err("hung child must time out");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout took {:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn cancellation_kills_and_reaps_child() {
    use std::cell::Cell;

    let (_dir, bin) = fake_script("cancelled", "exec sleep 10\n");
    let mut command = script_command(&bin);
    let checks = Cell::new(0_u32);
    let started = Instant::now();
    let error = run_with_cancel(
        &mut command,
        Bounds::deadline(Duration::from_secs(5), Capture::Discard, Capture::Discard),
        || {
            let next = checks.get() + 1;
            checks.set(next);
            next >= 5
        },
    )
    .expect_err("cancelled child must stop promptly");
    assert_eq!(error.kind(), io::ErrorKind::Interrupted, "{error}");
    assert!(error.to_string().contains("cancelled"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancellation took {:?}",
        started.elapsed()
    );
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
#[test]
fn deadline_returns_when_descendant_holds_pipes_and_reaps_child() {
    let (dir, bin) = fake_script(
        "descendant-deadline",
        "printf '%s\\n' \"$$\" > child.pid\nsleep 3 &\nexit 0\n",
    );
    let mut command = script_command(&bin);
    command.current_dir(dir.path());
    let started = Instant::now();
    let error = run(
        &mut command,
        Bounds::deadline(
            Duration::from_millis(150),
            Capture::Head(1024),
            Capture::Tail(1024),
        ),
    )
    .expect_err("descendant holding pipes must still time out");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout took {:?}",
        started.elapsed()
    );
    let pid = std::fs::read_to_string(dir.path().join("child.pid")).expect("child pid file");
    assert!(
        !process_exists(pid.trim()),
        "direct child {} remained",
        pid.trim()
    );
}

#[cfg(unix)]
#[test]
fn cancellation_returns_when_descendant_holds_pipes_and_reaps_child() {
    use std::cell::Cell;

    let (dir, bin) = fake_script(
        "descendant-cancel",
        "printf '%s\\n' \"$$\" > child.pid\nsleep 3 &\nexit 0\n",
    );
    let mut command = script_command(&bin);
    command.current_dir(dir.path());
    let checks = Cell::new(0_u32);
    let started = Instant::now();
    let error = run_with_cancel(
        &mut command,
        Bounds::deadline(
            Duration::from_secs(5),
            Capture::Head(1024),
            Capture::Tail(1024),
        ),
        || {
            let next = checks.get() + 1;
            checks.set(next);
            next >= 5
        },
    )
    .expect_err("descendant holding pipes must still cancel promptly");
    assert_eq!(error.kind(), io::ErrorKind::Interrupted, "{error}");
    assert!(error.to_string().contains("cancelled"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancellation took {:?}",
        started.elapsed()
    );
    let pid = std::fs::read_to_string(dir.path().join("child.pid")).expect("child pid file");
    assert!(
        !process_exists(pid.trim()),
        "direct child {} remained",
        pid.trim()
    );
}

#[cfg(unix)]
#[test]
fn inactivity_kills_a_silent_child() {
    let (_dir, bin) = fake_script("silent", "printf 'start\\n'\nexec sleep 10\n");
    let mut command = script_command(&bin);
    let started = Instant::now();
    let error = run(
        &mut command,
        Bounds::inactivity(
            Duration::from_millis(150),
            Capture::Head(1024),
            Capture::Head(1024),
        ),
    )
    .expect_err("silent child must stall out");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    assert!(error.to_string().contains("stalled"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "inactivity timeout took {:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn inactivity_allows_a_child_that_keeps_writing() {
    let body = r#"
i=0
while [ "$i" -lt 20 ]; do
    printf 'tick\n'
    i=$((i + 1))
    sleep 0.05
done
"#;
    let (_dir, bin) = fake_script("active", body);
    let mut command = script_command(&bin);
    let output = run(
        &mut command,
        Bounds::inactivity(
            Duration::from_millis(300),
            Capture::Head(1024),
            Capture::Discard,
        ),
    )
    .expect("actively writing child must not time out");
    assert!(output.status.success(), "{}", output.status);
    assert!(String::from_utf8_lossy(&output.stdout).contains("tick"));
}

#[cfg(unix)]
#[test]
fn captures_are_bounded_and_tail_keeps_the_last_bytes() {
    let body = r#"
i=0
while [ "$i" -lt 2000 ]; do
    printf '0123456789'
    printf 'abcdefghij' >&2
    i=$((i + 1))
done
printf 'TAIL-END'
printf 'ERR-END' >&2
"#;
    let (_dir, bin) = fake_script("bounded", body);
    let mut command = script_command(&bin);
    let output = run(
        &mut command,
        Bounds::deadline(Duration::from_secs(5), Capture::Head(64), Capture::Tail(32)),
    )
    .expect("bounded output run");
    assert!(output.status.success());
    let expected_head = b"0123456789".repeat(7)[..64].to_vec();
    assert_eq!(output.stdout, expected_head);
    assert_eq!(output.stderr.len(), 32);
    assert!(
        output.stderr.ends_with(b"ERR-END"),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn nonzero_exit_returns_status_and_bounded_output() {
    let (_dir, bin) = fake_script("nonzero", "printf 'line one\\nline two\\n' >&2\nexit 3\n");
    let mut command = script_command(&bin);
    let output = run(
        &mut command,
        Bounds::deadline(Duration::from_secs(5), Capture::Discard, Capture::Head(7)),
    )
    .expect("failing child still runs to completion");
    assert!(!output.status.success());
    assert_eq!(output.stderr, b"line on");
    assert_eq!(output.stdout.len(), 0);
}

#[cfg(unix)]
fn spawn_piped_child(pid_file: &std::path::Path, pipe_stdout: bool) -> Child {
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
            "fake-program",
            Bounds::deadline(
                Duration::from_secs(5),
                Capture::Head(1024),
                Capture::Head(1024),
            ),
            || false,
        )
        .expect_err("missing reader pipe must fail setup");
        assert_eq!(error.kind(), io::ErrorKind::Other, "{error}");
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
