use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, ThemeStyled as _};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, Window,
    div, img, relative, rems,
};

use crate::components::controls::primary_button;
use crate::components::poster_card::{
    OVERLAY_BACKDROP_ALPHA, POSTER_HEIGHT_FACTOR, POSTER_WIDTH_REMS, artwork_scrim,
};
use crate::components::states::empty_state_with_icon;
use crate::state::downloads_state::{DownloadEntry, DownloadKind, DownloadStatus};
use crate::theme::{RADIUS_CARD_REMS, RADIUS_PILL_REMS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DownloadAction {
    Submit,
    Play(String),
    Pause(String),
    Resume(String),
    Cancel(String),
    Retry(String),
    Remove(String),
}

pub(crate) type ActionHandler = Rc<dyn Fn(DownloadAction, &mut Window, &mut App)>;

pub(crate) struct DownloadsRenderInputs<'a> {
    pub(crate) entries: &'a [DownloadEntry],
    pub(crate) add_input: &'a Entity<InputState>,
    pub(crate) add_error: Option<&'a str>,
    pub(crate) download_dir_label: &'a str,
    pub(crate) columns: usize,
    pub(crate) on_action: ActionHandler,
}

pub(crate) fn render(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(header(inputs.download_dir_label, cx));
    page = page.child(add_bar(inputs, cx));
    if inputs.entries.is_empty() {
        page = page.child(empty_downloads(cx));
    } else {
        let rows: Vec<AnyElement> = inputs
            .entries
            .chunks(inputs.columns.max(1))
            .map(|chunk| {
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .children(chunk.iter().map(|entry| {
                        download_card(entry, &inputs.on_action, cx).into_any_element()
                    }))
                    .into_any_element()
            })
            .collect();
        page = page.child(
            v_flex()
                .id("downloads-list")
                .test_support()
                .w_full()
                .min_w_0()
                .gap_4()
                .children(rows),
        );
    }
    page
}

fn header(download_dir_label: &str, cx: &mut App) -> impl IntoElement {
    let saving_label = format!("Saving to {download_dir_label}");
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("DOWNLOADS"),
        )
        .child(
            div()
                .id("downloads-title")
                .role(Role::Heading)
                .aria_label("Downloads")
                .test_support()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Downloads"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Paste a magnet or video link, or type a title to search for a source. Completed downloads stay on disk and join your local library.",
                ),
        )
        .child(
            h_flex()
                .id("downloads-folder")
                .role(Role::Label)
                .aria_label(saving_label.clone())
                .test_support()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size_3()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(saving_label),
        )
}

fn add_bar(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let on_action = inputs.on_action.clone();
    let mut column = v_flex().gap_1().w_full().child(
        h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(inputs.add_input)
                        .id("downloads-input")
                        .aria_label("Paste a magnet, video URL, or title to download")
                        .cleanable(true),
                ),
            )
            .child(
                primary_button("downloads-add", cx)
                    .icon(IconName::Download)
                    .label("DOWNLOAD")
                    .on_click(move |_, window, cx| {
                        on_action(DownloadAction::Submit, window, cx);
                    }),
            ),
    );
    if let Some(error) = inputs.add_error {
        column = column.child(
            div()
                .id("downloads-add-error")
                .role(Role::Status)
                .aria_label(error.to_string())
                .test_support()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(error.to_string()),
        );
    }
    column
}

fn empty_downloads(cx: &mut App) -> impl IntoElement {
    v_flex().id("downloads-empty").test_support().child(empty_state_with_icon(
        "No downloads yet",
        "Paste a magnet, video URL, or title above to start a download. Completed files land in your downloads folder and join your local library.",
        IconName::Download,
        None,
        cx,
    ))
}

fn artwork_layer(entry: &DownloadEntry, cx: &mut App) -> AnyElement {
    if let Some(path) = entry.poster_path.as_ref() {
        return img(path.clone())
            .absolute()
            .inset_0()
            .w_full()
            .h_full()
            .object_fit(gpui_kit::ObjectFit::Cover)
            .into_any_element();
    }
    let icon = match entry.kind {
        DownloadKind::Torrent => IconName::Magnet,
        DownloadKind::Link => IconName::Link,
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::linear_gradient(
            160.,
            gpui_kit::linear_color_stop(cx.theme().primary.alpha(0.18), 0.),
            gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
        ))
        .child(
            Icon::new(icon)
                .size_8()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

fn status_badge(entry: &DownloadEntry, cx: &mut App) -> AnyElement {
    let label = entry.status.badge_label();
    div()
        .id(format!("download-badge-{}", entry.id))
        .role(Role::Label)
        .aria_label(label)
        .test_support()
        .absolute()
        .top(rems(0.625))
        .right(rems(0.625))
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
        .px(rems(0.5))
        .py(rems(0.125))
        .text_size(rems(0.75))
        .font_semibold()
        .text_color(status_color(&entry.status, cx))
        .child(label)
        .into_any_element()
}

fn percent_chip(entry: &DownloadEntry, cx: &mut App) -> Option<AnyElement> {
    if !matches!(
        entry.status,
        DownloadStatus::Downloading { .. } | DownloadStatus::Paused { .. }
    ) {
        return None;
    }
    let percent = progress_percent_for_status(&entry.status)?;
    Some(
        div()
            .absolute()
            .top(rems(0.625))
            .left(rems(0.625))
            .rounded(rems(RADIUS_PILL_REMS))
            .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
            .px(rems(0.5))
            .py(rems(0.125))
            .text_size(rems(0.75))
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(format!("{percent}%"))
            .into_any_element(),
    )
}

fn progress_bar(entry_id: &str, percent: u8, cx: &mut App) -> AnyElement {
    let fraction = f32::from(percent.min(100)) / 100.0;
    div()
        .id(format!("download-progress-{entry_id}"))
        .role(Role::ProgressIndicator)
        .aria_label(format!("{percent}%"))
        .test_support()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(rems(0.375))
        .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
        .child(div().h_full().bg(cx.theme().primary).w(relative(fraction)))
        .into_any_element()
}

fn download_artwork(entry: &DownloadEntry, cx: &mut App) -> AnyElement {
    let mut artwork = div()
        .relative()
        .w_full()
        .h(rems(POSTER_WIDTH_REMS * POSTER_HEIGHT_FACTOR))
        .rounded(rems(RADIUS_CARD_REMS))
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .bg(cx.theme().secondary)
        .child(artwork_layer(entry, cx))
        .child(artwork_scrim(0.4, cx));
    if let Some(chip) = percent_chip(entry, cx) {
        artwork = artwork.child(chip);
    }
    if let Some(percent) = progress_percent_for_status(&entry.status) {
        artwork = artwork.child(progress_bar(&entry.id, percent, cx));
    }
    artwork.child(status_badge(entry, cx)).into_any_element()
}

fn progress_percent_for_status(status: &DownloadStatus) -> Option<u8> {
    match status {
        DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            ..
        }
        | DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => Some(clamp_percent(*progress_bytes, *total_bytes)),
        DownloadStatus::Completed { .. } => Some(100),
        DownloadStatus::Resolving | DownloadStatus::Failed { .. } | DownloadStatus::Cancelling => {
            None
        }
    }
}

fn status_color(status: &DownloadStatus, cx: &App) -> gpui_kit::Hsla {
    match status {
        DownloadStatus::Failed { .. } => cx.theme().danger,
        DownloadStatus::Paused { .. } | DownloadStatus::Resolving | DownloadStatus::Cancelling => {
            cx.theme().muted_foreground
        }
        DownloadStatus::Downloading { .. } | DownloadStatus::Completed { .. } => {
            cx.theme().foreground
        }
    }
}

fn status_actions(entry: &DownloadEntry) -> Vec<DownloadAction> {
    let id = &entry.id;
    match &entry.status {
        DownloadStatus::Completed { .. } => {
            vec![
                DownloadAction::Play(id.clone()),
                DownloadAction::Remove(id.clone()),
            ]
        }
        DownloadStatus::Downloading { .. } => {
            let mut actions = if entry.kind == DownloadKind::Torrent {
                vec![DownloadAction::Pause(id.clone())]
            } else {
                Vec::new()
            };
            actions.push(DownloadAction::Cancel(id.clone()));
            actions
        }
        DownloadStatus::Paused { .. } => vec![
            DownloadAction::Resume(id.clone()),
            DownloadAction::Cancel(id.clone()),
            DownloadAction::Remove(id.clone()),
        ],
        DownloadStatus::Failed { .. } => vec![
            DownloadAction::Retry(id.clone()),
            DownloadAction::Remove(id.clone()),
        ],
        DownloadStatus::Resolving => vec![DownloadAction::Cancel(id.clone())],
        DownloadStatus::Cancelling => Vec::new(),
    }
}

const fn action_presentation(action: &DownloadAction) -> (&'static str, &'static str, IconName) {
    match action {
        DownloadAction::Submit => ("add", "DOWNLOAD", IconName::Download),
        DownloadAction::Play(_) => ("play", "Play", IconName::Play),
        DownloadAction::Pause(_) => ("pause", "Pause", IconName::Pause),
        DownloadAction::Resume(_) => ("resume", "Resume", IconName::Play),
        DownloadAction::Cancel(_) => ("cancel", "Cancel", IconName::X),
        DownloadAction::Retry(_) => ("retry", "Retry", IconName::RotateCw),
        DownloadAction::Remove(_) => ("remove", "Remove", IconName::Trash),
    }
}

fn action_button(
    row_id: &str,
    action: DownloadAction,
    on_action: &ActionHandler,
    cx: &mut App,
) -> Button {
    let (prefix, label, icon) = action_presentation(&action);
    let primary = matches!(
        action,
        DownloadAction::Play(_) | DownloadAction::Resume(_) | DownloadAction::Retry(_)
    );
    let show_label = matches!(action, DownloadAction::Play(_));
    let id = format!("download-{prefix}-{row_id}");
    let on_action = on_action.clone();
    let button = if primary {
        Button::new(id).primary().small()
    } else {
        Button::new(id).ghost().small()
    };
    let mut button = button
        .rounded_full_style(cx)
        .icon(icon)
        .accessibility_label(label)
        .on_click(move |_, window, cx| on_action(action.clone(), window, cx));
    if show_label {
        button = button.label(label);
    } else {
        button = button.size(rems(1.75)).p_0();
    }
    button
}

fn action_buttons(entry: &DownloadEntry, on_action: &ActionHandler, cx: &mut App) -> AnyElement {
    let mut row = h_flex()
        .flex_wrap()
        .items_center()
        .gap(rems(0.375))
        .min_h(rems(1.75));
    for action in status_actions(entry) {
        row = row.child(action_button(&entry.id, action, on_action, cx));
    }
    row.into_any_element()
}

fn meta_line(entry: &DownloadEntry) -> String {
    entry
        .episode_label
        .as_deref()
        .filter(|label| !label.is_empty())
        .map_or_else(
            || format!("{} · {}", entry.kind.label(), entry.origin.label()),
            |episode| format!("{} · {episode}", entry.kind.label()),
        )
}

fn download_caption(
    entry: &DownloadEntry,
    status_line: String,
    on_action: &ActionHandler,
    cx: &mut App,
) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(0.25))
        .px(rems(0.125))
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(rems(0.90625))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(entry.title.clone()),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(rems(0.8125))
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(meta_line(entry)),
        )
        .child(
            div()
                .id(format!("download-status-{}", entry.id))
                .role(Role::Status)
                .aria_label(status_line.clone())
                .test_support()
                .w_full()
                .min_w_0()
                .text_size(rems(0.8125))
                .text_color(status_color(&entry.status, cx))
                .whitespace_nowrap()
                .text_ellipsis()
                .child(status_line),
        )
        .child(action_buttons(entry, on_action, cx))
        .into_any_element()
}

fn download_card(entry: &DownloadEntry, on_action: &ActionHandler, cx: &mut App) -> AnyElement {
    let status_line = status_text(&entry.status);
    v_flex()
        .id(format!("download-row-{}", entry.id))
        .role(Role::Group)
        .aria_label(format!("{} · {}", entry.title, status_line))
        .test_support()
        .w(rems(POSTER_WIDTH_REMS))
        .flex_shrink_0()
        .min_w_0()
        .gap(rems(0.5))
        .child(download_artwork(entry, cx))
        .child(download_caption(entry, status_line, on_action, cx))
        .into_any_element()
}

#[must_use]
pub(crate) fn clamp_percent(progress_bytes: u64, total_bytes: u64) -> u8 {
    if total_bytes == 0 {
        return 0;
    }
    let percent = u128::from(progress_bytes).saturating_mul(100) / u128::from(total_bytes);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

#[must_use]
pub(crate) fn format_download_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut divisor = 1u64;
    let mut unit = 0usize;
    while unit + 1 < UNITS.len() && bytes >= divisor.saturating_mul(1024) {
        divisor = divisor.saturating_mul(1024);
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let mut whole = bytes / divisor;
    let remainder = bytes % divisor;
    let mut tenth = (u128::from(remainder) * 10 + u128::from(divisor / 2)) / u128::from(divisor);
    if tenth >= 10 {
        whole = whole.saturating_add(1);
        tenth = 0;
    }
    let tenth = u8::try_from(tenth).unwrap_or(0);
    format!("{whole}.{tenth} {}", UNITS[unit])
}

#[must_use]
pub(crate) fn format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", format_download_bytes(bytes_per_sec))
}

#[must_use]
pub(crate) fn bounded_display(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        return flat;
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = flat.chars().take(keep).collect();
    out.push('…');
    out
}

fn display_file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

#[must_use]
pub(crate) fn status_text(status: &DownloadStatus) -> String {
    match status {
        DownloadStatus::Resolving => "Finding peers…".to_string(),
        DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            download_bps,
            peers,
        } => {
            let mut parts = vec![
                "Downloading".to_string(),
                format!("{}%", clamp_percent(*progress_bytes, *total_bytes)),
                format_speed(*download_bps),
            ];
            if let Some(peers) = peers {
                let noun = if *peers == 1 { "peer" } else { "peers" };
                parts.push(format!("{peers} {noun}"));
            }
            if *total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(*progress_bytes),
                    format_download_bytes(*total_bytes)
                ));
            } else {
                parts.push(format!(
                    "{} downloaded",
                    format_download_bytes(*progress_bytes)
                ));
            }
            parts.join(" · ")
        }
        DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => format!("Paused · {}%", clamp_percent(*progress_bytes, *total_bytes)),
        DownloadStatus::Completed { path } => {
            format!("Completed · {}", display_file_name(path))
        }
        DownloadStatus::Failed { message } => {
            format!("Failed · {}", bounded_display(message, 140))
        }
        DownloadStatus::Cancelling => "Stopping…".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn byte_and_speed_formatting_use_decimal_units() {
        assert_eq!(format_download_bytes(0), "0 B");
        assert_eq!(format_download_bytes(1023), "1023 B");
        assert_eq!(format_download_bytes(1024), "1.0 KB");
        assert_eq!(format_download_bytes(1_258_291), "1.2 MB");
        assert_eq!(format_download_bytes(1_395_864_371), "1.3 GB");
        assert_eq!(format_speed(1_258_291), "1.2 MB/s");
        assert_eq!(format_speed(0), "0 B/s");
    }

    #[test]
    fn percent_clamps_to_zero_through_one_hundred() {
        assert_eq!(clamp_percent(0, 0), 0);
        assert_eq!(clamp_percent(5, 0), 0);
        assert_eq!(clamp_percent(0, 100), 0);
        assert_eq!(clamp_percent(42, 100), 42);
        assert_eq!(clamp_percent(100, 100), 100);
        assert_eq!(clamp_percent(150, 100), 100);
        assert_eq!(clamp_percent(u64::MAX, u64::MAX), 100);
    }

    #[test]
    fn status_text_lines_cover_every_download_state() {
        assert_eq!(status_text(&DownloadStatus::Resolving), "Finding peers…");
        assert_eq!(
            status_text(&DownloadStatus::Failed {
                message: "torrent failed: metadata timed out after 5 minutes; check your connection, confirm seeders, then Retry".to_string(),
            }),
            "Failed · torrent failed: metadata timed out after 5 minutes; check your connection, confirm seeders, then Retry"
        );
        assert_eq!(
            status_text(&DownloadStatus::Downloading {
                progress_bytes: 12_582_912,
                total_bytes: 31_457_280,
                download_bps: 1_258_291,
                peers: Some(2),
            }),
            "Downloading · 40% · 1.2 MB/s · 2 peers · 12.0 MB of 30.0 MB"
        );
        assert_eq!(
            status_text(&DownloadStatus::Downloading {
                progress_bytes: 0,
                total_bytes: 0,
                download_bps: 0,
                peers: Some(1),
            }),
            "Downloading · 0% · 0 B/s · 1 peer · 0 B downloaded"
        );
        assert_eq!(
            status_text(&DownloadStatus::Paused {
                progress_bytes: 420,
                total_bytes: 1000,
            }),
            "Paused · 42%"
        );
        assert_eq!(
            status_text(&DownloadStatus::Completed {
                path: PathBuf::from("/tmp/downloads/Film/Movie.mkv"),
            }),
            "Completed · Movie.mkv"
        );
        assert_eq!(
            status_text(&DownloadStatus::Failed {
                message: "VPN is required".to_string(),
            }),
            "Failed · VPN is required"
        );
        assert_eq!(status_text(&DownloadStatus::Cancelling), "Stopping…");
    }

    #[test]
    fn finding_peers_status_offers_cancel_action() {
        use crate::state::downloads_state::DownloadOrigin;

        let entry = DownloadEntry {
            id: "resolve1".to_string(),
            title: "Movie".to_string(),
            origin: DownloadOrigin::Magnet {
                magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: PathBuf::from("/tmp/downloads/resolve1"),
            status: DownloadStatus::Resolving,
            session: crate::services::downloads_service::TorrentSessionMeta::default(),
        };
        assert_eq!(entry.status.badge_label(), "Finding peers…");
        assert_eq!(
            status_actions(&entry),
            vec![DownloadAction::Cancel("resolve1".to_string())]
        );
    }

    #[test]
    fn bounded_display_collapses_whitespace_and_truncates() {
        assert_eq!(bounded_display("  a\n b  ", 10), "a b");
        assert_eq!(bounded_display("0123456789abcdef", 8), "0123456…");
        assert_eq!(bounded_display("short", 10), "short");
    }
}
