use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext};

use crate::app_profiles::test_support::open_shell;
use crate::navigation::Page;
use crate::player_backend::BackendCapabilities;
use crate::services::playback_decision::PlaybackMode;
use crate::services::{MediaKind, MediaRef};
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenu, PlayerTrack, PlayerUiState, SubtitleSearchPhase, TrackId, TrackKind,
};

fn read_mock_request(stream: &mut TcpStream) -> (String, String, String) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut head = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                head.extend_from_slice(&buf[..n]);
                if head.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    let split = head
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or(head.len());
    let head_text = String::from_utf8_lossy(&head[..split]);
    let mut lines = head_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = head[split + 4..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
        }
    }
    body.truncate(content_length);
    (method, target, String::from_utf8_lossy(&body).into_owned())
}

fn write_mock_response(stream: &mut TcpStream, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn start_subtitle_search_mock_server(file_name: &str) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind subtitle search mock");
    listener
        .set_nonblocking(true)
        .expect("nonblocking subtitle mock");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("mock addr").port()
    );
    let thread_base = base.clone();
    let thread_name = file_name.to_string();
    let handle = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(4);
        for step in 0..3 {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        break stream;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if Instant::now() >= deadline {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => return,
                }
            };
            let (method, target, body) = read_mock_request(&mut stream);
            match step {
                0 => {
                    assert_eq!(method, "GET");
                    assert!(
                        target.contains("/api/v1/subtitles") && target.contains("query=Mock+Film")
                            || target.contains("query=Mock%20Film"),
                        "{target}"
                    );
                    let search = serde_json::json!({
                        "data": [{
                            "attributes": {
                                "language": "en",
                                "download_count": 9,
                                "moviehash_match": true,
                                "files": [{ "file_id": 101, "file_name": thread_name }]
                            }
                        }]
                    });
                    write_mock_response(
                        &mut stream,
                        "application/json",
                        search.to_string().as_bytes(),
                    );
                }
                1 => {
                    assert_eq!(method, "POST");
                    assert_eq!(target, "/api/v1/download");
                    assert!(body.contains("101"), "{body}");
                    let download = serde_json::json!({
                        "link": format!("{thread_base}/cdn/{thread_name}"),
                        "file_name": thread_name,
                    });
                    write_mock_response(
                        &mut stream,
                        "application/json",
                        download.to_string().as_bytes(),
                    );
                }
                2 => {
                    assert_eq!(method, "GET");
                    assert_eq!(target, format!("/cdn/{thread_name}"));
                    write_mock_response(
                        &mut stream,
                        "application/x-subrip",
                        b"1\n00:00:01,000 --> 00:00:02,000\nMock online subtitle\n",
                    );
                }
                _ => return,
            }
        }
    });
    (base, handle)
}

#[gpui_kit::test]
fn local_direct_open_materializes_selected_sidecar_and_teardown_cleans_it(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let dir = tempfile::tempdir().expect("media tempdir");
    let video = dir.path().join("local.mp4");
    std::fs::write(&video, b"video fixture").expect("write video fixture");
    let english = dir.path().join("local.en.srt");
    let french = dir.path().join("local.fr.srt");
    std::fs::write(&english, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
        .expect("write English subtitle");
    std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
        .expect("write French subtitle");
    let media = MediaRef {
        id: video.display().to_string(),
        title: "Local Direct With Subtitles".to_string(),
        kind: MediaKind::Movie,
        play_target: Some(video.display().to_string()),
        subtitle_sidecars: vec![english, french],
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.playback_mode = PlaybackMode::IntegratedFallback;
            view.settings_ctl.settings.subtitle_lang = Some("fr".to_string());
            view.settings_ctl.settings.subtitle_size = 125;
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.play_media(&media, window, cx);
        });
    })
    .expect("play local direct media");
    let temp_path = cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.ui.subtitle_available);
        assert_eq!(view.player_ctl.ui.subtitle_size_percent, 125);
        let temp_path = view
            .player_ctl
            .tracked_player_subtitle_path
            .as_ref()
            .expect("selected sidecar temp path tracked")
            .clone();
        let name = temp_path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("temp subtitle name");
        assert!(playr::backend::temp_names::is_player_subtitle_name(name));
        assert_eq!(
            std::fs::read_to_string(&temp_path).expect("read materialized subtitle"),
            "WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nBonjour\n"
        );
        temp_path
    });
    cx.update(|cx| {
        harness
            .view
            .update(cx, crate::app::VistoraView::teardown_player_session);
    });
    cx.run_until_parked();
    assert!(
        !temp_path.exists(),
        "teardown removes the tracked subtitle temp"
    );
    cx.update(|cx| {
        assert!(
            harness
                .view
                .read(cx)
                .player_ctl
                .tracked_player_subtitle_path
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn direct_subtitle_capability_loads_original_asset_without_webvtt_temp(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let dir = tempfile::tempdir().expect("subtitle tempdir");
    let styled = dir.path().join("movie.en.ass");
    let content = "[Script Info]\nTitle: Styled\n\n[Events]\n\
                   Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,{\\b1}Hello{\\b0}\n";
    std::fs::write(&styled, content).expect("write ASS subtitle");
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::webview_with_direct_subtitles());
        });
    });
    cx.update(|cx| {
        harness
            .view
            .update(cx, |view, cx| view.load_subtitle_path(&styled, cx));
    });
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.ui.subtitle_available);
        assert!(view.player_ctl.ui.subtitles_enabled);
        assert_eq!(view.player_ctl.ui.subtitle_note, None);
        assert!(
            view.player_ctl.tracked_player_subtitle_path.is_none(),
            "native direct loading creates no managed WebVTT temp"
        );
        let (url, enabled) = view
            .player_ctl
            .backend
            .test_last_subtitle_source()
            .expect("direct subtitle source reaches the backend");
        assert!(enabled);
        let url = url.expect("direct subtitle source URL");
        assert!(
            url.ends_with("/movie.en.ass"),
            "direct subtitle URL points at the original ASS file: {url}"
        );
        assert_eq!(
            std::fs::read_to_string(&styled).expect("original ASS stays readable"),
            content
        );
    });

    let unsupported = dir.path().join("notes.txt");
    std::fs::write(&unsupported, "plain notes").expect("write unsupported file");
    cx.update(|cx| {
        harness
            .view
            .update(cx, |view, cx| view.load_subtitle_path(&unsupported, cx));
    });
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let note = view
            .player_ctl
            .ui
            .subtitle_note
            .as_deref()
            .expect("unsupported direct subtitle sets a note");
        assert!(
            note.contains("not supported by the native player"),
            "{note}"
        );
        let (url, enabled) = view
            .player_ctl
            .backend
            .test_last_subtitle_source()
            .expect("previous direct subtitle source stays attached");
        assert!(enabled);
        assert!(
            url.is_some_and(|url| url.ends_with("/movie.en.ass")),
            "failed direct load keeps the previous working subtitle"
        );
    });
}

#[gpui_kit::test]
fn direct_subtitle_capability_auto_selects_original_sidecar(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let dir = tempfile::tempdir().expect("media tempdir");
    let video = dir.path().join("local.mp4");
    std::fs::write(&video, b"video fixture").expect("write video fixture");
    let styled = dir.path().join("local.English.ass");
    std::fs::write(
        &styled,
        "[Script Info]\n\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,Hello\n",
    )
    .expect("write ASS sidecar");
    let media = MediaRef {
        id: video.display().to_string(),
        title: "Local Direct ASS".to_string(),
        kind: MediaKind::Movie,
        play_target: Some(video.display().to_string()),
        subtitle_sidecars: vec![styled.clone()],
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::webview_with_direct_subtitles());
            view.settings_ctl.settings.subtitle_lang = Some("en".to_string());
            view.settings_ctl.settings.subtitle_size = 125;
        });
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            let local = view.local_playback_subtitles(&media);
            let track = local.track.expect("direct sidecar track");
            assert!(
                track.src.ends_with("/local.English.ass"),
                "auto sidecar keeps the original ASS path: {}",
                track.src
            );
            assert_eq!(track.lang.as_deref(), Some("en"));
            assert_eq!(track.size_percent, 125);
            assert_eq!(local.lang.as_deref(), Some("en"));
            assert_eq!(local.playback_path.as_deref(), Some(styled.as_path()));
            assert_eq!(local.temp_path, None, "no WebVTT temp is materialized");
            assert_eq!(local.error, None);
        });
    });
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one command flow asserts style, size, secondary, reset, and non-persistence"
)]
fn subtitle_style_and_secondary_commands_stay_in_session_state(cx: &mut TestAppContext) {
    use crate::state::player_ui_state::{AssOverride, PlayerMenu, SubtitlePosition};

    let harness = open_shell(cx);
    let settings_before = cx.update(|cx| harness.view.read(cx).settings_ctl.settings.clone());
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl.ui.subtitle_available = true;
            view.player_ctl.ui.subtitles_enabled = true;
            view.player_ctl.ui.active_menu = Some(PlayerMenu::Tracks);
            view.player_ctl.ui.tracks = vec![
                PlayerTrack {
                    id: TrackId(4),
                    kind: TrackKind::Subtitle,
                    title: Some("English".to_string()),
                    language: Some("eng".to_string()),
                    selected: true,
                    ..PlayerTrack::default()
                },
                PlayerTrack {
                    id: TrackId(7),
                    kind: TrackKind::Subtitle,
                    title: Some("French".to_string()),
                    language: Some("fra".to_string()),
                    ..PlayerTrack::default()
                },
            ];
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            for command in [
                PlayerCommand::CycleSubtitleSize,
                PlayerCommand::CycleSubtitleTextColor,
                PlayerCommand::CycleSubtitleBackground,
                PlayerCommand::CycleSubtitlePosition,
                PlayerCommand::CycleSubtitleOutline,
                PlayerCommand::CycleSubtitleShadow,
                PlayerCommand::CycleSubtitleAssOverride,
                PlayerCommand::SelectSecondarySubtitleTrack(Some(TrackId(7))),
            ] {
                view.handle_player_command(command, window, cx);
            }
        });
    })
    .expect("apply style commands");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let style = view
            .player_ctl
            .ui
            .session_overrides
            .subtitle_style
            .as_ref()
            .expect("session style override");
        assert_eq!(style.size_percent, 125, "size cycle updates the style");
        assert_eq!(style.text_color.g, 230, "text color cycles to yellow");
        assert_eq!(style.background_color.a, 224, "background cycles to solid");
        assert_eq!(style.position, SubtitlePosition::LowerThird);
        assert_eq!(style.outline_px, 2.0);
        assert_eq!(style.shadow_px, 1.0);
        assert_eq!(style.ass_override, AssOverride::Yes);
        assert_eq!(view.player_ctl.ui.subtitle_size_percent, 125);
        assert_eq!(
            view.player_ctl.ui.secondary_subtitle_track,
            Some(TrackId(7))
        );
        assert!(view.player_ctl.ui.subtitles_enabled);
        assert_eq!(
            view.player_ctl
                .ui
                .session_overrides
                .secondary_subtitle_track,
            Some(TrackId(7))
        );
        assert_eq!(
            view.settings_ctl.settings, settings_before,
            "live player style changes do not leak into persisted defaults"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(
                PlayerCommand::SelectSecondarySubtitleTrack(None),
                window,
                cx,
            );
            view.handle_player_command(PlayerCommand::ResetSubtitleStyle, window, cx);
        });
    })
    .expect("clear secondary and reset style");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.player_ctl.ui.secondary_subtitle_track, None);
        assert_eq!(
            view.player_ctl
                .ui
                .session_overrides
                .secondary_subtitle_track,
            None
        );
        assert_eq!(view.player_ctl.ui.session_overrides.subtitle_style, None);
        assert_eq!(view.player_ctl.ui.subtitle_size_percent, 100);
        assert_eq!(
            view.player_ctl.ui.preferences.subtitle_style.ass_override,
            AssOverride::Scale
        );
    });
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end UI flow drives open search, mock fetch, download, load, and cleanup"
)]
fn online_subtitle_search_download_loads_and_returns_to_tracks(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let file_name = format!("Online-{}.en.srt", std::process::id());
    let (base, server) = start_subtitle_search_mock_server(&file_name);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.opensubtitles_api_key = Some("test-key".to_string());
            view.settings_ctl.settings.subtitle_lang = Some("en".to_string());
            view.player_ctl.subtitle_search_base_url_override = Some(base.clone());
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::native());
            view.page = Page::Player;
            view.player_ctl.ui = PlayerUiState {
                title: "Mock Film".to_string(),
                can_embed: true,
                subtitle_search_available: true,
                ..PlayerUiState::default()
            };
            view.player_ctl.ui.toggle_menu(PlayerMenu::Tracks);
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::OpenSubtitleSearch, window, cx);
        });
    })
    .expect("open subtitle search");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.ui.subtitle_search.open);
        assert_eq!(view.player_ctl.ui.subtitle_search.query, "Mock Film");
        assert_eq!(view.player_ctl.ui.subtitle_search.language, "en");
        assert_eq!(
            view.player_ctl.ui.subtitle_search.phase,
            SubtitleSearchPhase::Idle
        );
        assert!(
            view.test_last_player_menu_script().is_none(),
            "native menu stays in GPUI with no HTML menu bridge"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::RunSubtitleSearch, window, cx);
        });
    })
    .expect("run subtitle search");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let results = view
            .player_ctl
            .ui
            .subtitle_search_results()
            .expect("search results applied");
        assert_eq!(results.len(), 1);
        assert!(results[0].exact_match);
        assert_eq!(results[0].file_name, file_name);
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::SubtitleSearchResult(0), window, cx);
        });
    })
    .expect("activate subtitle result");
    cx.run_until_parked();
    let downloaded_path = cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.player_ctl.ui.subtitle_search.open,
            "successful load returns to the tracks panel"
        );
        assert_eq!(
            view.player_ctl.ui.active_menu,
            Some(PlayerMenu::Tracks),
            "tracks panel stays open"
        );
        assert!(view.player_ctl.ui.subtitle_available);
        assert!(view.player_ctl.ui.subtitles_enabled);
        assert_eq!(view.player_ctl.ui.subtitle_note, None);
        assert!(
            view.player_ctl
                .ui
                .subtitle_search_note
                .as_deref()
                .is_some_and(|note| note.contains(&file_name)),
            "clicked result leaves a confirmation note"
        );
        let (url, enabled) = view
            .player_ctl
            .backend
            .test_last_subtitle_source()
            .expect("subtitle source reaches the backend");
        assert!(enabled);
        let url = url.expect("subtitle source URL");
        assert!(url.ends_with(&file_name), "{url}");
        let tracked = view
            .player_ctl
            .tracked_player_subtitle_path
            .clone()
            .expect("downloaded subtitle temp is tracked for cleanup");
        assert!(tracked.is_file(), "{}", tracked.display());
        assert!(
            std::fs::read_to_string(&tracked)
                .expect("read downloaded subtitle")
                .contains("Mock online subtitle")
        );
        tracked
    });
    server.join().expect("mock server thread finished");
    crate::services::player_subtitle::cleanup_player_subtitle_file(&downloaded_path);
    assert!(!downloaded_path.exists(), "downloaded subtitle cleaned up");
}

#[gpui_kit::test]
fn subtitle_search_escape_backs_out_to_tracks_then_closes_menu(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.opensubtitles_api_key = Some("test-key".to_string());
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::native());
            view.page = Page::Player;
            view.player_ctl.ui = PlayerUiState {
                title: "Escape Film".to_string(),
                can_embed: true,
                subtitle_search_available: true,
                ..PlayerUiState::default()
            };
            view.player_ctl.ui.toggle_menu(PlayerMenu::Tracks);
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::OpenSubtitleSearch, window, cx);
            assert!(view.player_ctl.ui.subtitle_search.open);
            assert_eq!(view.player_ctl.ui.active_menu, Some(PlayerMenu::Tracks));
            view.handle_player_command(PlayerCommand::Escape, window, cx);
            assert!(
                !view.player_ctl.ui.subtitle_search.open,
                "Escape leaves the search subview"
            );
            assert_eq!(
                view.player_ctl.ui.active_menu,
                Some(PlayerMenu::Tracks),
                "Escape keeps the tracks panel open"
            );
            view.handle_player_command(PlayerCommand::CloseMenu, window, cx);
            assert_eq!(
                view.player_ctl.ui.active_menu, None,
                "close menu closes the tracks panel"
            );
        });
    })
    .expect("escape backs out of subtitle search");
}

#[gpui_kit::test]
fn select_subtitle_track_command_keeps_snapshot_and_toggle_state_consistent(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl.ui.tracks = vec![
                PlayerTrack {
                    id: TrackId(4),
                    kind: TrackKind::Subtitle,
                    language: Some("eng".to_string()),
                    title: Some("English".to_string()),
                    selected: true,
                    ..PlayerTrack::default()
                },
                PlayerTrack {
                    id: TrackId(7),
                    kind: TrackKind::Subtitle,
                    language: Some("fr".to_string()),
                    title: Some("French".to_string()),
                    selected: false,
                    ..PlayerTrack::default()
                },
            ];
            view.player_ctl.ui.subtitle_available = true;
            view.player_ctl.ui.selected_subtitle_track = Some(TrackId(4));
            view.player_ctl.ui.subtitles_enabled = true;
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(
                PlayerCommand::SelectSubtitleTrack(Some(TrackId(7))),
                window,
                cx,
            );
        });
    })
    .expect("select subtitle track command");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.ui.subtitles_enabled);
        assert_eq!(view.player_ctl.ui.selected_subtitle_track, Some(TrackId(7)));
        assert!(view.player_ctl.ui.tracks[1].selected);
        assert!(!view.player_ctl.ui.tracks[0].selected);
        assert_eq!(view.player_ctl.player_subtitle_lang.as_deref(), Some("fr"));
        assert!(view.player_ctl.player_subtitle_explicit);
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::SelectSubtitleTrack(None), window, cx);
        });
    })
    .expect("select subtitle off command");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.player_ctl.ui.subtitles_enabled);
        assert_eq!(view.player_ctl.ui.selected_subtitle_track, None);
        assert!(
            view.player_ctl
                .ui
                .tracks
                .iter()
                .all(|track| !track.selected)
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::ToggleSubtitles, window, cx);
        });
    })
    .expect("toggle subtitles after off");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.ui.subtitles_enabled);
        assert_eq!(
            view.player_ctl.ui.selected_subtitle_track,
            Some(TrackId(4)),
            "re-enabling subtitles selects the first available track"
        );
    });
}
