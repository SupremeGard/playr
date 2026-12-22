use super::*;

#[test]
fn parse_time_pos_event_extracts_only_time_pos_changes() {
    let cases: [(&str, Option<u64>); 12] = [
        (
            r#"{"event":"property-change","name":"time-pos","data":3723.9}"#,
            Some(3723),
        ),
        (
            r#"{"event":"property-change","name":"time-pos","data":42}"#,
            Some(42),
        ),
        (
            r#"{"event":"property-change","name":"time-pos","data":0.5}"#,
            Some(0),
        ),
        (
            r#"{"event":"property-change","name":"duration","data":99}"#,
            None,
        ),
        (
            r#"{"event":"playback-restart","name":"time-pos","data":99}"#,
            None,
        ),
        (r#"{"event":"property-change","name":"time-pos"}"#, None),
        (
            r#"{"event":"property-change","name":"time-pos","data":null}"#,
            None,
        ),
        (
            r#"{"event":"property-change","name":"time-pos","data":-3}"#,
            None,
        ),
        (
            r#"{"event":"property-change","name":"time-pos","data":"12"}"#,
            None,
        ),
        (r#"{"data":12}"#, None),
        ("not json", None),
        ("", None),
    ];
    for (line, expected) in cases {
        assert_eq!(parse_time_pos_event(line), expected, "{line}");
    }
}

#[cfg(unix)]
#[test]
fn cleanup_refuses_symlink_and_non_socket_paths() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, "keep").expect("write victim");
    let link = dir.path().join("mpv.sock");
    symlink(&victim, &link).expect("plant socket symlink");
    cleanup_ipc_socket(&link);
    assert_eq!(std::fs::read_to_string(&victim).expect("victim"), "keep");
    assert!(
        std::fs::symlink_metadata(&link)
            .expect("symlink metadata")
            .file_type()
            .is_symlink(),
        "cleanup must not follow or remove an attacker-planted symlink"
    );

    let regular = dir.path().join("regular.sock");
    std::fs::write(&regular, "not a socket").expect("write regular file");
    cleanup_ipc_socket(&regular);
    assert_eq!(
        std::fs::read_to_string(&regular).expect("regular file"),
        "not a socket"
    );
}

#[cfg(unix)]
#[test]
fn cleanup_removes_stale_owned_socket() {
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("stale.sock");
    {
        let _listener = UnixListener::bind(&socket).expect("bind stale socket");
    }
    cleanup_ipc_socket(&socket);
    assert!(
        std::fs::symlink_metadata(&socket).is_err(),
        "stale socket should be removed"
    );
}

#[cfg(unix)]
#[test]
fn watcher_refuses_symlink_socket_path() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, "keep").expect("write victim");
    let socket = dir.path().join("mpv.sock");
    symlink(&victim, &socket).expect("plant socket symlink");
    let watcher = IpcWatcher::start(&socket);
    assert_eq!(watcher.finish(), None);
    assert_eq!(std::fs::read_to_string(&victim).expect("victim"), "keep");
    assert!(
        std::fs::symlink_metadata(&socket)
            .expect("symlink metadata")
            .file_type()
            .is_symlink()
    );
}

#[cfg(unix)]
#[test]
fn ipc_watcher_captures_time_pos_from_a_fake_mpv_socket() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("mpv.sock");
    let watcher = IpcWatcher::start(&socket);
    let listener = UnixListener::bind(&socket).expect("bind fake mpv socket");
    let (stream, _) = listener.accept().expect("watcher connects");
    assert_eq!(
        std::fs::symlink_metadata(&socket)
            .expect("socket metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600,
        "watcher tightens the socket to owner-only"
    );
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("set read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request = String::new();
    reader.read_line(&mut request).expect("observe request");
    assert!(request.contains("observe_property"), "{request}");
    assert!(request.contains("time-pos"), "{request}");
    let mut writer = stream;
    writeln!(
        writer,
        "{{\"event\":\"property-change\",\"name\":\"time-pos\",\"data\":12.9}}"
    )
    .expect("write event");
    writeln!(
        writer,
        "{{\"event\":\"property-change\",\"name\":\"time-pos\",\"data\":3723.4}}"
    )
    .expect("write event");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(watcher.finish(), Some(3723));
}

#[test]
fn parse_rc_time_extracts_only_plain_integer_replies() {
    let cases: [(&str, Option<u64>); 11] = [
        ("3723\r\n", Some(3723)),
        ("42\n", Some(42)),
        ("0", Some(0)),
        (" 7 ", Some(7)),
        ("status change: ( play state: 3 )", None),
        ("status change: ( new input: file:///tmp/x.mp4 )", None),
        ("-1", None),
        ("12.5", None),
        ("get_time", None),
        ("12 seconds", None),
        ("", None),
    ];
    for (line, expected) in cases {
        assert_eq!(parse_rc_time(line), expected, "{line:?}");
    }
}

#[cfg(unix)]
#[test]
fn vlc_rc_watcher_captures_get_time_from_a_fake_vlc_socket() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("vlc.sock");
    let watcher = VlcRcWatcher::start(&socket);
    let listener = UnixListener::bind(&socket).expect("bind fake vlc socket");
    let (stream, _) = listener.accept().expect("watcher connects");
    assert_eq!(
        std::fs::symlink_metadata(&socket)
            .expect("socket metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600,
        "watcher tightens the RC socket to owner-only"
    );
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("set read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut writer = stream;
    let mut request = String::new();
    reader.read_line(&mut request).expect("get_time request");
    assert_eq!(request.trim(), "get_time", "{request:?}");
    writeln!(writer, "status change: ( play state: 3 )").expect("write status");
    writeln!(writer, "12").expect("write reply");
    let mut request = String::new();
    reader
        .read_line(&mut request)
        .expect("second get_time request");
    assert_eq!(request.trim(), "get_time", "{request:?}");
    writeln!(writer, "3723").expect("write reply");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(watcher.finish(), Some(3723));
}
