use super::*;

#[cfg(feature = "vistora-tests")]
use super::super::super::services::playback_decision::PlaybackMode;

#[cfg(feature = "vistora-tests")]
fn settings_form_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::SettingsFormState {
    use gpui_kit::AppContext as _;

    struct FixtureView;
    impl gpui_kit::Render for FixtureView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    let mut created = None;
    let _handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
        |window, cx| {
            let view = cx.new(|_| FixtureView);
            created = Some((
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
            ));
            gpui_kit::base::Root::new(view, window, cx)
        },
    );
    let (
        settings_player,
        settings_subtitle,
        settings_library,
        settings_ytdlp,
        settings_tmdb,
        settings_opensubtitles,
        settings_vpn,
        settings_artwork_cap,
        settings_backup_path,
        settings_capture_screenshots,
        settings_capture_recordings,
    ) = created.expect("window builder ran");
    super::SettingsFormState {
        settings: super::UserSettings {
            player: "mpv".to_string(),
            subtitle_lang: None,
            library_dirs: vec!["/a".to_string(), "/b".to_string()],
            ytdlp_bin: Some("yt-dlp".to_string()),
            tmdb_api_key: None,
            opensubtitles_api_key: None,
            vpn_iface: Some("wg0".to_string()),
            artwork_cache_cap_mib: 256,
            ..super::UserSettings::default()
        },
        settings_player,
        settings_subtitle,
        settings_library,
        settings_ytdlp,
        settings_tmdb,
        settings_opensubtitles,
        settings_vpn,
        settings_artwork_cap,
        settings_backup_path,
        settings_capture_screenshots,
        settings_capture_recordings,
        storage_confirm: None,
        storage_message: None,
        shortcuts_editing: super::ShortcutEditingState::default(),
        shortcut_hints_cache: super::ShortcutHintsCache::new(),
        page_scroll: gpui_kit::ScrollHandle::new(),
    }
}

mod apply;
mod form;
mod storage;
