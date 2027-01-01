use super::super::services::library_service::{self, TargetKind};
use super::super::services::playback_decision::{
    CompatStatus, FallbackReason, assess, classify_webview_error,
};
use super::super::services::remux_service;
use super::super::services::stream_format_service;
use super::super::services::{MediaKind, MediaRef};
use super::POSTER_GRID_GAP_REMS;

const MIN_GRID_COLUMNS: usize = 1;
const MAX_GRID_COLUMNS: usize = 8;

pub(crate) fn grid_columns(
    viewport_width: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
    padding_rems: f32,
    card_width_rems: f32,
) -> usize {
    let rem_px = rem_size.as_f32();
    if rem_px <= 0.0 {
        return MIN_GRID_COLUMNS;
    }
    let content_width = (viewport_width.as_f32() - padding_rems * 2.0 * rem_px).max(0.0);
    let card_width_px = card_width_rems * rem_px;
    let gap_px = POSTER_GRID_GAP_REMS * rem_px;
    let pitch_px = card_width_px + gap_px;
    let mut columns = 0usize;
    let mut row_width = 0.0;
    while columns < MAX_GRID_COLUMNS {
        let next_width = if columns == 0 {
            card_width_px
        } else {
            row_width + pitch_px
        };
        if next_width > content_width {
            break;
        }
        row_width = next_width;
        columns += 1;
    }
    columns.clamp(MIN_GRID_COLUMNS, MAX_GRID_COLUMNS)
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
