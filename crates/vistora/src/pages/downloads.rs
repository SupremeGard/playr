use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, rems,
};

use crate::components::controls::primary_button;
use crate::components::no_vpn::no_vpn_badge;
use crate::components::states::empty_state_with_icon;
use crate::services::downloads_service::{SeedingPolicy, ShareState};
use crate::state::downloads_state::{DownloadEntry, ExportDialog, RemoveConfirm, ShareEntry};

mod cards;
mod formatting;

use cards::download_card;
pub(crate) use formatting::{format_rate_limit, seeding_policy_label};
use formatting::{share_state_label, share_status_text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DownloadAction {
    Submit,
    Play(String),
    Pause(String),
    Resume(String),
    Cancel(String),
    Retry(String),
    RequestRemove(String),
    RemoveKeep(String),
    RemoveDelete(String),
    CancelRemoveConfirm,
    OpenShare,
    CloseShare,
    SubmitShare,
    CopyShareMagnet(String),
    PauseShare(String),
    ResumeShare(String),
    StopShare(String),
    ExportTorrent(String),
    ExportShare(String),
    ConfirmExport,
    CancelExport,
    SeedPromptAccept(String),
    SeedPromptDecline(String),
    PauseAll,
    ResumeAll,
    CycleSeedingPolicy,
    AdjustDownloadLimit(bool),
    AdjustUploadLimit(bool),
}

pub(crate) type ActionHandler = Rc<dyn Fn(DownloadAction, &mut Window, &mut App)>;

pub(crate) struct DownloadsRenderInputs<'a> {
    pub(crate) entries: &'a [DownloadEntry],
    pub(crate) shares: &'a [ShareEntry],
    pub(crate) unprotected_entries: &'a HashSet<String>,
    pub(crate) unprotected_shares: &'a HashSet<String>,
    pub(crate) add_input: &'a Entity<InputState>,
    pub(crate) share_input: &'a Entity<InputState>,
    pub(crate) export_input: &'a Entity<InputState>,
    pub(crate) add_error: Option<&'a str>,
    pub(crate) share_dialog_open: bool,
    pub(crate) share_busy: bool,
    pub(crate) share_error: Option<&'a str>,
    pub(crate) share_feedback: Option<&'a str>,
    pub(crate) export_dialog: Option<&'a ExportDialog>,
    pub(crate) export_feedback: Option<&'a str>,
    pub(crate) remove_confirm: Option<&'a RemoveConfirm>,
    pub(crate) download_dir_label: &'a str,
    pub(crate) seeding_policy: SeedingPolicy,
    pub(crate) download_limit_bps: u32,
    pub(crate) upload_limit_bps: u32,
    pub(crate) columns: usize,
    pub(crate) on_action: ActionHandler,
}

pub(crate) fn render(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let mut page = v_flex().gap_3().p_6().pb(rems(4.0)).min_w_0();
    page = page.child(header(inputs, cx));
    if let Some(dialog) = share_dialog(inputs, cx) {
        page = page.child(dialog);
    }
    page = page.child(add_bar(inputs, cx));
    if let Some(dialog) = export_dialog(inputs, cx) {
        page = page.child(dialog);
    }
    if let Some(confirm) = remove_confirm(inputs, cx) {
        page = page.child(confirm);
    }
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
                        download_card(
                            entry,
                            inputs.unprotected_entries.contains(&entry.id),
                            &inputs.on_action,
                            cx,
                        )
                        .into_any_element()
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
    page = page.child(controls_row(inputs, cx));
    if let Some(rows) = feedback_rows(inputs, cx) {
        page = page.child(rows);
    }
    if !inputs.shares.is_empty() {
        page = page.child(shares_section(inputs, cx));
    }
    page
}

fn header(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let saving_label = format!("Saving to {}", inputs.download_dir_label);
    v_flex()
        .gap_1()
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
                    "Download magnets and links, share files or folders in place, export .torrent files, and manage seeding and limits.",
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

fn controls_row(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let on_action = inputs.on_action.clone();
    h_flex()
        .id("downloads-toolbar")
        .test_support()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child({
            let on_action = on_action.clone();
            Button::new("downloads-share-open")
                .outline()
                .xsmall()
                .icon(IconName::FolderOpen)
                .label("Share…")
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::OpenShare, window, cx);
                })
        })
        .child({
            let on_action = on_action.clone();
            Button::new("downloads-pause-all")
                .ghost()
                .xsmall()
                .icon(IconName::Pause)
                .tooltip("Pause all transfers")
                .accessibility_label("Pause all")
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::PauseAll, window, cx);
                })
        })
        .child({
            let on_action = on_action.clone();
            Button::new("downloads-resume-all")
                .ghost()
                .xsmall()
                .icon(IconName::Play)
                .tooltip("Resume all transfers")
                .accessibility_label("Resume all")
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::ResumeAll, window, cx);
                })
        })
        .child({
            let on_action = on_action.clone();
            Button::new("downloads-seeding-toggle")
                .ghost()
                .xsmall()
                .label(format!(
                    "Seeding: {}",
                    seeding_policy_label(inputs.seeding_policy)
                ))
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::CycleSeedingPolicy, window, cx);
                })
        })
        .child(
            h_flex()
                .id("downloads-limits")
                .test_support()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(limit_control(
                    LimitKind::Download,
                    inputs.download_limit_bps,
                    &on_action,
                    cx,
                ))
                .child(limit_control(
                    LimitKind::Upload,
                    inputs.upload_limit_bps,
                    &on_action,
                    cx,
                )),
        )
}

fn share_dialog(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    if !inputs.share_dialog_open {
        return None;
    }
    let on_action = inputs.on_action.clone();
    let mut panel = v_flex()
        .id("downloads-share-dialog")
        .role(Role::Dialog)
        .aria_label("Share a file or folder")
        .test_support()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Share a file or folder"),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Playr hashes the source in memory and verifies every piece before announcing it. Nothing is written into the source folder; symlinks and special files are refused.",
                ),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(inputs.share_input)
                            .id("downloads-share-input")
                            .aria_label("File or folder path to share"),
                    ),
                )
                .child({
                    let on_action = on_action.clone();
                    primary_button("downloads-share-submit", cx)
                        .label("Share")
                        .on_click(move |_, window, cx| {
                            on_action(DownloadAction::SubmitShare, window, cx);
                        })
                })
                .child(
                    Button::new("downloads-share-close")
                        .ghost()
                        .small()
                        .label("Cancel")
                        .on_click(move |_, window, cx| {
                            on_action(DownloadAction::CloseShare, window, cx);
                        }),
                ),
        );
    if inputs.share_busy {
        panel = panel.child(
            div()
                .id("downloads-share-status")
                .role(Role::Status)
                .aria_label("Preparing share…")
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Preparing share…"),
        );
    } else if let Some(error) = inputs.share_error {
        panel = panel.child(
            div()
                .id("downloads-share-error")
                .role(Role::Status)
                .aria_label(error.to_string())
                .test_support()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error.to_string()),
        );
    }
    Some(panel.into_any_element())
}

#[derive(Clone, Copy)]
enum LimitKind {
    Download,
    Upload,
}

impl LimitKind {
    const fn id_prefix(self) -> &'static str {
        match self {
            Self::Download => "downloads-limit-download",
            Self::Upload => "downloads-limit-upload",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Download => "Download limit",
            Self::Upload => "Upload limit",
        }
    }

    const fn direction_label(self) -> &'static str {
        match self {
            Self::Download => "Download",
            Self::Upload => "Upload",
        }
    }

    const fn adjust(self, increase: bool) -> DownloadAction {
        match self {
            Self::Download => DownloadAction::AdjustDownloadLimit(increase),
            Self::Upload => DownloadAction::AdjustUploadLimit(increase),
        }
    }
}

fn limit_control(
    kind: LimitKind,
    bps: u32,
    on_action: &ActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let id_prefix = kind.id_prefix();
    let label = kind.label();
    let label_text = format_rate_limit(bps);
    let down_action = kind.adjust(false);
    let up_action = kind.adjust(true);
    let on_down = on_action.clone();
    let on_up = on_action.clone();
    h_flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(kind.direction_label()),
        )
        .child(
            Button::new(format!("{id_prefix}-down"))
                .ghost()
                .xsmall()
                .icon(IconName::Minus)
                .accessibility_label(format!("Decrease {label}"))
                .on_click(move |_, window, cx| {
                    on_down(down_action.clone(), window, cx);
                }),
        )
        .child(
            div()
                .id(format!("{id_prefix}-label"))
                .role(Role::Label)
                .aria_label(label_text.clone())
                .test_support()
                .min_w(rems(4.0))
                .text_center()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(label_text),
        )
        .child(
            Button::new(format!("{id_prefix}-up"))
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .accessibility_label(format!("Increase {label}"))
                .on_click(move |_, window, cx| {
                    on_up(up_action.clone(), window, cx);
                }),
        )
}

fn feedback_rows(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    if inputs.share_feedback.is_none() && inputs.export_feedback.is_none() {
        return None;
    }
    let mut column = v_flex().gap_1().w_full().min_w_0();
    if let Some(feedback) = inputs.share_feedback {
        column = column.child(
            div()
                .id("downloads-share-feedback")
                .role(Role::Status)
                .aria_label(feedback.to_string())
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(feedback.to_string()),
        );
    }
    if let Some(feedback) = inputs.export_feedback {
        column = column.child(
            div()
                .id("downloads-export-feedback")
                .role(Role::Status)
                .aria_label(feedback.to_string())
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(feedback.to_string()),
        );
    }
    Some(column.into_any_element())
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

fn export_dialog(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let dialog = inputs.export_dialog?;
    let on_action = inputs.on_action.clone();
    let mut panel = v_flex()
        .id("downloads-export-dialog")
        .role(Role::Dialog)
        .aria_label(format!("Export .torrent for {}", dialog.title))
        .test_support()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!("Export .torrent for “{}”", dialog.title)),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Existing files are never overwritten; choose a new absolute path ending in .torrent."),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(inputs.export_input)
                            .id("downloads-export-input")
                            .aria_label("Export .torrent destination"),
                    ),
                )
                .child({
                    let on_action = on_action.clone();
                    primary_button("downloads-export-confirm", cx)
                        .label("Export")
                        .on_click(move |_, window, cx| {
                            on_action(DownloadAction::ConfirmExport, window, cx);
                        })
                })
                .child(
                    Button::new("downloads-export-cancel")
                        .ghost()
                        .small()
                        .label("Cancel")
                        .on_click(move |_, window, cx| {
                            on_action(DownloadAction::CancelExport, window, cx);
                        }),
                ),
        );
    if let Some(error) = dialog.error.as_deref() {
        panel = panel.child(
            div()
                .id("downloads-export-error")
                .role(Role::Status)
                .aria_label(error.to_string())
                .test_support()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error.to_string()),
        );
    }
    Some(panel.into_any_element())
}

fn remove_confirm(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let confirm = inputs.remove_confirm?;
    let on_action = inputs.on_action.clone();
    let id = confirm.entry_id.clone();
    let mut panel = v_flex()
        .id("downloads-remove-confirm")
        .role(Role::Dialog)
        .aria_label(format!("Remove {}", confirm.title))
        .test_support()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!("Remove “{}”?", confirm.title)),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Keep files removes only the list entry. Delete files removes only the listed regular files; folders and unrelated entries stay.",
                ),
        );
    if confirm.paths.is_empty() {
        panel = panel.child(remove_confirm_no_files(cx));
    } else {
        panel = panel.child(remove_confirm_paths(confirm, cx));
    }
    if let Some(error) = confirm.error.as_deref() {
        panel = panel.child(remove_confirm_error(error, cx));
    }
    Some(
        panel
            .child(remove_confirm_actions(
                &id,
                confirm.error.as_deref(),
                &on_action,
            ))
            .into_any_element(),
    )
}

fn remove_confirm_no_files(cx: &mut App) -> impl IntoElement {
    div()
        .id("downloads-remove-no-files")
        .role(Role::Label)
        .aria_label("No files are listed")
        .test_support()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child("No files are listed.")
}

fn remove_confirm_paths(confirm: &RemoveConfirm, cx: &mut App) -> impl IntoElement {
    v_flex()
        .id("downloads-remove-paths")
        .test_support()
        .w_full()
        .min_w_0()
        .gap_1()
        .children(confirm.paths.iter().enumerate().map(|(index, path)| {
            let label = path.display().to_string();
            div()
                .id(format!("downloads-remove-path-{index}"))
                .role(Role::Label)
                .aria_label(label.clone())
                .test_support()
                .text_xs()
                .text_color(cx.theme().foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label)
        }))
}

fn remove_confirm_error(error: &str, cx: &mut App) -> impl IntoElement {
    div()
        .id("downloads-remove-error")
        .role(Role::Status)
        .aria_label(error.to_string())
        .test_support()
        .text_xs()
        .text_color(cx.theme().danger)
        .child(error.to_string())
}

fn remove_confirm_actions(
    id: &str,
    error: Option<&str>,
    on_action: &ActionHandler,
) -> impl IntoElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child({
            let on_action = on_action.clone();
            let keep_id = id.to_string();
            Button::new("downloads-remove-keep")
                .outline()
                .small()
                .label("Keep files")
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::RemoveKeep(keep_id.clone()), window, cx);
                })
        })
        .child({
            let on_action = on_action.clone();
            let delete_id = id.to_string();
            Button::new("downloads-remove-delete")
                .danger()
                .small()
                .label("Delete files")
                .disabled(error.is_some())
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::RemoveDelete(delete_id.clone()), window, cx);
                })
        })
        .child({
            let on_action = on_action.clone();
            Button::new("downloads-remove-cancel")
                .ghost()
                .small()
                .label("Cancel")
                .on_click(move |_, window, cx| {
                    on_action(DownloadAction::CancelRemoveConfirm, window, cx);
                })
        })
}

fn shares_section(inputs: &DownloadsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    v_flex()
        .id("downloads-shares")
        .w_full()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Sharing"),
        )
        .children(inputs.shares.iter().map(|share| {
            share_row(
                share,
                inputs.unprotected_shares.contains(&share.id),
                &inputs.on_action,
                cx,
            )
            .into_any_element()
        }))
}

fn share_row(
    share: &ShareEntry,
    unprotected: bool,
    on_action: &ActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let status_line = share_status_text(&share.progress);
    let magnet_label = format!("Magnet for {}", share.name);
    v_flex()
        .id(format!("share-row-{}", share.id))
        .role(Role::Group)
        .aria_label(format!("{} · {status_line}", share.name))
        .test_support()
        .w_full()
        .min_w_0()
        .gap_1()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(share.name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().primary)
                        .child(share_state_label(share.progress.state)),
                )
                .when(unprotected, |this| {
                    this.child(no_vpn_badge(
                        format!("share-no-vpn-{}", share.id),
                        Role::Status,
                        cx,
                    ))
                }),
        )
        .child(
            div()
                .id(format!("share-status-{}", share.id))
                .role(Role::Status)
                .aria_label(status_line.clone())
                .test_support()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(share_status_color(share.progress.state, cx))
                .whitespace_nowrap()
                .text_ellipsis()
                .child(status_line),
        )
        .child(
            div()
                .id(format!("share-infohash-{}", share.id))
                .role(Role::Label)
                .aria_label(share.infohash.clone())
                .test_support()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(format!("Info hash: {}", share.infohash)),
        )
        .child(
            div()
                .id(format!("share-magnet-{}", share.id))
                .role(Role::Label)
                .aria_label(share.magnet.clone())
                .test_support()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(format!("{magnet_label}: {}", share.magnet)),
        )
        .child(share_actions(share, on_action))
}

fn share_actions(share: &ShareEntry, on_action: &ActionHandler) -> impl IntoElement {
    let mut actions = h_flex().flex_wrap().items_center().gap_2();
    actions = actions.child({
        let on_action = on_action.clone();
        let id = share.id.clone();
        Button::new(format!("share-copy-{}", share.id))
            .outline()
            .small()
            .icon(IconName::Copy)
            .label("Copy magnet")
            .on_click(move |_, window, cx| {
                on_action(DownloadAction::CopyShareMagnet(id.clone()), window, cx);
            })
    });
    actions = actions.child({
        let on_action = on_action.clone();
        let id = share.id.clone();
        Button::new(format!("share-export-{}", share.id))
            .ghost()
            .small()
            .icon(IconName::Download)
            .label("Export .torrent")
            .on_click(move |_, window, cx| {
                on_action(DownloadAction::ExportShare(id.clone()), window, cx);
            })
    });
    match share.progress.state {
        ShareState::Paused => {
            actions = actions.child({
                let on_action = on_action.clone();
                let id = share.id.clone();
                Button::new(format!("share-resume-{}", share.id))
                    .ghost()
                    .small()
                    .icon(IconName::Play)
                    .label("Resume")
                    .on_click(move |_, window, cx| {
                        on_action(DownloadAction::ResumeShare(id.clone()), window, cx);
                    })
            });
        }
        ShareState::Checking | ShareState::Seeding => {
            actions = actions.child({
                let on_action = on_action.clone();
                let id = share.id.clone();
                Button::new(format!("share-pause-{}", share.id))
                    .ghost()
                    .small()
                    .icon(IconName::Pause)
                    .label("Pause")
                    .on_click(move |_, window, cx| {
                        on_action(DownloadAction::PauseShare(id.clone()), window, cx);
                    })
            });
        }
        ShareState::Failed | ShareState::Stopped => {}
    }
    actions = actions.child({
        let on_action = on_action.clone();
        let id = share.id.clone();
        Button::new(format!("share-stop-{}", share.id))
            .ghost()
            .small()
            .icon(IconName::X)
            .label("Stop")
            .on_click(move |_, window, cx| {
                on_action(DownloadAction::StopShare(id.clone()), window, cx);
            })
    });
    actions
}

fn share_status_color(state: ShareState, cx: &App) -> gpui_kit::Hsla {
    match state {
        ShareState::Failed => cx.theme().danger,
        ShareState::Paused | ShareState::Stopped | ShareState::Checking => {
            cx.theme().muted_foreground
        }
        ShareState::Seeding => cx.theme().primary,
    }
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

#[cfg(test)]
mod tests;
