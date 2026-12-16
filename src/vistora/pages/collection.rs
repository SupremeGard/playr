//! Manual collection detail view (issue #59): the selected
//! collection's members in curated order, rename, confirmed delete,
//! up/down/remove per member. Collection cards and the Library
//! collections section live in `crate::vistora::components::collections`
//! (issue #91: moved from this module), as do the
//! [`CollectionAction`]/`CollectionSummary` types. Presentational
//! only (see `components::collections`): every collection DTO and
//! resolved member arrives from the shell, and every action dispatches
//! [`CollectionAction`] back to it — this page never touches the store,
//! and display-filtered members are the shell's job (the `members`
//! slice here is already the visible, resolved list).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, div};

use crate::vistora::components::collections::{
    CollectionAction, CollectionActionHandler, member_count_label,
};
use crate::vistora::components::poster_card::{OpenHandler, WatchlistHandler, poster_card};
use crate::vistora::components::states::empty_state;
use crate::vistora::services::MediaRef;
use crate::vistora::services::collections_service::{Collection, MoveDirection};

/// Delete-confirmation panel (simple two-step confirm, mirroring the
/// profile panel's Begin/Confirm/Cancel shape without typed input:
/// deleting a collection only rewrites the collections file). The
/// confirm button is the destructive commit and carries the danger
/// variant; the begin button that opens this panel commits nothing and
/// stays the default variant.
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
                        .danger()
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

/// Inputs for one member tile, bundled so the helper stays within
/// the argument budget: the collection and member being tiled, the
/// watchlisted predicate, and the shell-owned card/action handlers.
struct MemberTileInputs<'a> {
    /// Collection whose stored order decides Up/Down enablement.
    collection: &'a Collection,
    /// Member media being tiled.
    member: &'a MediaRef,
    /// Watchlisted predicate for the poster card toggle.
    watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler for the poster card.
    on_open: &'a OpenHandler,
    /// Watchlist-toggle handler for the poster card.
    on_toggle_watchlist: &'a WatchlistHandler,
    /// Collection-action handler for Up/Down/Remove.
    on_action: &'a CollectionActionHandler,
}

/// One member tile: its poster card plus Up/Down/Remove controls.
/// Up/Down disable at the stored-order edges (the shell's move is a
/// persisted no-op there, so nothing here can imply a move happened).
fn member_tile(inputs: &MemberTileInputs<'_>) -> impl IntoElement {
    let MemberTileInputs {
        collection,
        member,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_action,
    } = inputs;
    let (collection, member) = (*collection, *member);
    let on_open = (*on_open).clone();
    let on_toggle_watchlist = (*on_toggle_watchlist).clone();
    let on_action = *on_action;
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
                        .label("UP")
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
                        .label("DOWN")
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
                        .label("REMOVE")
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
/// the pending rename target, the "RENAME" button otherwise.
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
                .label("RENAME")
                .on_click(move |_, window, cx| {
                    begin(CollectionAction::BeginRename(begin_id.clone()), window, cx);
                }),
        )
        .into_any_element()
}

/// Delete row for the viewed collection: the two-step confirmation
/// panel while pending, the ghost "DELETE COLLECTION" begin button
/// otherwise (danger lives only on the panel's confirm, T9d).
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
                .label("DELETE COLLECTION")
                .on_click(move |_, window, cx| {
                    begin(CollectionAction::BeginDelete(begin_id.clone()), window, cx);
                }),
        )
        .into_any_element()
}

/// Back-to-library row above the header stack.
fn back_row(on_action: &CollectionActionHandler) -> impl IntoElement {
    let back = on_action.clone();
    h_flex().child(
        Button::new("collection-back")
            .ghost()
            .small()
            .label("BACK TO LIBRARY")
            .on_click(move |_, window, cx| {
                back(CollectionAction::BackToLibrary, window, cx);
            }),
    )
}

/// Header stack: eyebrow, title (with the not-found fallback), and
/// the member count when a collection is selected.
fn header_block(
    collection: Option<&Collection>,
    member_count: usize,
    cx: &mut App,
) -> impl IntoElement {
    let mut header = v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("COLLECTION"),
        )
        .child(
            div()
                // B4 title measure: 28px semibold = rems(1.75).
                .text_size(gpui_kit::rems(1.75))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(collection.map_or_else(
                    || "Collection".to_string(),
                    |collection| collection.name.clone(),
                )),
        );
    if collection.is_some() {
        header = header.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(member_count_label(member_count)),
        );
    }
    header
}

/// Inputs for [`render`], bundled so the page entry point stays
/// within the argument budget: the selected collection's resolved
/// members and pending rename/delete state, the retained rename
/// input, the watchlisted predicate, and the shell-owned handlers.
pub(crate) struct CollectionRenderInputs<'a> {
    /// Selected collection, if the id still resolves.
    pub(crate) collection: Option<&'a Collection>,
    /// Visible resolved members in curated order.
    pub(crate) members: &'a [MediaRef],
    /// Pending rename target id, if any.
    pub(crate) rename_target: Option<&'a str>,
    /// Pending delete-confirmation target id, if any.
    pub(crate) delete_target: Option<&'a str>,
    /// Retained rename field.
    pub(crate) rename_input: &'a Entity<InputState>,
    /// Watchlisted predicate for member cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler for member cards.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler for member cards.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Collection-action handler.
    pub(crate) on_action: &'a CollectionActionHandler,
}

/// Render the selected collection's detail view (`None` → not-found
/// state with the way back; the shell clears the selection on delete,
/// so this is only the stale-id surface).
pub(crate) fn render(inputs: &CollectionRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let collection = inputs.collection;
    let members = inputs.members;
    let rename_target = inputs.rename_target;
    let delete_target = inputs.delete_target;
    let rename_input = inputs.rename_input;
    let watchlisted = inputs.watchlisted;
    let on_open = &inputs.on_open;
    let on_toggle_watchlist = &inputs.on_toggle_watchlist;
    let on_action = inputs.on_action;
    let mut page = v_flex().gap_4().p_6();
    // B4 header stack (B7e): Back on its own row, then the amber
    // eyebrow + title + count stack. The not-found branch keeps the
    // same stack with the "Collection" fallback title and no count.
    page = page.child(back_row(on_action));
    page = page.child(header_block(collection, members.len(), cx));
    let Some(collection) = collection else {
        return page.child(empty_state(
            "Collection not found",
            "This collection no longer exists. Open Collections from Home or your library.",
            cx,
        ));
    };

    // Rename + Delete side-by-side in their rest states (B4 C2);
    // while either panel is open they keep their stacked code order
    // so the pending panels keep their full width.
    let panels_open = rename_target == Some(collection.id.as_str())
        || delete_target == Some(collection.id.as_str());
    if panels_open {
        page = page.child(rename_section(
            collection,
            rename_target,
            rename_input,
            on_action,
            cx,
        ));
        page = page.child(delete_section(collection, delete_target, on_action, cx));
    } else {
        page = page.child(
            h_flex()
                .gap_2()
                .items_start()
                .child(rename_section(
                    collection,
                    rename_target,
                    rename_input,
                    on_action,
                    cx,
                ))
                .child(delete_section(collection, delete_target, on_action, cx)),
        );
    }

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
                member_tile(&MemberTileInputs {
                    collection,
                    member,
                    watchlisted,
                    on_open,
                    on_toggle_watchlist,
                    on_action,
                })
                .into_any_element()
            })),
    )
}
