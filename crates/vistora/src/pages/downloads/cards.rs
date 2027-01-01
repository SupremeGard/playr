use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, ThemeStyled as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, div, img,
    relative, rems,
};

use crate::components::no_vpn::no_vpn_badge;
use crate::components::poster_card::{
    BadgeCorner, OVERLAY_BACKDROP_ALPHA, POSTER_HEIGHT_FACTOR, POSTER_WIDTH_REMS,
    artwork_badge_shell, artwork_scrim,
};
use crate::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadStatus, can_cancel_entry,
};
use crate::theme::{RADIUS_CARD_REMS, RADIUS_PILL_REMS};

use super::formatting::{clamp_percent, status_text};
use super::{ActionHandler, DownloadAction};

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
    artwork_badge_shell(
        BadgeCorner::TopRight,
        cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA),
    )
    .id(format!("download-badge-{}", entry.id))
    .role(Role::Label)
    .aria_label(label)
    .test_support()
    .text_size(rems(0.75))
    .font_semibold()
    .text_color(status_color(&entry.status, cx))
    .child(label)
    .into_any_element()
}

fn percent_chip(entry: &DownloadEntry, cx: &mut App) -> Option<AnyElement> {
    if !matches!(
        entry.status,
        DownloadStatus::Checking { .. }
            | DownloadStatus::Downloading { .. }
            | DownloadStatus::Paused { .. }
            | DownloadStatus::Seeding { .. }
    ) {
        return None;
    }
    let percent = progress_percent_for_status(&entry.status)?;
    Some(
        artwork_badge_shell(
            BadgeCorner::TopLeft,
            cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA),
        )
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

pub(super) fn play_action(entry: &DownloadEntry) -> Option<DownloadAction> {
    status_actions(entry)
        .into_iter()
        .find(|action| matches!(action, DownloadAction::Play(_)))
}

pub(super) fn below_card_actions(entry: &DownloadEntry) -> Vec<DownloadAction> {
    status_actions(entry)
        .into_iter()
        .filter(|action| !matches!(action, DownloadAction::Play(_)))
        .collect()
}

fn download_artwork(entry: &DownloadEntry, on_action: &ActionHandler, cx: &mut App) -> AnyElement {
    let mut artwork = div()
        .id(format!("download-artwork-{}", entry.id))
        .test_support()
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
    artwork = artwork.child(status_badge(entry, cx));
    if let Some(action) = play_action(entry) {
        artwork = artwork.child(card_play_button(entry, action, on_action, cx));
    }
    artwork.into_any_element()
}

fn card_play_button(
    entry: &DownloadEntry,
    action: DownloadAction,
    on_action: &ActionHandler,
    cx: &mut App,
) -> AnyElement {
    div()
        .id(format!("download-play-overlay-{}", entry.id))
        .test_support()
        .absolute()
        .bottom(rems(0.5))
        .left(rems(0.5))
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
        .p(rems(0.1875))
        .child(action_button(&entry.id, action, on_action, cx))
        .into_any_element()
}

fn progress_percent_for_status(status: &DownloadStatus) -> Option<u8> {
    match status {
        DownloadStatus::Checking {
            progress_bytes,
            total_bytes,
        }
        | DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            ..
        }
        | DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => Some(clamp_percent(*progress_bytes, *total_bytes)),
        DownloadStatus::Seeding { .. } | DownloadStatus::Completed { .. } => Some(100),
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
        DownloadStatus::Checking { .. } => cx.theme().primary,
        DownloadStatus::Downloading { .. }
        | DownloadStatus::Seeding { .. }
        | DownloadStatus::Completed { .. } => cx.theme().foreground,
    }
}

pub(super) fn status_actions(entry: &DownloadEntry) -> Vec<DownloadAction> {
    let id = &entry.id;
    match &entry.status {
        DownloadStatus::Completed { .. } => {
            let mut actions = vec![DownloadAction::Play(id.clone())];
            if entry.kind == DownloadKind::Torrent {
                actions.push(DownloadAction::ExportTorrent(id.clone()));
            }
            actions.push(DownloadAction::RequestRemove(id.clone()));
            actions
        }
        DownloadStatus::Seeding { .. } => {
            let mut actions = vec![
                DownloadAction::Play(id.clone()),
                DownloadAction::Pause(id.clone()),
            ];
            if entry.kind == DownloadKind::Torrent {
                actions.push(DownloadAction::ExportTorrent(id.clone()));
            }
            actions.push(DownloadAction::RequestRemove(id.clone()));
            actions
        }
        DownloadStatus::Checking { .. } => {
            let mut actions = vec![DownloadAction::Pause(id.clone())];
            if can_cancel_entry(entry) {
                actions.push(DownloadAction::Cancel(id.clone()));
            }
            actions
        }
        DownloadStatus::Downloading { .. } => {
            let mut actions = if entry.kind == DownloadKind::Torrent {
                vec![DownloadAction::Pause(id.clone())]
            } else {
                Vec::new()
            };
            if can_cancel_entry(entry) {
                actions.push(DownloadAction::Cancel(id.clone()));
            }
            actions
        }
        DownloadStatus::Paused { .. } => {
            let mut actions = vec![DownloadAction::Resume(id.clone())];
            if can_cancel_entry(entry) {
                actions.push(DownloadAction::Cancel(id.clone()));
            }
            actions.push(DownloadAction::RequestRemove(id.clone()));
            actions
        }
        DownloadStatus::Failed { .. } => vec![
            DownloadAction::Retry(id.clone()),
            DownloadAction::RequestRemove(id.clone()),
        ],
        DownloadStatus::Resolving => vec![DownloadAction::Cancel(id.clone())],
        DownloadStatus::Cancelling => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActionPresentation {
    pub(super) prefix: &'static str,
    pub(super) label: &'static str,
    pub(super) icon: IconName,
}

pub(super) const fn action_presentation(action: &DownloadAction) -> ActionPresentation {
    const fn new(prefix: &'static str, label: &'static str, icon: IconName) -> ActionPresentation {
        ActionPresentation {
            prefix,
            label,
            icon,
        }
    }
    match action {
        DownloadAction::Submit => new("add", "DOWNLOAD", IconName::Download),
        DownloadAction::Play(_) => new("play", "Play", IconName::Play),
        DownloadAction::Pause(_) => new("pause", "Pause", IconName::Pause),
        DownloadAction::Resume(_) => new("resume", "Resume", IconName::Play),
        DownloadAction::Cancel(_) => new("cancel", "Cancel", IconName::X),
        DownloadAction::Retry(_) => new("retry", "Retry", IconName::RotateCw),
        DownloadAction::ExportTorrent(_) => new("export", "Export .torrent", IconName::Download),
        DownloadAction::RequestRemove(_) => new("remove", "Remove", IconName::Trash),
        DownloadAction::RemoveKeep(_) => new("remove-keep", "Keep files", IconName::Check),
        DownloadAction::RemoveDelete(_) => new("remove-delete", "Delete files", IconName::Trash),
        DownloadAction::CancelRemoveConfirm => new("remove-cancel", "Cancel", IconName::X),
        DownloadAction::OpenShare => new("share-open", "Share…", IconName::FolderOpen),
        DownloadAction::CloseShare => new("share-close", "Close", IconName::X),
        DownloadAction::SubmitShare => new("share-submit", "Share", IconName::FolderOpen),
        DownloadAction::CopyShareMagnet(_) => new("share-copy", "Copy magnet", IconName::Copy),
        DownloadAction::PauseShare(_) => new("share-pause", "Pause", IconName::Pause),
        DownloadAction::ResumeShare(_) => new("share-resume", "Resume", IconName::Play),
        DownloadAction::StopShare(_) => new("share-stop", "Stop", IconName::X),
        DownloadAction::ExportShare(_) => {
            new("share-export", "Export .torrent", IconName::Download)
        }
        DownloadAction::ConfirmExport => new("export-confirm", "Export", IconName::Download),
        DownloadAction::CancelExport => new("export-cancel", "Cancel", IconName::X),
        DownloadAction::SeedPromptAccept(_) => new("seed-yes", "Seed", IconName::Play),
        DownloadAction::SeedPromptDecline(_) => new("seed-no", "Stop seeding", IconName::X),
        DownloadAction::PauseAll => new("pause-all", "Pause all", IconName::Pause),
        DownloadAction::ResumeAll => new("resume-all", "Resume all", IconName::Play),
        DownloadAction::CycleSeedingPolicy => {
            new("seeding-policy", "Seeding policy", IconName::Magnet)
        }
        DownloadAction::AdjustDownloadLimit(_) => {
            new("download-limit", "Download limit", IconName::Minus)
        }
        DownloadAction::AdjustUploadLimit(_) => new("upload-limit", "Upload limit", IconName::Plus),
    }
}

fn action_button(
    row_id: &str,
    action: DownloadAction,
    on_action: &ActionHandler,
    cx: &mut App,
) -> Button {
    let presentation = action_presentation(&action);
    let primary = matches!(
        action,
        DownloadAction::Play(_) | DownloadAction::Resume(_) | DownloadAction::Retry(_)
    );
    let show_label = matches!(
        action,
        DownloadAction::Play(_) | DownloadAction::ExportTorrent(_)
    );
    let id = format!("download-{}-{row_id}", presentation.prefix);
    let on_action = on_action.clone();
    let button = if primary {
        Button::new(id).primary().small()
    } else {
        Button::new(id).ghost().small()
    };
    let mut button = button
        .rounded_full_style(cx)
        .icon(presentation.icon)
        .accessibility_label(presentation.label)
        .on_click(move |_, window, cx| on_action(action.clone(), window, cx));
    if show_label {
        button = button.label(presentation.label);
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
    for action in below_card_actions(entry) {
        row = row.child(action_button(&entry.id, action, on_action, cx));
    }
    row.into_any_element()
}

fn seeding_prompt(
    entry: &DownloadEntry,
    on_action: &ActionHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    if !entry.seeding_prompt {
        return None;
    }
    let accept_action = DownloadAction::SeedPromptAccept(entry.id.clone());
    let decline_action = DownloadAction::SeedPromptDecline(entry.id.clone());
    let accept = action_presentation(&accept_action);
    let decline = action_presentation(&decline_action);
    Some(
        v_flex()
            .id(format!("download-seed-prompt-{}", entry.id))
            .role(Role::Group)
            .aria_label(format!("Keep seeding {}?", entry.title))
            .test_support()
            .w_full()
            .min_w_0()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(cx.theme().background)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Keep seeding “{}”?", entry.title)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child({
                        let on_action = on_action.clone();
                        let accept_action = accept_action.clone();
                        Button::new(format!("download-{}-{}", accept.prefix, entry.id))
                            .primary()
                            .xsmall()
                            .label(accept.label)
                            .on_click(move |_, window, cx| {
                                on_action(accept_action.clone(), window, cx);
                            })
                    })
                    .child({
                        let on_action = on_action.clone();
                        let decline_action = decline_action.clone();
                        Button::new(format!("download-{}-{}", decline.prefix, entry.id))
                            .ghost()
                            .xsmall()
                            .label(decline.label)
                            .on_click(move |_, window, cx| {
                                on_action(decline_action.clone(), window, cx);
                            })
                    }),
            )
            .into_any_element(),
    )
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
    unprotected: bool,
    on_action: &ActionHandler,
    cx: &mut App,
) -> AnyElement {
    let mut caption = v_flex()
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
        );
    if unprotected {
        caption = caption.child(h_flex().w_full().min_w_0().child(no_vpn_badge(
            format!("download-no-vpn-{}", entry.id),
            Role::Status,
            cx,
        )));
    }
    caption = caption.child(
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
    );
    if let Some(prompt) = seeding_prompt(entry, on_action, cx) {
        caption = caption.child(prompt);
    }
    caption
        .child(action_buttons(entry, on_action, cx))
        .into_any_element()
}

pub(super) fn download_card(
    entry: &DownloadEntry,
    unprotected: bool,
    on_action: &ActionHandler,
    cx: &mut App,
) -> AnyElement {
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
        .child(download_artwork(entry, on_action, cx))
        .child(download_caption(
            entry,
            status_line,
            unprotected,
            on_action,
            cx,
        ))
        .into_any_element()
}
