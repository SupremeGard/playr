//! Manual collections UI (issue #59): collection cards (Home row +
//! Library section), the create row, and the selected collection's
//! detail view (members in curated order, rename, confirmed delete,
//! up/down/remove per member). Presentational only: every collection
//! DTO and resolved member arrives from the shell, and every action
//! dispatches [`CollectionAction`] back to it — this page never touches
//! the store, and display-filtered members are the shell's job (the
//! `members` slice here is already the visible, resolved list).

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, StyledImage as _,
    Window,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::empty_state;
use crate::vistora::services::collections_service::{Collection, MoveDirection};
use crate::vistora::services::MediaRef;

/// Every collection action a page can dispatch (shell owns the store
/// and the filesystem, mirroring settings' `ProfileAction`).
#[derive(Debug, Clone, PartialEq)]
pub enum CollectionAction {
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
pub type CollectionActionHandler = Rc<dyn Fn(CollectionAction, &mut Window, &mut App)>;

/// One collection as Home/Library cards see it: name, first-member
/// artwork (when any), and the *visible* member count. Built by the
/// shell's resolution pass — never from raw unfiltered rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionSummary {
    /// Stable collection id (the Open action payload).
    pub id: String,
    /// Display name.
    pub name: String,
    /// First visible member's poster/backdrop path, when known. Never
    /// fabricated: `None` renders the monogram tile.
    pub poster_path: Option<PathBuf>,
    /// Number of members that pass display filtering.
    pub member_count: usize,
}

/// `"0 titles"` / `"1 title"` / `"2 titles"`.
fn member_count_label(count: usize) -> String {
    if count == 1 {
        "1 title".to_string()
    } else {
        format!("{count} titles")
    }
}

/// Artwork tile for a collection card: the first member's cached
/// artwork when known, else the collection-name monogram (the
/// poster-card fallback, on the same surfaces).
fn render_artwork(summary: &CollectionSummary, cx: &mut App) -> impl IntoElement {
    let artwork_bg = if summary.poster_path.is_some() {
        cx.theme().secondary
    } else {
        cx.theme().border
    };
    div()
        .h_56()
        .rounded_lg()
        .bg(artwork_bg)
        .border_1()
        .border_color(cx.theme().border)
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(summary.poster_path.as_ref().map_or_else(
            || {
                let initial = summary
                    .name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('•')
                    .to_uppercase()
                    .to_string();
                div()
                    .text_size(gpui_kit::rems(2.25))
                    .font_bold()
                    .text_color(cx.theme().muted_foreground)
                    .child(initial)
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .w_full()
                    .h_56()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        ))
}

/// One collection card: whole-card click opens the detail view. (A
/// poster card's watchlist button would be wrong here — a collection
/// is not a title — so the card is its own small component.)
fn collection_card(
    summary: &CollectionSummary,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let open_action = on_action.clone();
    let open_id = summary.id.clone();
    div()
        .id(format!("collection-card-{}", summary.id))
        .w_48()
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            open_action(CollectionAction::Open(open_id.clone()), window, cx);
        })
        .child(
            v_flex()
                .gap_2()
                .child(render_artwork(summary, cx))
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
        )
}

/// Home's "Collections" row. The caller renders it only when at least
/// one collection exists (never an empty fake section).
pub fn collections_row(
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
pub fn collections_library_section(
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

/// Delete-confirmation panel (simple two-step confirm, mirroring the
/// profile panel's Begin/Confirm/Cancel shape without typed input:
/// deleting a collection only rewrites the collections file).
fn delete_panel(
    collection: &Collection,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let confirm = on_action.clone();
    let confirm_id = collection.id.clone();
    let cancel = on_action.clone();
    v_flex()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!("Delete “{}”?", collection.name)),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("This removes only the collection. The titles in it are not deleted."),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("collection-delete-confirm")
                        .small()
                        .label("Delete collection")
                        .on_click(move |_, window, cx| {
                            confirm(
                                CollectionAction::ConfirmDelete(confirm_id.clone()),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("collection-delete-cancel")
                        .ghost()
                        .small()
                        .label("Cancel")
                        .on_click(move |_, window, cx| {
                            cancel(CollectionAction::CancelDelete, window, cx);
                        }),
                ),
        )
}

/// One member tile: its poster card plus Up/Down/Remove controls.
/// Up/Down disable at the stored-order edges (the shell's move is a
/// persisted no-op there, so nothing here can imply a move happened).
#[allow(clippy::too_many_arguments)]
fn member_tile(
    collection: &Collection,
    member: &MediaRef,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_action: &CollectionActionHandler,
) -> impl IntoElement {
    let stored_index = collection.member_index(&member.id);
    let at_top = stored_index == Some(0);
    let at_bottom = stored_index.is_some_and(|index| index + 1 >= collection.members.len());

    let up_action = on_action.clone();
    let up_collection = collection.id.clone();
    let up_member = member.id.clone();
    let down_action = on_action.clone();
    let down_collection = collection.id.clone();
    let down_member = member.id.clone();
    let remove_action = on_action.clone();
    let remove_collection = collection.id.clone();
    let remove_member_id = member.id.clone();

    v_flex()
        .gap_1()
        .child(poster_card(
            member.clone(),
            watchlisted(&member.id),
            on_open,
            on_toggle_watchlist,
        ))
        .child(
            h_flex()
                .gap_1()
                .child(
                    Button::new(format!("collection-move-up-{}", member.id))
                        .ghost()
                        .small()
                        .label("Up")
                        .disabled(at_top || stored_index.is_none())
                        .on_click(move |_, window, cx| {
                            up_action(
                                CollectionAction::MoveMember(
                                    up_collection.clone(),
                                    up_member.clone(),
                                    MoveDirection::Up,
                                ),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new(format!("collection-move-down-{}", member.id))
                        .ghost()
                        .small()
                        .label("Down")
                        .disabled(at_bottom || stored_index.is_none())
                        .on_click(move |_, window, cx| {
                            down_action(
                                CollectionAction::MoveMember(
                                    down_collection.clone(),
                                    down_member.clone(),
                                    MoveDirection::Down,
                                ),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new(format!("collection-remove-{}", member.id))
                        .ghost()
                        .small()
                        .label("Remove")
                        .on_click(move |_, window, cx| {
                            remove_action(
                                CollectionAction::RemoveMember(
                                    remove_collection.clone(),
                                    remove_member_id.clone(),
                                ),
                                window,
                                cx,
                            );
                        }),
                ),
        )
}

/// Rename row for the viewed collection: the input panel while it is
/// the pending rename target, the "Rename" button otherwise.
fn rename_section(
    collection: &Collection,
    rename_target: Option<&str>,
    rename_input: &Entity<InputState>,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> AnyElement {
    if rename_target == Some(collection.id.as_str()) {
        let apply = on_action.clone();
        let cancel = on_action.clone();
        return v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Rename collection"),
            )
            .child(Input::new(rename_input).id("collection-rename-name"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("collection-rename-apply")
                            .primary()
                            .small()
                            .label("Save name")
                            .on_click(move |_, window, cx| {
                                apply(CollectionAction::ApplyRename, window, cx);
                            }),
                    )
                    .child(
                        Button::new("collection-rename-cancel")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, cx| {
                                cancel(CollectionAction::CancelRename, window, cx);
                            }),
                    ),
            )
            .into_any_element();
    }
    let begin = on_action.clone();
    let begin_id = collection.id.clone();
    h_flex()
        .gap_2()
        .child(
            Button::new("collection-rename-begin")
                .ghost()
                .small()
                .label("Rename")
                .on_click(move |_, window, cx| {
                    begin(CollectionAction::BeginRename(begin_id.clone()), window, cx);
                }),
        )
        .into_any_element()
}

/// Delete row for the viewed collection: the two-step confirmation
/// panel while pending, the "Delete collection" button otherwise.
fn delete_section(
    collection: &Collection,
    delete_target: Option<&str>,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> AnyElement {
    if delete_target == Some(collection.id.as_str()) {
        return delete_panel(collection, on_action, cx).into_any_element();
    }
    let begin = on_action.clone();
    let begin_id = collection.id.clone();
    h_flex()
        .gap_2()
        .child(
            Button::new("collection-delete-begin")
                .ghost()
                .small()
                .label("Delete collection")
                .on_click(move |_, window, cx| {
                    begin(CollectionAction::BeginDelete(begin_id.clone()), window, cx);
                }),
        )
        .into_any_element()
}

/// Render the selected collection's detail view (`None` → not-found
/// state with the way back; the shell clears the selection on delete,
/// so this is only the stale-id surface).
#[allow(clippy::too_many_arguments)]
pub fn render(
    collection: Option<&Collection>,
    members: &[MediaRef],
    rename_target: Option<&str>,
    delete_target: Option<&str>,
    rename_input: &Entity<InputState>,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let back = on_action.clone();
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        h_flex()
            .items_center()
            .gap_3()
            .child(
                Button::new("collection-back")
                    .ghost()
                    .small()
                    .label("Back to library")
                    .on_click(move |_, window, cx| {
                        back(CollectionAction::BackToLibrary, window, cx);
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xl()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(collection.map_or_else(
                        || "Collection".to_string(),
                        |collection| collection.name.clone(),
                    )),
            ),
    );
    let Some(collection) = collection else {
        return page.child(empty_state(
            "Collection not found",
            "This collection no longer exists. Open Collections from Home or your library.",
            cx,
        ));
    };

    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(member_count_label(members.len())),
    );

    page = page.child(rename_section(
        collection,
        rename_target,
        rename_input,
        on_action,
        cx,
    ));
    page = page.child(delete_section(collection, delete_target, on_action, cx));

    if members.is_empty() {
        return page.child(empty_state(
            "No titles in this collection yet",
            "Open a movie or series and choose “Add to collection” on its details page to add it here.",
            cx,
        ));
    }
    page.child(
        h_flex()
            .gap_3()
            .flex_wrap()
            .children(members.iter().map(|member| {
                member_tile(
                    collection,
                    member,
                    watchlisted,
                    on_open.clone(),
                    on_toggle_watchlist.clone(),
                    on_action,
                )
                .into_any_element()
            })),
    )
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
