use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, div, rems};

use crate::components::collections::{
    CollectionAction, CollectionActionHandler, member_count_label,
};
use crate::components::page_chrome::eyebrow;
use crate::components::poster_card::{OpenHandler, WatchlistHandler, poster_card};
use crate::components::states::empty_state;
use crate::services::MediaRef;
use crate::services::collections_service::{Collection, MoveDirection};
use crate::theme::page_padding_rems;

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

struct MemberTileInputs<'a> {
    collection: &'a Collection,
    member: &'a MediaRef,
    watchlisted: &'a dyn Fn(&str) -> bool,
    on_open: &'a OpenHandler,
    on_toggle_watchlist: &'a WatchlistHandler,
    on_action: &'a CollectionActionHandler,
}

fn member_action_row(
    collection: &Collection,
    member: &MediaRef,
    stored_index: Option<usize>,
    on_action: &CollectionActionHandler,
) -> impl IntoElement {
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
        )
}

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

    v_flex()
        .gap_1()
        .child(poster_card(
            member.clone(),
            watchlisted(&member.id),
            on_open,
            on_toggle_watchlist,
        ))
        .child(member_action_row(
            collection,
            member,
            stored_index,
            on_action,
        ))
}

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

fn back_row(on_action: &CollectionActionHandler, back_label: &str) -> impl IntoElement {
    let back = on_action.clone();
    h_flex().child(
        Button::new("collection-back")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label(back_label.to_uppercase())
            .accessibility_label(back_label.to_string())
            .tooltip(back_label.to_string())
            .on_click(move |_, window, cx| {
                back(CollectionAction::Back, window, cx);
            }),
    )
}

fn header_block(
    collection: Option<&Collection>,
    member_count: usize,
    cx: &mut App,
) -> impl IntoElement {
    let mut header = v_flex().gap_1().child(eyebrow("COLLECTION", cx)).child(
        div()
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

pub(crate) struct CollectionRenderInputs<'a> {
    pub(crate) collection: Option<&'a Collection>,
    pub(crate) members: &'a [MediaRef],
    pub(crate) rename_target: Option<&'a str>,
    pub(crate) delete_target: Option<&'a str>,
    pub(crate) rename_input: &'a Entity<InputState>,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) viewport_width: f32,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_action: &'a CollectionActionHandler,
    pub(crate) back_label: &'a str,
}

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
    let back_label = inputs.back_label;
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let mut page = v_flex()
        .gap_4()
        .px(rems(padding_rems))
        .pt(rems(1.5))
        .pb(rems(1.5));
    page = page.child(back_row(on_action, back_label));
    page = page.child(header_block(collection, members.len(), cx));
    let Some(collection) = collection else {
        return page.child(empty_state(
            "Collection not found",
            "This collection no longer exists. Open Collections from Home or your library.",
            cx,
        ));
    };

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

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    mod header_tests {
        use super::super::*;
        use gpui_kit::base::Root;
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{
            AppContext as _, Context, InteractiveElement as _, Render, TestAppContext,
            TestSupportExt as _, Window, px, size,
        };

        fn reference_header_block(
            collection: &Collection,
            member_count: usize,
            cx: &mut App,
        ) -> impl IntoElement {
            v_flex()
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
                        .text_size(gpui_kit::rems(1.75))
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(collection.name.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(member_count_label(member_count)),
                )
        }

        struct HeaderHarness {
            collection: Collection,
        }

        impl Render for HeaderHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        v_flex()
                            .id("header-actual")
                            .test_support()
                            .child(header_block(Some(&self.collection), 2, cx)),
                    )
                    .child(
                        v_flex()
                            .id("header-reference")
                            .test_support()
                            .child(reference_header_block(&self.collection, 2, cx)),
                    )
            }
        }

        #[gpui_kit::test]
        fn collection_header_matches_reference_geometry(cx: &mut TestAppContext) {
            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::theme::apply(cx);
            });
            let collection = Collection {
                id: "collection-fav".to_string(),
                name: "Weekend Picks".to_string(),
                members: Vec::new(),
                created_at: None,
            };
            let handle = cx.open_window(size(px(900.), px(300.)), |window, cx| {
                let view = cx.new(|_| HeaderHarness { collection });
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                let actual = window.find("header-actual").bounds();
                let reference = window.find("header-reference").bounds();
                assert!(
                    actual.size.width.as_f32() > 0.0
                        && actual.size.width.as_f32() < 900.0
                        && actual.size.height.as_f32() > 0.0,
                    "collection header renders an intrinsic non-empty block"
                );
                assert_eq!(
                    actual.size.width.as_f32(),
                    reference.size.width.as_f32(),
                    "collection header width matches reference"
                );
                assert_eq!(
                    actual.size.height.as_f32(),
                    reference.size.height.as_f32(),
                    "collection header height matches reference"
                );
            })
            .expect("update_window failed");
        }
    }
}
