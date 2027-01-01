use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _};

use crate::components::controls::{primary_button, secondary_button};
use crate::components::poster_card::{PlayHandler, WatchlistHandler};
use crate::services::MediaRef;
use crate::services::downloads_service;
use crate::services::metadata_resolution;
use crate::state::ui_copy::watchlist_toggle_label;

use super::{DownloadHandler, ReportHandler};

pub(super) struct ActionRowInputs<'a> {
    pub(super) media: &'a MediaRef,
    pub(super) in_watchlist: bool,
    pub(super) play_label: &'a str,
    pub(super) on_play: &'a PlayHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
    pub(super) on_report: &'a ReportHandler,
    pub(super) on_download: &'a DownloadHandler,
}

pub(super) fn action_row(inputs: &ActionRowInputs<'_>, cx: &mut App) -> impl IntoElement {
    let ActionRowInputs {
        media,
        in_watchlist,
        play_label,
        on_play,
        on_toggle_watchlist,
        on_report,
        on_download,
    } = inputs;
    let media = *media;
    let in_watchlist = *in_watchlist;
    let play_label = *play_label;
    let on_play = *on_play;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_report = *on_report;
    let on_download = *on_download;
    let can_play =
        media.play_target.is_some() || metadata_resolution::metadata_title_resolvable(media);
    let can_download = downloads_service::media_can_download(media);
    let play_media = media.clone();
    let play = on_play.clone();
    let watch_media = media.clone();
    let watch = on_toggle_watchlist.clone();
    let report_media = media.clone();
    let report = on_report.clone();
    let download_media = media.clone();
    let download = on_download.clone();
    let foreground = cx.theme().foreground;
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            primary_button("details-play", cx)
                .icon(IconName::Play)
                .label(play_label.to_string())
                .disabled(!can_play)
                .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
        )
        .child(
            secondary_button("details-download", cx)
                .border_1()
                .border_color(foreground.alpha(0.25))
                .icon(IconName::Download)
                .label("Download")
                .disabled(!can_download)
                .on_click(move |_, window, cx| download(download_media.clone(), window, cx)),
        )
        .child(
            secondary_button("details-watchlist", cx)
                .border_1()
                .border_color(foreground.alpha(0.25))
                .label(watchlist_toggle_label(in_watchlist))
                .on_click(move |_, window, cx| watch(watch_media.clone(), window, cx)),
        )
        .child(
            Button::new("details-report")
                .ghost()
                .rounded_full_style(cx)
                .icon(IconName::Flag)
                .text_color(foreground.alpha(0.85))
                .label("Report adult content")
                .on_click(move |_, window, cx| report(report_media.clone(), window, cx)),
        )
}
