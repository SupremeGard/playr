//! Local Library page: configured folders and the films found in them.

use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _, Window};

use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::pages::history::LoadState;
use crate::vistora::services::MediaRef;

/// Rescan callback (shell owns the library scan; the page only asks).
pub type RescanHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Render the library page.
#[allow(clippy::too_many_arguments)]
pub fn render(
    directories: &[String],
    items: &[MediaRef],
    state: &LoadState,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_rescan: RescanHandler,
    cx: &mut App,
) -> impl IntoElement {
    let loading = *state == LoadState::Loading;
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        h_flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xl()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Local Library"),
            )
            .child(
                Button::new("library-rescan")
                    .small()
                    .label(if loading { "Rescanning…" } else { "Rescan" })
                    .disabled(loading)
                    .on_click(move |_, window, cx| on_rescan(window, cx)),
            ),
    );
    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(if directories.is_empty() {
                "No library folders resolved. Set PLAYR_LIBRARY or place films in ~/Videos, ~/Movies or ~/Downloads.".to_string()
            } else {
                format!("Folders: {}", directories.join(", "))
            }),
    );
    // Scanning progress is indeterminate: the folder walk reports no
    // counts, so the page names the operation instead of inventing a
    // percentage. On a rescan over an already-loaded grid the existing
    // posters stay visible under this line until the scan lands.
    if loading && items.is_empty() {
        return page.child(loading_state("local library folders", cx));
    }
    if loading {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Scanning library folders…"),
        );
    }
    if items.is_empty() {
        return page.child(empty_state(
            "No local movies found",
            "The folders above are scanned for video files by filename. Add films there, then choose Rescan.",
            cx,
        ));
    }
    for chunk in items.chunks(columns.max(1)) {
        page = page.child(
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .into_any_element()
                })),
        );
    }
    page
}
