use gpui_kit::{AppContext as _, TestAppContext};

use crate::app_profiles::test_support::open_shell;
use crate::services::playback_decision::PlaybackMode;
use crate::services::{MediaKind, MediaRef};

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
