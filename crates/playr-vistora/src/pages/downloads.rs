use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, ThemeStyled as _,
};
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
use crate::services::downloads_service::{
    SeedingPolicy, ShareProgress, ShareState, rate_limit_from_step, rate_limit_step,
};
use crate::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadStatus, ExportDialog, RemoveConfirm, ShareEntry,
    can_cancel_entry,
};
use crate::theme::{RADIUS_CARD_REMS, RADIUS_PILL_REMS};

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
                    "downloads-limit-download",
                    "Download limit",
                    inputs.download_limit_bps,
                    true,
                    &on_action,
                    cx,
                ))
                .child(limit_control(
                    "downloads-limit-upload",
                    "Upload limit",
                    inputs.upload_limit_bps,
                    false,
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

fn limit_control(
    id_prefix: &'static str,
    label: &'static str,
    bps: u32,
    download: bool,
    on_action: &ActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let label_text = format_rate_limit(bps);
    let down_action = if download {
        DownloadAction::AdjustDownloadLimit(false)
    } else {
        DownloadAction::AdjustUploadLimit(false)
    };
    let up_action = if download {
        DownloadAction::AdjustDownloadLimit(true)
    } else {
        DownloadAction::AdjustUploadLimit(true)
    };
    let on_down = on_action.clone();
    let on_up = on_action.clone();
    h_flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if download { "Download" } else { "Upload" }),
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

#[expect(
    clippy::too_many_lines,
    reason = "removal confirmation composes the explicit listed-path panel, error state, and keep/delete/cancel actions"
)]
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
        panel = panel.child(
            div()
                .id("downloads-remove-no-files")
                .role(Role::Label)
                .aria_label("No files are listed")
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No files are listed."),
        );
    } else {
        panel = panel.child(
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
                })),
        );
    }
    if let Some(error) = confirm.error.as_deref() {
        panel = panel.child(
            div()
                .id("downloads-remove-error")
                .role(Role::Status)
                .aria_label(error.to_string())
                .test_support()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error.to_string()),
        );
    }
    Some(
        panel
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child({
                        let on_action = on_action.clone();
                        let keep_id = id.clone();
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
                        let delete_id = id.clone();
                        Button::new("downloads-remove-delete")
                            .danger()
                            .small()
                            .label("Delete files")
                            .disabled(confirm.error.is_some())
                            .on_click(move |_, window, cx| {
                                on_action(
                                    DownloadAction::RemoveDelete(delete_id.clone()),
                                    window,
                                    cx,
                                );
                            })
                    })
                    .child(
                        Button::new("downloads-remove-cancel")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, cx| {
                                on_action(DownloadAction::CancelRemoveConfirm, window, cx);
                            }),
                    ),
            )
            .into_any_element(),
    )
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
        .children(
            inputs
                .shares
                .iter()
                .map(|share| share_row(share, &inputs.on_action, cx).into_any_element()),
        )
}

#[expect(
    clippy::too_many_lines,
    reason = "share row presents identity, telemetry, magnet, and stateful pause/export/copy/stop actions"
)]
fn share_row(share: &ShareEntry, on_action: &ActionHandler, cx: &mut App) -> impl IntoElement {
    let status_line = share_status_text(&share.progress);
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
                ),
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
        .child(actions)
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
        DownloadStatus::Checking { .. }
            | DownloadStatus::Downloading { .. }
            | DownloadStatus::Paused { .. }
            | DownloadStatus::Seeding { .. }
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

fn status_actions(entry: &DownloadEntry) -> Vec<DownloadAction> {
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

const fn action_presentation(action: &DownloadAction) -> (&'static str, &'static str, IconName) {
    match action {
        DownloadAction::Submit => ("add", "DOWNLOAD", IconName::Download),
        DownloadAction::Play(_) => ("play", "Play", IconName::Play),
        DownloadAction::Pause(_) => ("pause", "Pause", IconName::Pause),
        DownloadAction::Resume(_) => ("resume", "Resume", IconName::Play),
        DownloadAction::Cancel(_) => ("cancel", "Cancel", IconName::X),
        DownloadAction::Retry(_) => ("retry", "Retry", IconName::RotateCw),
        DownloadAction::ExportTorrent(_) => ("export", "Export .torrent", IconName::Download),
        DownloadAction::RequestRemove(_) => ("remove", "Remove", IconName::Trash),
        DownloadAction::RemoveKeep(_) => ("remove-keep", "Keep files", IconName::Check),
        DownloadAction::RemoveDelete(_) => ("remove-delete", "Delete files", IconName::Trash),
        DownloadAction::CancelRemoveConfirm => ("remove-cancel", "Cancel", IconName::X),
        DownloadAction::OpenShare => ("share-open", "Share…", IconName::FolderOpen),
        DownloadAction::CloseShare => ("share-close", "Close", IconName::X),
        DownloadAction::SubmitShare => ("share-submit", "Share", IconName::FolderOpen),
        DownloadAction::CopyShareMagnet(_) => ("share-copy", "Copy magnet", IconName::Copy),
        DownloadAction::PauseShare(_) => ("share-pause", "Pause", IconName::Pause),
        DownloadAction::ResumeShare(_) => ("share-resume", "Resume", IconName::Play),
        DownloadAction::StopShare(_) => ("share-stop", "Stop", IconName::X),
        DownloadAction::ExportShare(_) => ("share-export", "Export .torrent", IconName::Download),
        DownloadAction::ConfirmExport => ("export-confirm", "Export", IconName::Download),
        DownloadAction::CancelExport => ("export-cancel", "Cancel", IconName::X),
        DownloadAction::SeedPromptAccept(_) => ("seed-yes", "Seed", IconName::Play),
        DownloadAction::SeedPromptDecline(_) => ("seed-no", "Stop seeding", IconName::X),
        DownloadAction::PauseAll => ("pause-all", "Pause all", IconName::Pause),
        DownloadAction::ResumeAll => ("resume-all", "Resume all", IconName::Play),
        DownloadAction::CycleSeedingPolicy => {
            ("seeding-policy", "Seeding policy", IconName::Magnet)
        }
        DownloadAction::AdjustDownloadLimit(_) => {
            ("download-limit", "Download limit", IconName::Minus)
        }
        DownloadAction::AdjustUploadLimit(_) => ("upload-limit", "Upload limit", IconName::Plus),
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
    let show_label = matches!(
        action,
        DownloadAction::Play(_) | DownloadAction::ExportTorrent(_)
    );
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
                        Button::new(format!("download-seed-yes-{}", entry.id))
                            .primary()
                            .xsmall()
                            .label("Seed")
                            .on_click(move |_, window, cx| {
                                on_action(accept_action.clone(), window, cx);
                            })
                    })
                    .child({
                        let on_action = on_action.clone();
                        let decline_action = decline_action.clone();
                        Button::new(format!("download-seed-no-{}", entry.id))
                            .ghost()
                            .xsmall()
                            .label("Stop seeding")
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
        );
    if let Some(prompt) = seeding_prompt(entry, on_action, cx) {
        caption = caption.child(prompt);
    }
    caption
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
pub(crate) fn format_rate_limit(bps: u32) -> String {
    if bps == 0 {
        "Unlimited".to_string()
    } else {
        format_speed(u64::from(rate_limit_from_step(rate_limit_step(bps))))
    }
}

#[must_use]
pub(crate) const fn seeding_policy_label(policy: SeedingPolicy) -> &'static str {
    match policy {
        SeedingPolicy::Ask => "Ask",
        SeedingPolicy::Seed => "Always",
        SeedingPolicy::Stop => "Off",
    }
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

fn upload_summary(uploaded_bytes: u64, upload_bps: u64, total_bytes: u64) -> String {
    if total_bytes > 0 {
        format!(
            "uploaded {} ({}%) · ↑ {}",
            format_download_bytes(uploaded_bytes),
            clamp_percent(uploaded_bytes, total_bytes),
            format_speed(upload_bps)
        )
    } else {
        format!(
            "uploaded {} · ↑ {}",
            format_download_bytes(uploaded_bytes),
            format_speed(upload_bps)
        )
    }
}

#[must_use]
pub(crate) fn status_text(status: &DownloadStatus) -> String {
    match status {
        DownloadStatus::Resolving => "Finding peers…".to_string(),
        DownloadStatus::Checking {
            progress_bytes,
            total_bytes,
        } => {
            let mut parts = vec![
                "Checking…".to_string(),
                format!("{}%", clamp_percent(*progress_bytes, *total_bytes)),
            ];
            if *total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(*progress_bytes),
                    format_download_bytes(*total_bytes)
                ));
            }
            parts.join(" · ")
        }
        DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            download_bps,
            upload_bps,
            uploaded_bytes,
            peers,
        } => {
            let mut parts = vec![
                "Downloading".to_string(),
                format!("{}%", clamp_percent(*progress_bytes, *total_bytes)),
                format!("↓ {}", format_speed(*download_bps)),
                upload_summary(*uploaded_bytes, *upload_bps, *total_bytes),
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
        DownloadStatus::Seeding {
            total_bytes,
            uploaded_bytes,
            upload_bps,
            peers,
            ..
        } => {
            let mut parts = vec![
                "Seeding".to_string(),
                upload_summary(*uploaded_bytes, *upload_bps, *total_bytes),
            ];
            if let Some(peers) = peers {
                let noun = if *peers == 1 { "peer" } else { "peers" };
                parts.push(format!("{peers} {noun}"));
            }
            parts.join(" · ")
        }
        DownloadStatus::Completed { path } => {
            format!("Completed · {}", display_file_name(path))
        }
        DownloadStatus::Failed { message } => {
            format!("Failed · {}", bounded_display(message, 140))
        }
        DownloadStatus::Cancelling => "Stopping…".to_string(),
    }
}

const fn share_state_label(state: ShareState) -> &'static str {
    match state {
        ShareState::Checking => "Verifying",
        ShareState::Seeding => "Seeding",
        ShareState::Paused => "Paused",
        ShareState::Failed => "Failed",
        ShareState::Stopped => "Stopped",
    }
}

#[must_use]
pub(crate) fn share_status_text(progress: &ShareProgress) -> String {
    match progress.state {
        ShareState::Checking => {
            let mut parts = vec![
                "Verifying…".to_string(),
                format!(
                    "{}%",
                    clamp_percent(progress.verified_bytes, progress.total_bytes)
                ),
            ];
            if progress.total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(progress.verified_bytes),
                    format_download_bytes(progress.total_bytes)
                ));
            }
            parts.join(" · ")
        }
        ShareState::Seeding => {
            let mut parts = vec![
                "Seeding".to_string(),
                upload_summary(
                    progress.uploaded_bytes,
                    progress.upload_bps,
                    progress.total_bytes,
                ),
            ];
            if let Some(peers) = progress.peers {
                let noun = if peers == 1 { "peer" } else { "peers" };
                parts.push(format!("{peers} {noun}"));
            }
            parts.join(" · ")
        }
        ShareState::Paused => format!(
            "Paused seeding · {}",
            upload_summary(progress.uploaded_bytes, 0, progress.total_bytes)
        ),
        ShareState::Failed => format!(
            "Failed · {}",
            bounded_display(progress.error.as_deref().unwrap_or("Sharing failed"), 140)
        ),
        ShareState::Stopped => "Stopped".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::state::downloads_state::DownloadOrigin;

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
    fn rate_limit_formatting_and_policy_labels_cover_steps() {
        assert_eq!(format_rate_limit(0), "Unlimited");
        assert_eq!(format_rate_limit(256 * 1024), "256.0 KB/s");
        assert_eq!(format_rate_limit(32 * 1024 * 1024), "32.0 MB/s");
        assert_eq!(seeding_policy_label(SeedingPolicy::Ask), "Ask");
        assert_eq!(seeding_policy_label(SeedingPolicy::Seed), "Always");
        assert_eq!(seeding_policy_label(SeedingPolicy::Stop), "Off");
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
            status_text(&DownloadStatus::Checking {
                progress_bytes: 12_582_912,
                total_bytes: 31_457_280,
            }),
            "Checking… · 40% · 12.0 MB of 30.0 MB"
        );
        assert_eq!(
            status_text(&DownloadStatus::Downloading {
                progress_bytes: 12_582_912,
                total_bytes: 31_457_280,
                download_bps: 1_258_291,
                upload_bps: 512 * 1024,
                uploaded_bytes: 6_291_456,
                peers: Some(2),
            }),
            "Downloading · 40% · ↓ 1.2 MB/s · uploaded 6.0 MB (20%) · ↑ 512.0 KB/s · 2 peers · 12.0 MB of 30.0 MB"
        );
        assert_eq!(
            status_text(&DownloadStatus::Downloading {
                progress_bytes: 0,
                total_bytes: 0,
                download_bps: 0,
                upload_bps: 0,
                uploaded_bytes: 0,
                peers: Some(1),
            }),
            "Downloading · 0% · ↓ 0 B/s · uploaded 0 B · ↑ 0 B/s · 1 peer · 0 B downloaded"
        );
        assert_eq!(
            status_text(&DownloadStatus::Paused {
                progress_bytes: 420,
                total_bytes: 1000,
            }),
            "Paused · 42%"
        );
        assert_eq!(
            status_text(&DownloadStatus::Seeding {
                path: PathBuf::from("/tmp/downloads/Film/Movie.mkv"),
                total_bytes: 31_457_280,
                uploaded_bytes: 12_582_912,
                upload_bps: 512 * 1024,
                peers: Some(1),
            }),
            "Seeding · uploaded 12.0 MB (40%) · ↑ 512.0 KB/s · 1 peer"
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
    fn share_status_text_covers_checking_seeding_paused_and_failed() {
        assert_eq!(
            share_status_text(&ShareProgress {
                state: ShareState::Checking,
                total_bytes: 1000,
                verified_bytes: 420,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: None,
            }),
            "Verifying… · 42% · 420 B of 1000 B"
        );
        assert_eq!(
            share_status_text(&ShareProgress {
                state: ShareState::Seeding,
                total_bytes: 1000,
                verified_bytes: 1000,
                uploaded_bytes: 250,
                upload_bps: 512,
                peers: Some(0),
                error: None,
            }),
            "Seeding · uploaded 250 B (25%) · ↑ 512 B/s · 0 peers"
        );
        assert_eq!(
            share_status_text(&ShareProgress {
                state: ShareState::Paused,
                total_bytes: 1000,
                verified_bytes: 1000,
                uploaded_bytes: 250,
                upload_bps: 0,
                peers: None,
                error: None,
            }),
            "Paused seeding · uploaded 250 B (25%) · ↑ 0 B/s"
        );
        assert_eq!(
            share_status_text(&ShareProgress {
                state: ShareState::Failed,
                total_bytes: 0,
                verified_bytes: 0,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: Some("refused".to_string()),
            }),
            "Failed · refused"
        );
        assert_eq!(
            share_status_text(&ShareProgress {
                state: ShareState::Stopped,
                total_bytes: 0,
                verified_bytes: 0,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: None,
            }),
            "Stopped"
        );
    }

    #[test]
    fn finding_peers_status_offers_cancel_action() {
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
            seeding_prompt: false,
        };
        assert_eq!(entry.status.badge_label(), "Finding peers…");
        assert_eq!(
            status_actions(&entry),
            vec![DownloadAction::Cancel("resolve1".to_string())]
        );
    }

    #[test]
    fn stored_seed_checking_row_offers_pause_without_cancel() {
        let entry = DownloadEntry {
            id: "stored1".to_string(),
            title: "Stored Seed".to_string(),
            origin: DownloadOrigin::Magnet {
                magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: PathBuf::from("/tmp/downloads/stored1"),
            status: DownloadStatus::Checking {
                progress_bytes: 0,
                total_bytes: 1024,
            },
            session: crate::services::downloads_service::TorrentSessionMeta::default(),
            seeding_prompt: false,
        };
        assert_eq!(
            status_actions(&entry),
            vec![
                DownloadAction::Pause("stored1".to_string()),
                DownloadAction::Cancel("stored1".to_string()),
            ]
        );
        let stored_seed = DownloadEntry {
            session: crate::services::downloads_service::TorrentSessionMeta {
                torrent_path: Some(PathBuf::from("/tmp/state/vistora-torrent-stored1.torrent")),
                completed_path: Some(PathBuf::from("/tmp/downloads/stored1/Movie.mkv")),
                ..crate::services::downloads_service::TorrentSessionMeta::default()
            },
            ..entry
        };
        assert_eq!(
            status_actions(&stored_seed),
            vec![DownloadAction::Pause("stored1".to_string())],
            "cancel is hidden when stored-seed cancel would refuse"
        );
    }

    #[test]
    fn completed_torrent_actions_include_export_and_safe_remove() {
        let entry = DownloadEntry {
            id: "done1".to_string(),
            title: "Movie".to_string(),
            origin: DownloadOrigin::Magnet {
                magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: PathBuf::from("/tmp/downloads/done1"),
            status: DownloadStatus::Completed {
                path: PathBuf::from("/tmp/downloads/done1/Movie.mkv"),
            },
            session: crate::services::downloads_service::TorrentSessionMeta::default(),
            seeding_prompt: true,
        };
        let actions = status_actions(&entry);
        assert!(actions.contains(&DownloadAction::Play("done1".to_string())));
        assert!(actions.contains(&DownloadAction::ExportTorrent("done1".to_string())));
        assert!(actions.contains(&DownloadAction::RequestRemove("done1".to_string())));
    }

    #[test]
    fn bounded_display_collapses_whitespace_and_truncates() {
        assert_eq!(bounded_display("  a\n b  ", 10), "a b");
        assert_eq!(bounded_display("0123456789abcdef", 8), "0123456…");
        assert_eq!(bounded_display("short", 10), "short");
    }
}
