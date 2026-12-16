//! Collection cards and the Library collections section, plus the
//! [`CollectionAction`]/[`CollectionSummary`] types shared by Home,
//! Library, Details, and the Collection page (issue #91: moved from
//! `pages/collection.rs`).

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, StyledImage as _,
    Window,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::vistora::services::collections_service::MoveDirection;
use crate::vistora::services::MediaRef;

/// Every collection action a page can dispatch (shell owns the store
/// and the filesystem, mirroring settings' `ProfileAction`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CollectionAction {
    /// Create a collection from the retained new-name input.
    Create,
    /// Create a collection from the new-name input, seeded with this title.
    CreateAndAdd(MediaRef),
    /// Toggle-membership of this title in the named collection (id).
    ToggleMember(MediaRef, String),
    /// Open the named collection's detail view.
    Open(String),
    /// Return to the Local Library page.
    BackToLibrary,
    /// Show the rename panel for this collection id.
    BeginRename(String),
    /// Apply the retained rename input to the pending target.
    ApplyRename,
    /// Close the rename panel.
    CancelRename,
    /// Show the delete-confirmation panel for this collection id.
    BeginDelete(String),
    /// Delete the named collection (the shell requires it to be the
    /// pending BeginDelete target first).
    ConfirmDelete(String),
    /// Close the delete panel.
    CancelDelete,
    /// Remove one member (collection id, member id).
    RemoveMember(String, String),
    /// Move one member one step (collection id, member id, direction).
    MoveMember(String, String, MoveDirection),
}

/// Collection action callback (shell owns state and filesystem).
pub(crate) type CollectionActionHandler = Rc<dyn Fn(CollectionAction, &mut Window, &mut App)>;

/// One collection as Home/Library cards see it: name, first-member
/// artwork (when any), and the *visible* member count. Built by the
/// shell's resolution pass — never from raw unfiltered rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CollectionSummary {
    /// Stable collection id (the Open action payload).
    pub id: String,
    /// Display name.
    pub name: String,
    /// First visible member's poster/backdrop path, when known. Never
    /// fabricated: `None` renders the typographic fallback tile (B7c).
    pub poster_path: Option<PathBuf>,
    /// Number of members that pass display filtering.
    pub member_count: usize,
}

/// `"0 titles"` / `"1 title"` / `"2 titles"`.
pub(crate) fn member_count_label(count: usize) -> String {
    if count == 1 {
        "1 title".to_string()
    } else {
        format!("{count} titles")
    }
}

/// Artwork area for a collection card (issue #80 B7c, matching the
/// landscape poster cards): the first member's cached artwork covering
/// `rems(15.375)` × `rems(8.25)` when known, else the typographic
/// fallback — sidebar→secondary gradient with the centred collection
/// name (the poster-card fallback, on the same surfaces).
fn render_artwork(summary: &CollectionSummary, cx: &mut App) -> impl IntoElement {
    let layer = summary.poster_path.as_ref().map_or_else(
        || {
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .px_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_center()
                        .line_clamp(2)
                        .overflow_hidden()
                        .text_color(cx.theme().foreground)
                        .child(summary.name.clone()),
                )
                .into_any_element()
        },
        |path| {
            gpui_kit::img(path.clone())
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element()
        },
    );
    div()
        .relative()
        .w_full()
        .h(gpui_kit::rems(8.25))
        .overflow_hidden()
        .bg(cx.theme().secondary)
        .child(layer)
}

/// One collection card: whole-card click opens the detail view. (A
/// poster card's watchlist button would be wrong here — a collection
/// is not a title — so the card is its own small component.) Shared by
/// the Home row and the Library section (B7c landscape geometry).
fn collection_card(
    summary: &CollectionSummary,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let open_action = on_action.clone();
    let open_id = summary.id.clone();
    div()
        .id(format!("collection-card-{}", summary.id))
        .w(gpui_kit::rems(15.375))
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            open_action(CollectionAction::Open(open_id.clone()), window, cx);
        })
        .child(
            v_flex()
                .rounded_lg()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(render_artwork(summary, cx))
                .child(
                    v_flex()
                        .gap_1()
                        .px_3()
                        .py_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .line_clamp(2)
                                .h_10()
                                .overflow_hidden()
                                .text_color(cx.theme().foreground)
                                .child(summary.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .overflow_hidden()
                                .text_color(cx.theme().muted_foreground)
                                .child(member_count_label(summary.member_count)),
                        ),
                ),
        )
}

/// Home's "Collections" row. The caller renders it only when at least
/// one collection exists (never an empty fake section).
pub(crate) fn collections_row(
    summaries: &[CollectionSummary],
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Collections"),
        )
        .child(
            h_flex()
                .id("collections-row")
                // Same axis-lock as poster_row: a plain wheel over the
                // row keeps scrolling the page.
                .restrict_scroll_to_axis()
                .gap_3()
                .overflow_x_scrollbar()
                .children(
                    summaries
                        .iter()
                        .map(|summary| collection_card(summary, on_action, cx).into_any_element()),
                ),
        )
}

/// The create row (retained name input + button), shared by the
/// Library section. The shell reads the input on `Create`.
fn create_row(
    input: &Entity<InputState>,
    input_id: &'static str,
    button_id: &'static str,
    on_action: &CollectionActionHandler,
) -> impl IntoElement {
    let create = on_action.clone();
    h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).id(input_id)),
        )
        .child(
            Button::new(button_id)
                .small()
                .label("New collection")
                .on_click(move |_, window, cx| create(CollectionAction::Create, window, cx)),
        )
}

/// The Library page's Collections section: cards (or the honest empty
/// line) plus the create row. Rendered even while the library scan is
/// running or empty — collections are independent of the scan.
pub(crate) fn collections_library_section(
    summaries: &[CollectionSummary],
    new_name_input: &Entity<InputState>,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> AnyElement {
    let mut section = v_flex().gap_3().child(
        div()
            .text_lg()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Collections"),
    );
    if summaries.is_empty() {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                "No collections yet. Create one below, then add titles from their details pages.",
            ),
        );
    } else {
        section = section.child(
            h_flex().gap_3().flex_wrap().children(
                summaries
                    .iter()
                    .map(|summary| collection_card(summary, on_action, cx).into_any_element()),
            ),
        );
    }
    section
        .child(create_row(
            new_name_input,
            "collection-new-name",
            "collection-create",
            on_action,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_count_label_pluralizes_honestly() {
        assert_eq!(member_count_label(0), "0 titles");
        assert_eq!(member_count_label(1), "1 title");
        assert_eq!(member_count_label(2), "2 titles");
        assert_eq!(member_count_label(1000), "1000 titles");
    }
}
