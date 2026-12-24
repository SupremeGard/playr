use super::super::services::library_service::{self, TargetKind};
use super::super::services::playback_decision::{
    CompatStatus, FallbackReason, assess, classify_webview_error,
};
use super::super::services::remux_service;
use super::super::services::stream_format_service;
use super::super::services::{MediaKind, MediaRef};
use super::super::theme::{self, REM_BASE_PX};
use super::GRID_CARD_PITCH_PX;

pub(crate) fn grid_columns(viewport_width: gpui_kit::Pixels) -> usize {
    let viewport_px = viewport_width.as_f32();
    let horizontal_padding = theme::page_padding_rems(viewport_px) * 2.0 * REM_BASE_PX;
    let content_width = (viewport_px - horizontal_padding).max(0.0);
    let mut columns = 0;
    let mut used = 0.0;
    while columns < 8 && used + GRID_CARD_PITCH_PX <= content_width {
        columns += 1;
        used += GRID_CARD_PITCH_PX;
    }
    columns.clamp(2, 8)
}

pub(crate) fn mark_unavailable_by_id(items: &mut [MediaRef], id: &str) {
    for item in items.iter_mut() {
        if item.id == id {
            item.available = false;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProbedDirectAction {
    Play,
    Remux,
    External(FallbackReason),
}

pub(crate) fn probed_direct_action(
    target: &str,
    probe: Option<&remux_service::CodecProbe>,
) -> ProbedDirectAction {
    let Some(probe) = probe else {
        return ProbedDirectAction::Play;
    };
    let probed = assess(target, Some(probe));
    if probed.compat != CompatStatus::ExternalOnly {
        return ProbedDirectAction::Play;
    }
    if remux_service::remux_plan(probe).is_some() {
        return ProbedDirectAction::Remux;
    }
    ProbedDirectAction::External(probed.reason.unwrap_or(FallbackReason::UnsupportedMedia))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoRemuxRoute {
    LocalFile,
    Remote,
}

pub(crate) fn auto_remux_route_after_runtime_error(
    target: &str,
    error_code: i64,
) -> Option<AutoRemuxRoute> {
    use super::super::services::playback_decision::MediaErrorKind;

    if !matches!(
        classify_webview_error(error_code),
        MediaErrorKind::DecoderFailure | MediaErrorKind::UnsupportedMedia
    ) {
        return None;
    }
    match library_service::classify(target) {
        TargetKind::LocalFile => Some(AutoRemuxRoute::LocalFile),
        TargetKind::DirectMedia if stream_format_service::is_video_file_target(target) => {
            Some(AutoRemuxRoute::Remote)
        }
        _ => None,
    }
}

pub(crate) fn parse_tmdb_id(id: &str) -> Option<(String, i64)> {
    let rest = id.strip_prefix("tmdb-")?;
    let (kind, num) = rest.split_once('-')?;
    if kind != "movie" && kind != "tv" {
        return None;
    }
    Some((kind.to_string(), num.parse().ok()?))
}

#[must_use]
pub(crate) const fn details_tmdb_media_type(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => "tv",
        MediaKind::Movie
        | MediaKind::LocalVideo
        | MediaKind::LocalAudio
        | MediaKind::ExternalRef
        | MediaKind::Generic => "movie",
    }
}
