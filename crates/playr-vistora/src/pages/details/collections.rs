use gpui_kit::base::StyledExt as _;
use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div,
};

use crate::components::collections::{CollectionAction, CollectionActionHandler};
use crate::components::controls::panel;
use crate::services::MediaRef;
use crate::services::collections_service::Collection;
use crate::theme::FONT_DISPLAY;

pub(super) const fn collection_toggle_label(is_member: bool) -> &'static str {
    if is_member {
        "Remove from collection"
    } else {
        "Add to collection"
    }
}

fn collection_membership_row(
    collection: &Collection,
    media: &MediaRef,
    on_collection: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let toggle = on_collection.clone();
    let toggle_media = media.clone();
    let toggle_id = collection.id.clone();
    let is_member = collection.contains_member(&media.id);
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(collection.name.clone()),
        )
        .child(
            Button::new(format!("details-collection-{}", collection.id))
                .small()
                .rounded_full_style(cx)
                .label(collection_toggle_label(is_member))
                .on_click(move |_, window, cx| {
                    toggle(
                        CollectionAction::ToggleMember(toggle_media.clone(), toggle_id.clone()),
                        window,
                        cx,
                    );
                }),
        )
}

fn new_collection_row(
    media: &MediaRef,
    new_name_input: &Entity<InputState>,
    on_collection: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let create = on_collection.clone();
    let create_media = media.clone();
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(new_name_input).id("details-collection-new-name")),
        )
        .child(
            Button::new("details-collection-create")
                .small()
                .rounded_full_style(cx)
                .label("New collection")
                .on_click(move |_, window, cx| {
                    create(
                        CollectionAction::CreateAndAdd(create_media.clone()),
                        window,
                        cx,
                    );
                }),
        )
}

pub(super) fn collections_section(
    media: &MediaRef,
    collections: &[Collection],
    new_name_input: &Entity<InputState>,
    on_collection: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut section = panel(cx)
        .id("details-collections")
        .test_support()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .text_size(gpui_kit::rems(1.25))
                .font_bold()
                .text_color(cx.theme().foreground)
                .child("Collections"),
        );
    if collections.is_empty() {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No collections yet. Name one below to create it with this title."),
        );
    }
    for collection in collections {
        section = section.child(collection_membership_row(
            collection,
            media,
            on_collection,
            cx,
        ));
    }
    section = section.child(new_collection_row(media, new_name_input, on_collection, cx));
    section
}
