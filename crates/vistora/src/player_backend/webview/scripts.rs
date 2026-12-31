use super::super::{PlayerLoopAction, PlayerPrefsApply, SeekPreview};
use crate::services::playback::remux_service::progressive::VideoCropInsets;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum BridgeScript {
    Play,
    Pause,
    Seek(f64),
    SetVolume(f32),
    ToggleMute,
    SetNoVpnOverlay(bool),
    SetSubtitles(bool),
    SetSubtitleOffset(f64),
    SetSubtitleSize(u32),
    SetSubtitleSource {
        url: Option<String>,
        enabled: bool,
    },
    SetControlsInset(f32),
    SetMenu {
        json: Option<String>,
    },
    SetMenuAnchor(Option<f32>),
    SetSpeed(f32),
    SelectAudioTrack(usize),
    Loop {
        a: Option<f64>,
        b: Option<f64>,
    },
    SetVideoCrop(Option<VideoCropInsets>),
    SeekPreview(Option<SeekPreview>),
    PollState {
        crop: Option<VideoCropInsets>,
        controls_inset: Option<f32>,
        menu: Option<String>,
    },
    LoadSource {
        url: String,
        autoplay: bool,
        source_token: u64,
    },
}

impl BridgeScript {
    pub(super) fn render(&self) -> String {
        match self {
            Self::Play => "window.__vistora?.play()".to_string(),
            Self::Pause => "window.__vistora?.pause()".to_string(),
            Self::Seek(secs) => format!("window.__vistora?.seek({secs:.3})"),
            Self::SetVolume(volume) => format!("window.__vistora?.setVolume({volume:.3})"),
            Self::ToggleMute => "window.__vistora?.toggleMute()".to_string(),
            Self::SetNoVpnOverlay(visible) => {
                format!("window.__vistora?.setNoVpnOverlay({visible})")
            }
            Self::SetSubtitles(enabled) => {
                format!("window.__vistora?.setSubtitles({enabled})")
            }
            Self::SetSubtitleOffset(secs) => {
                format!("window.__vistora?.setSubOffset({secs:.3})")
            }
            Self::SetSubtitleSize(percent) => {
                format!("window.__vistora?.setSubSize({percent})")
            }
            Self::SetSubtitleSource { url, enabled } => {
                let url = url.as_deref().map_or_else(
                    || "null".to_string(),
                    |url| serde_json::to_string(url).unwrap_or_else(|_| "null".to_string()),
                );
                format!("window.__vistora?.setSubtitleSource({url},{enabled})")
            }
            Self::SetControlsInset(inset_px) => render_controls_inset(*inset_px),
            Self::SetMenu { json } => render_menu(json.as_deref()),
            Self::SetMenuAnchor(center_px) => render_menu_anchor(*center_px),
            Self::SetSpeed(speed) => {
                format!("window.__vistora?.setSpeed({:.3})", webview_speed(*speed))
            }
            Self::SelectAudioTrack(index) => {
                format!("window.__vistora?.selectAudioTrack({index})")
            }
            Self::Loop { a, b } => render_loop(*a, *b),
            Self::SetVideoCrop(crop) => render_crop(*crop),
            Self::SeekPreview(preview) => render_seek_preview(preview.as_ref()),
            Self::PollState {
                crop,
                controls_inset,
                menu,
            } => render_poll_state(crop.as_ref(), *controls_inset, menu.as_deref()),
            Self::LoadSource {
                url,
                autoplay,
                source_token,
            } => {
                let json_url = serde_json::to_string(url).unwrap_or_else(|_| String::from("\"\""));
                let autoplay = if *autoplay { "true" } else { "false" };
                format!("window.__vistora?.loadSource({json_url},{autoplay},{source_token})")
            }
        }
    }
}

pub(super) fn normalize_controls_inset(inset_px: f32) -> f32 {
    if inset_px.is_finite() && inset_px > 0.0 {
        inset_px.round()
    } else {
        0.0
    }
}

pub(super) fn normalize_menu_anchor(center_px: Option<f32>) -> Option<f32> {
    center_px
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(f32::round)
}

pub(super) const fn webview_speed(speed: f32) -> f32 {
    crate::state::player_ui_state::SpeedRange::WEBVIEW.clamp(speed)
}

fn render_crop(crop: Option<VideoCropInsets>) -> String {
    crop.map_or_else(
        || "window.__vistora?.setCrop(null)".to_string(),
        |crop| {
            format!(
                "window.__vistora?.setCrop({{l:{:.5},t:{:.5},r:{:.5},b:{:.5}}})",
                crop.left, crop.top, crop.right, crop.bottom
            )
        },
    )
}

fn render_controls_inset(inset_px: f32) -> String {
    format!(
        "window.__vistora?.setControlsInset({})",
        normalize_controls_inset(inset_px)
    )
}

fn render_menu(json: Option<&str>) -> String {
    let json = json.map(str::trim).filter(|json| !json.is_empty());
    json.map_or_else(
        || "window.__vistora?.setMenu(null)".to_string(),
        |json| format!("window.__vistora?.setMenu({json})"),
    )
}

fn render_menu_anchor(center_px: Option<f32>) -> String {
    normalize_menu_anchor(center_px).map_or_else(
        || "window.__vistora?.setMenuAnchor(null)".to_string(),
        |center| format!("window.__vistora?.setMenuAnchor({center:.2})"),
    )
}

fn render_poll_state(
    crop: Option<&VideoCropInsets>,
    controls_inset: Option<f32>,
    menu: Option<&str>,
) -> String {
    let mut script = String::new();
    if let Some(crop) = crop {
        script.push_str(&render_crop(Some(*crop)));
        script.push_str("; ");
    }
    if let Some(inset) = controls_inset {
        script.push_str(&render_controls_inset(inset));
        script.push_str("; ");
    }
    if let Some(menu) = menu.map(str::trim).filter(|menu| !menu.is_empty()) {
        script.push_str(&render_menu(Some(menu)));
        script.push_str("; ");
    }
    script.push_str("JSON.stringify(window.__vistora ? window.__vistora.state() : {})");
    script
}

fn render_seek_preview(preview: Option<&SeekPreview>) -> String {
    let Some(preview) = preview else {
        return "window.__vistora?.preview(null)".to_string();
    };
    if !preview.time_secs.is_finite()
        || !preview.fraction.is_finite()
        || !preview.bottom_px.is_finite()
    {
        return "window.__vistora?.preview(null)".to_string();
    }
    let label = serde_json::to_string(&preview.label).unwrap_or_else(|_| String::from("\"\""));
    format!(
        "window.__vistora?.preview({{\"time\":{},\"fraction\":{},\"bottom\":{},\"label\":{label}}})",
        preview.time_secs, preview.fraction, preview.bottom_px
    )
}

fn render_loop(a: Option<f64>, b: Option<f64>) -> String {
    let usable = |marker: Option<f64>| marker.filter(|value| value.is_finite());
    match (usable(a), usable(b)) {
        (None, None) => "window.__vistora?.clearLoop()".to_string(),
        (Some(start), end) => format!(
            "window.__vistora?.setLoop({start:.3},{})",
            end.map_or_else(|| "null".to_string(), |value| format!("{value:.3}"))
        ),
        (None, Some(end)) => format!("window.__vistora?.setLoop(null,{end:.3})"),
    }
}

pub(super) const fn loop_script(action: PlayerLoopAction) -> BridgeScript {
    match action {
        PlayerLoopAction::Clear => BridgeScript::Loop { a: None, b: None },
        PlayerLoopAction::Set { a, b } => BridgeScript::Loop { a, b },
    }
}

pub(super) fn prefs_apply_scripts(prefs: &PlayerPrefsApply) -> Vec<BridgeScript> {
    let mut scripts = vec![
        BridgeScript::SetVolume(prefs.volume),
        BridgeScript::SetSpeed(prefs.speed),
        BridgeScript::SetSubtitleSize(prefs.subtitle_size_percent),
        BridgeScript::SetSubtitleOffset(prefs.subtitle_offset_secs),
    ];
    if prefs.muted {
        scripts.push(BridgeScript::ToggleMute);
    }
    scripts
}

pub(super) const fn resume_playback_scripts(position_secs: f64) -> [BridgeScript; 2] {
    [BridgeScript::Seek(position_secs), BridgeScript::Play]
}

pub(super) fn load_source_script(url: &str, autoplay: bool, source_token: u64) -> BridgeScript {
    BridgeScript::LoadSource {
        url: url.to_string(),
        autoplay,
        source_token,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_crop_scripts_match_bridge_contract() {
        let crop = VideoCropInsets {
            left: 0.0,
            top: 0.041_666_7,
            right: 0.0,
            bottom: 0.041_666_7,
        };
        assert_eq!(
            BridgeScript::SetVideoCrop(None).render(),
            "window.__vistora?.setCrop(null)"
        );
        assert_eq!(
            BridgeScript::SetVideoCrop(Some(crop)).render(),
            "window.__vistora?.setCrop({l:0.00000,t:0.04167,r:0.00000,b:0.04167})"
        );
        assert_eq!(
            BridgeScript::PollState {
                crop: Some(crop),
                controls_inset: None,
                menu: None,
            }
            .render(),
            "window.__vistora?.setCrop({l:0.00000,t:0.04167,r:0.00000,b:0.04167}); \
             JSON.stringify(window.__vistora ? window.__vistora.state() : {})"
        );
        assert_eq!(
            BridgeScript::PollState {
                crop: Some(crop),
                controls_inset: Some(96.4),
                menu: None,
            }
            .render(),
            "window.__vistora?.setCrop({l:0.00000,t:0.04167,r:0.00000,b:0.04167}); \
             window.__vistora?.setControlsInset(96); \
             JSON.stringify(window.__vistora ? window.__vistora.state() : {})"
        );
        assert_eq!(
            BridgeScript::PollState {
                crop: None,
                controls_inset: Some(-4.0),
                menu: None,
            }
            .render(),
            "window.__vistora?.setControlsInset(0); \
             JSON.stringify(window.__vistora ? window.__vistora.state() : {})"
        );
        assert_eq!(
            BridgeScript::PollState {
                crop: None,
                controls_inset: Some(96.0),
                menu: Some(r#"{"kind":"options"}"#.to_string()),
            }
            .render(),
            r#"window.__vistora?.setControlsInset(96); window.__vistora?.setMenu({"kind":"options"}); JSON.stringify(window.__vistora ? window.__vistora.state() : {})"#
        );
    }

    #[test]
    fn menu_scripts_render_json_and_null_contract() {
        assert_eq!(
            BridgeScript::SetMenu { json: None }.render(),
            "window.__vistora?.setMenu(null)"
        );
        assert_eq!(
            BridgeScript::SetMenu {
                json: Some(String::new()),
            }
            .render(),
            "window.__vistora?.setMenu(null)",
            "blank payload clears the menu"
        );
        assert_eq!(
            BridgeScript::SetMenu {
                json: Some(r#"{"kind":"tracks","audio_label":"1/3"}"#.to_string()),
            }
            .render(),
            r#"window.__vistora?.setMenu({"kind":"tracks","audio_label":"1/3"})"#
        );
        assert_eq!(
            BridgeScript::PollState {
                crop: None,
                controls_inset: None,
                menu: None,
            }
            .render(),
            "JSON.stringify(window.__vistora ? window.__vistora.state() : {})",
            "closed menu keeps the poll script free of setMenu"
        );
        assert_eq!(
            BridgeScript::SetMenuAnchor(Some(885.4)).render(),
            "window.__vistora?.setMenuAnchor(885.00)"
        );
        assert_eq!(
            BridgeScript::SetMenuAnchor(None).render(),
            "window.__vistora?.setMenuAnchor(null)"
        );
        assert_eq!(
            BridgeScript::SetMenuAnchor(Some(f32::NAN)).render(),
            "window.__vistora?.setMenuAnchor(null)"
        );
        assert_eq!(normalize_menu_anchor(Some(-3.0)), None);
    }

    #[test]
    fn transport_scripts_match_bridge_contract() {
        assert_eq!(BridgeScript::Play.render(), "window.__vistora?.play()");
        assert_eq!(BridgeScript::Pause.render(), "window.__vistora?.pause()");
        assert_eq!(
            BridgeScript::Seek(12.3456).render(),
            "window.__vistora?.seek(12.346)"
        );
        assert_eq!(
            BridgeScript::SetVolume(0.8).render(),
            "window.__vistora?.setVolume(0.800)"
        );
        assert_eq!(
            BridgeScript::ToggleMute.render(),
            "window.__vistora?.toggleMute()"
        );
        assert_eq!(
            BridgeScript::SetSubtitles(true).render(),
            "window.__vistora?.setSubtitles(true)"
        );
        assert_eq!(
            BridgeScript::SetSubtitles(false).render(),
            "window.__vistora?.setSubtitles(false)"
        );
        assert_eq!(
            BridgeScript::SetSubtitleOffset(-0.25).render(),
            "window.__vistora?.setSubOffset(-0.250)"
        );
        assert_eq!(
            BridgeScript::SetSubtitleSize(125).render(),
            "window.__vistora?.setSubSize(125)"
        );
        assert_eq!(
            BridgeScript::SetSpeed(1.5).render(),
            "window.__vistora?.setSpeed(1.500)"
        );
        assert_eq!(
            BridgeScript::SelectAudioTrack(2).render(),
            "window.__vistora?.selectAudioTrack(2)"
        );
    }

    #[test]
    fn no_vpn_overlay_script_renders_boolean_contract() {
        assert_eq!(
            BridgeScript::SetNoVpnOverlay(true).render(),
            "window.__vistora?.setNoVpnOverlay(true)"
        );
        assert_eq!(
            BridgeScript::SetNoVpnOverlay(false).render(),
            "window.__vistora?.setNoVpnOverlay(false)"
        );
    }

    #[test]
    fn controls_inset_script_matches_bridge_contract() {
        assert_eq!(
            BridgeScript::SetControlsInset(96.4).render(),
            "window.__vistora?.setControlsInset(96)"
        );
        assert_eq!(
            BridgeScript::SetControlsInset(0.0).render(),
            "window.__vistora?.setControlsInset(0)"
        );
        for invalid in [-12.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                BridgeScript::SetControlsInset(invalid).render(),
                "window.__vistora?.setControlsInset(0)",
                "invalid inset {invalid} clamps to zero"
            );
        }
    }

    #[test]
    fn subtitle_source_script_matches_bridge_contract_and_escapes_url() {
        assert_eq!(
            BridgeScript::SetSubtitleSource {
                url: Some("file:///tmp/player-sub.vtt".to_string()),
                enabled: true,
            }
            .render(),
            r#"window.__vistora?.setSubtitleSource("file:///tmp/player-sub.vtt",true)"#
        );
        assert_eq!(
            BridgeScript::SetSubtitleSource {
                url: Some("file:///tmp/sub \"quoted\"\\\n.vtt".to_string()),
                enabled: false,
            }
            .render(),
            r#"window.__vistora?.setSubtitleSource("file:///tmp/sub \"quoted\"\\\n.vtt",false)"#
        );
        assert_eq!(
            BridgeScript::SetSubtitleSource {
                url: None,
                enabled: false,
            }
            .render(),
            "window.__vistora?.setSubtitleSource(null,false)"
        );
    }

    #[test]
    fn loop_scripts_set_clear_and_drop_unusable_markers() {
        assert_eq!(
            BridgeScript::Loop {
                a: Some(10.0),
                b: Some(20.0),
            }
            .render(),
            "window.__vistora?.setLoop(10.000,20.000)"
        );
        assert_eq!(
            BridgeScript::Loop {
                a: Some(10.0),
                b: None,
            }
            .render(),
            "window.__vistora?.setLoop(10.000,null)"
        );
        assert_eq!(
            BridgeScript::Loop {
                a: None,
                b: Some(20.0),
            }
            .render(),
            "window.__vistora?.setLoop(null,20.000)"
        );
        assert_eq!(
            BridgeScript::Loop { a: None, b: None }.render(),
            "window.__vistora?.clearLoop()"
        );
        assert_eq!(
            BridgeScript::Loop {
                a: Some(f64::NAN),
                b: Some(f64::INFINITY),
            }
            .render(),
            "window.__vistora?.clearLoop()"
        );
        assert_eq!(
            PlayerLoopAction::from_markers(Some(f64::NAN), None),
            PlayerLoopAction::Clear
        );
        assert_eq!(
            PlayerLoopAction::from_markers(Some(10.0), None),
            PlayerLoopAction::Set {
                a: Some(10.0),
                b: None,
            }
        );
        assert_eq!(
            loop_script(PlayerLoopAction::Clear).render(),
            "window.__vistora?.clearLoop()"
        );
    }

    #[test]
    fn prefs_batch_scripts_preserve_order_and_mute_last() {
        let mut prefs = PlayerPrefsApply {
            volume: 0.8,
            muted: false,
            speed: 1.5,
            subtitle_size_percent: 125,
            subtitle_offset_secs: 0.5,
            audio_delay_secs: 0.05,
            ..PlayerPrefsApply::default()
        };
        prefs.preferences.audio.output_device =
            crate::state::player_ui_state::AudioOutputDeviceSelection::Named("pulse".to_string());
        prefs.preferences.audio.volume_ceiling_percent = 200;
        prefs.preferences.audio.replay_gain = crate::state::player_ui_state::ReplayGainMode::Album;
        prefs.preferences.audio.passthrough = crate::state::player_ui_state::AudioPassthrough::All;
        assert_eq!(
            prefs_apply_scripts(&prefs)
                .iter()
                .map(BridgeScript::render)
                .collect::<Vec<_>>(),
            vec![
                "window.__vistora?.setVolume(0.800)".to_string(),
                "window.__vistora?.setSpeed(1.500)".to_string(),
                "window.__vistora?.setSubSize(125)".to_string(),
                "window.__vistora?.setSubOffset(0.500)".to_string(),
            ],
            "WebView keeps its supported subset and ignores native-only audio prefs"
        );

        let muted = PlayerPrefsApply {
            muted: true,
            ..prefs
        };
        let scripts: Vec<String> = prefs_apply_scripts(&muted)
            .iter()
            .map(BridgeScript::render)
            .collect();
        assert_eq!(scripts.len(), 5, "muted adds exactly one toggle");
        assert_eq!(
            scripts.last().map(String::as_str),
            Some("window.__vistora?.toggleMute()"),
            "the mute toggle lands last (fresh page starts unmuted)"
        );
    }

    #[test]
    fn poll_and_resume_scripts_match_bridge_contract() {
        assert_eq!(
            BridgeScript::PollState {
                crop: None,
                controls_inset: None,
                menu: None,
            }
            .render(),
            "JSON.stringify(window.__vistora ? window.__vistora.state() : {})"
        );
        assert_eq!(
            resume_playback_scripts(12.5)
                .iter()
                .map(BridgeScript::render)
                .collect::<Vec<_>>(),
            vec![
                "window.__vistora?.seek(12.500)".to_string(),
                "window.__vistora?.play()".to_string(),
            ],
            "resume seeks to the saved position and then plays"
        );
    }

    #[test]
    fn seek_preview_scripts_render_contract_and_escape_labels() {
        assert_eq!(
            BridgeScript::SeekPreview(None).render(),
            "window.__vistora?.preview(null)"
        );
        let preview = SeekPreview {
            time_secs: 150.0,
            fraction: 0.25,
            bottom_px: 79.0,
            label: "2:30 · Act \"Two\"\\\n".to_string(),
        };
        assert_eq!(
            BridgeScript::SeekPreview(Some(preview)).render(),
            r#"window.__vistora?.preview({"time":150,"fraction":0.25,"bottom":79,"label":"2:30 · Act \"Two\"\\\n"})"#
        );
        for bad in [
            SeekPreview {
                time_secs: f64::NAN,
                fraction: 0.25,
                bottom_px: 79.0,
                label: "2:30".to_string(),
            },
            SeekPreview {
                time_secs: 150.0,
                fraction: f32::INFINITY,
                bottom_px: 79.0,
                label: "2:30".to_string(),
            },
            SeekPreview {
                time_secs: 150.0,
                fraction: 0.25,
                bottom_px: f32::NAN,
                label: "2:30".to_string(),
            },
        ] {
            assert_eq!(
                BridgeScript::SeekPreview(Some(bad)).render(),
                "window.__vistora?.preview(null)"
            );
        }
    }

    #[test]
    fn progressive_load_source_escapes_url_and_keeps_token() {
        assert_eq!(
            load_source_script("http://127.0.0.1:1/a.mp4", true, 3).render(),
            r#"window.__vistora?.loadSource("http://127.0.0.1:1/a.mp4",true,3)"#
        );
        assert_eq!(
            load_source_script("http://127.0.0.1:1/a.mp4", false, 0).render(),
            r#"window.__vistora?.loadSource("http://127.0.0.1:1/a.mp4",false,0)"#
        );
        assert_eq!(
            load_source_script("http://host/path?x=\"q\"&y=\\z\nnext", true, 9).render(),
            r#"window.__vistora?.loadSource("http://host/path?x=\"q\"&y=\\z\nnext",true,9)"#
        );
    }

    #[test]
    fn speed_scripts_clamp_to_the_webview_range() {
        assert_eq!(
            BridgeScript::SetSpeed(8.0).render(),
            "window.__vistora?.setSpeed(4.000)"
        );
        assert_eq!(
            BridgeScript::SetSpeed(0.1).render(),
            "window.__vistora?.setSpeed(0.250)"
        );
        assert_eq!(
            BridgeScript::SetSpeed(f32::NAN).render(),
            "window.__vistora?.setSpeed(1.000)"
        );
        let mut prefs = PlayerPrefsApply {
            speed: 16.0,
            ..PlayerPrefsApply::default()
        };
        assert_eq!(
            prefs_apply_scripts(&prefs)
                .iter()
                .map(BridgeScript::render)
                .find(|script| script.starts_with("window.__vistora?.setSpeed("))
                .as_deref(),
            Some("window.__vistora?.setSpeed(4.000)")
        );
        prefs.speed = 1.25;
        assert!(prefs_apply_scripts(&prefs).contains(&BridgeScript::SetSpeed(1.25)));
    }
}
