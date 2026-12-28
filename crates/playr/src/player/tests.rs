use super::*;

#[test]
fn parses_player_with_arguments() {
    let player = Player::parse("mpv --vo=null --fs").expect("valid spec");
    assert_eq!(player.bin(), "mpv");
    assert_eq!(player.args, vec!["--vo=null", "--fs"]);
}

#[test]
fn rejects_empty_player() {
    assert!(Player::parse("   ").is_err());
}

#[test]
fn parses_via_from_str_too() {
    let player: Player = "mpv --fs".parse().expect("valid spec");
    assert_eq!(player, Player::parse("mpv --fs").expect("valid spec"));
    assert!("  ".parse::<Player>().is_err());
}

#[test]
fn adds_vlc_play_and_exit() {
    let player = Player::parse("vlc").expect("valid spec");
    let args = describe(&player.build("media.mp4", &[], Audio::WithVideo));
    assert!(args.contains("--play-and-exit"));
    assert!(args.ends_with("media.mp4"));
}

#[test]
fn build_with_subtitle_adds_sub_file_and_build_omits_it() {
    let subtitle = Path::new("/tmp/session/subtitle.srt");
    for spec in ["vlc", "mpv"] {
        let player = Player::parse(spec).expect("valid spec");
        let with_sub = describe(&player.build_with_subtitle(
            "media.mkv",
            &[],
            Audio::WithVideo,
            Some(subtitle),
        ));
        assert!(with_sub.contains("--sub-file"), "{spec}: {with_sub}");
        assert!(with_sub.contains("subtitle.srt"), "{spec}: {with_sub}");
        let without = describe(&player.build("media.mkv", &[], Audio::WithVideo));
        assert!(!without.contains("--sub-file"), "{spec}: {without}");
    }
}

#[test]
fn resume_arg_differs_by_player() {
    let mpv = Player::parse("mpv").expect("valid spec");
    let args = describe(&mpv.build_from(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: Some(3723),
        ipc_socket: None,
    }));
    assert!(args.contains("--start=3723"), "{args}");

    let vlc = Player::parse("vlc").expect("valid spec");
    let args = describe(&vlc.build_from(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: Some(3723),
        ipc_socket: None,
    }));
    assert!(args.contains("--start-time=3723"), "{args}");

    let cvlc = Player::parse("cvlc").expect("valid spec");
    let args = describe(&cvlc.build_from(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: Some(9),
        ipc_socket: None,
    }));
    assert!(args.contains("--start-time=9"), "{args}");

    let other = Player::parse("totem").expect("valid spec");
    let args = describe(&other.build_from(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: Some(3723),
        ipc_socket: None,
    }));
    assert!(!args.contains("--start"), "{args}");

    for start in [None, Some(0)] {
        for spec in ["mpv", "vlc"] {
            let player = Player::parse(spec).expect("valid spec");
            let args = describe(&player.build_from(BuildOptions {
                target: "media.mkv",
                extra: &[],
                audio: Audio::WithVideo,
                subtitle: None,
                start_secs: start,
                ipc_socket: None,
            }));
            assert!(!args.contains("--start"), "{spec} {start:?}: {args}");
        }
    }
}

#[test]
fn capture_args_by_player_and_platform() {
    let socket = Path::new("/tmp/playr-test-capture.sock");
    let vlc = Player::parse("vlc").expect("valid spec");
    let args = describe(&vlc.build_full(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: None,
        ipc_socket: Some(socket),
    }));
    assert_eq!(
        args.contains(&format!("--rc-unix={}", socket.display())),
        cfg!(unix),
        "vlc: {args}"
    );
    assert_eq!(
        args.contains("--extraintf oldrc"),
        cfg!(unix),
        "vlc: {args}"
    );
    assert!(!args.contains("--input-ipc-server"), "vlc: {args}");
    assert!(args.ends_with("media.mkv"), "vlc: {args}");

    let mpv = Player::parse("mpv").expect("valid spec");
    let args = describe(&mpv.build_full(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: None,
        ipc_socket: Some(socket),
    }));
    assert_eq!(
        args.contains(&format!("--input-ipc-server={}", socket.display())),
        cfg!(any(unix, windows)),
        "mpv: {args}"
    );
    assert!(!args.contains("--rc-unix"), "mpv: {args}");

    let other = Player::parse("totem").expect("valid spec");
    let args = describe(&other.build_full(BuildOptions {
        target: "media.mkv",
        extra: &[],
        audio: Audio::WithVideo,
        subtitle: None,
        start_secs: None,
        ipc_socket: Some(socket),
    }));
    assert!(!args.contains("--rc-unix"), "totem: {args}");
    assert!(!args.contains("--input-ipc-server"), "totem: {args}");

    for spec in ["vlc", "mpv"] {
        let player = Player::parse(spec).expect("valid spec");
        let args = describe(&player.build_full(BuildOptions {
            target: "media.mkv",
            extra: &[],
            audio: Audio::WithVideo,
            subtitle: None,
            start_secs: None,
            ipc_socket: None,
        }));
        assert!(!args.contains("--rc-unix"), "{spec}: {args}");
        assert!(!args.contains("--input-ipc-server"), "{spec}: {args}");
    }
}

#[cfg(unix)]
#[test]
fn default_capture_path_uses_private_per_session_directory() {
    use std::os::unix::fs::PermissionsExt as _;

    let first = Player::default_ipc_socket_path();
    let second = Player::default_ipc_socket_path();
    assert_ne!(first, second, "each endpoint must get a unique path");
    assert_ne!(
        first.parent(),
        second.parent(),
        "each endpoint must get a private session directory"
    );
    let predictable = std::env::temp_dir().join(format!("playr-mpv-{}.sock", std::process::id()));
    assert_ne!(first, predictable, "pid-only shared temp path must be gone");
    for path in [&first, &second] {
        let name = path.file_name().expect("file name").to_string_lossy();
        assert!(name.starts_with("playr-mpv-"), "{name}");
        assert!(name.ends_with(".sock"), "{name}");
        let parent = path.parent().expect("socket parent");
        assert_ne!(
            parent,
            std::env::temp_dir().as_path(),
            "socket must not sit directly in shared temp"
        );
        let metadata = std::fs::symlink_metadata(parent).expect("private dir metadata");
        assert!(metadata.file_type().is_dir(), "{}", parent.display());
        assert!(!metadata.file_type().is_symlink(), "{}", parent.display());
        assert_eq!(
            metadata.permissions().mode() & 0o777,
            0o700,
            "{}",
            parent.display()
        );
    }
    cleanup_ipc_socket(&first);
    cleanup_ipc_socket(&second);
    assert!(
        std::fs::symlink_metadata(first.parent().expect("parent")).is_err(),
        "private session directory cleaned up"
    );
}

#[cfg(windows)]
#[test]
fn default_capture_path_is_a_unique_windows_named_pipe() {
    let first = Player::default_ipc_socket_path();
    let second = Player::default_ipc_socket_path();
    assert_ne!(first, second, "named pipe names must not collide");
    let text = first.to_string_lossy();
    assert!(text.starts_with(r"\\.\pipe\playr-mpv-"), "{text}");
    let bare = format!(r"\\.\pipe\playr-mpv-{}", std::process::id());
    assert_ne!(text, bare, "pid-only pipe name must be gone");
}

#[test]
fn build_stdin_from_arg_rules_by_player_and_start() {
    let socket = Path::new("/tmp/playr-test-mpv.sock");
    let ipc_arg = format!("--input-ipc-server={}", socket.display());

    let mpv = Player::parse("mpv").expect("valid spec");
    for (start, expect_resume) in [(None, false), (Some(0), false), (Some(3723), true)] {
        let with_ipc = describe(&mpv.build_stdin_from(&[], Audio::WithVideo, start, Some(socket)));
        assert_eq!(
            with_ipc.contains("--start=3723"),
            expect_resume,
            "mpv {start:?} with ipc: {with_ipc}"
        );
        assert_eq!(
            with_ipc.contains(&ipc_arg),
            cfg!(any(unix, windows)),
            "mpv {start:?}: {with_ipc}"
        );
        assert!(with_ipc.ends_with('-'), "mpv {start:?}: {with_ipc}");

        let without_ipc = describe(&mpv.build_stdin_from(&[], Audio::WithVideo, start, None));
        assert_eq!(
            without_ipc.contains("--start=3723"),
            expect_resume,
            "mpv {start:?} no ipc: {without_ipc}"
        );
        assert!(
            !without_ipc.contains("--input-ipc-server"),
            "mpv {start:?} no ipc: {without_ipc}"
        );
    }

    let rc_arg = format!("--rc-unix={}", socket.display());
    for spec in ["vlc", "cvlc"] {
        let player = Player::parse(spec).expect("valid spec");
        for (start, expect_resume) in [(None, false), (Some(0), false), (Some(3723), true)] {
            for ipc in [Some(socket), None] {
                let args = describe(&player.build_stdin_from(&[], Audio::WithVideo, start, ipc));
                assert_eq!(
                    args.contains("--start-time=3723"),
                    expect_resume,
                    "{spec} {start:?} ipc={ipc:?}: {args}"
                );
                assert!(
                    !args.contains("--input-ipc-server"),
                    "{spec} {start:?}: {args}"
                );
                let expect_rc = ipc.is_some() && cfg!(unix);
                assert_eq!(
                    args.contains(&rc_arg),
                    expect_rc,
                    "{spec} {start:?} ipc={ipc:?}: {args}"
                );
                assert_eq!(
                    args.contains("--extraintf oldrc"),
                    expect_rc,
                    "{spec} {start:?} ipc={ipc:?}: {args}"
                );
                assert_eq!(
                    args.contains("--rc-fake-tty"),
                    expect_rc,
                    "{spec} {start:?} ipc={ipc:?}: {args}"
                );
                assert!(!args.contains("--rc-host"), "{spec}: {args}");
                assert!(args.ends_with('-'), "{spec} {start:?}: {args}");
            }
        }
    }

    let other = Player::parse("totem").expect("valid spec");
    for start in [None, Some(0), Some(3723)] {
        let args = describe(&other.build_stdin_from(&[], Audio::WithVideo, start, Some(socket)));
        assert!(!args.contains("--start"), "totem {start:?}: {args}");
        assert!(
            !args.contains("--input-ipc-server"),
            "totem {start:?}: {args}"
        );
        assert!(args.ends_with('-'), "totem {start:?}: {args}");
    }

    for spec in ["mpv", "vlc", "totem"] {
        let player = Player::parse(spec).expect("valid spec");
        assert_eq!(
            describe(&player.build_stdin(&[], Audio::WithVideo)),
            describe(&player.build_stdin_from(&[], Audio::WithVideo, None, None)),
            "{spec}"
        );
    }

    let fake = Player::parse("/tmp/x/fake-mpv").expect("valid spec");
    assert!(fake.is_mpv());
    assert!(!fake.is_vlc());
    assert!(Player::parse("cvlc").expect("valid spec").is_vlc());
}

#[test]
fn exe_suffixed_paths_still_sniff_as_mpv_and_vlc() {
    assert!(
        Player::parse(r"C:\mpv\mpv.exe")
            .expect("valid spec")
            .is_mpv()
    );
    assert!(
        Player::parse(r"C:\VideoLAN\VLC\vlc.exe")
            .expect("valid spec")
            .is_vlc()
    );
    assert!(
        !Player::parse(r"C:\tools\other.exe")
            .expect("valid spec")
            .is_vlc()
    );
}

#[test]
fn audio_disables_mpv_video() {
    let player = Player::parse("mpv").expect("valid spec");
    let args = describe(&player.build("media.m4a", &["--fs".to_string()], Audio::Only));
    assert!(args.contains("--no-video"));
    assert!(args.contains("--fs"));
}

fn command_args(command: &Command) -> Vec<String> {
    command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn targets_follow_end_of_options_separator_or_are_normalized() {
    let target = "-leading-dash.mkv";
    for spec in ["mpv", "vlc", "cvlc"] {
        let player = Player::parse(spec).expect("valid spec");
        let direct = command_args(&player.build_with_subtitle(
            target,
            &["--fs".to_string()],
            Audio::WithVideo,
            None,
        ));
        assert_eq!(
            direct
                .get(direct.len().saturating_sub(2))
                .map(String::as_str),
            Some("--"),
            "{spec} direct: {direct:?}"
        );
        assert_eq!(direct.last().map(String::as_str), Some(target), "{spec}");

        let full = command_args(&player.build_full(BuildOptions {
            target,
            extra: &[],
            audio: Audio::WithVideo,
            subtitle: None,
            start_secs: Some(12),
            ipc_socket: None,
        }));
        assert_eq!(
            full.get(full.len().saturating_sub(2)).map(String::as_str),
            Some("--"),
            "{spec} full: {full:?}"
        );
        assert_eq!(full.last().map(String::as_str), Some(target), "{spec}");
    }

    let other = Player::parse("totem").expect("valid spec");
    let normalized = command_args(&other.build_with_subtitle(target, &[], Audio::WithVideo, None));
    let last = normalized.last().expect("target arg");
    assert!(!last.starts_with('-'), "normalized target: {last}");
    assert!(Path::new(last).is_absolute(), "normalized target: {last}");
    let plain = command_args(&other.build("media.mkv", &[], Audio::WithVideo));
    assert_eq!(plain.last().map(String::as_str), Some("media.mkv"));
}
