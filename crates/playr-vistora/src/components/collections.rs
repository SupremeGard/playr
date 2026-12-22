use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Role, Styled as _, StyledImage as _,
    TestSupportExt as _, Window, div, rems,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::services::MediaRef;
use crate::services::collections_service::MoveDirection;
use crate::theme::FONT_DISPLAY;

pub(crate) use crate::state::collections_state::CollectionSummary;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CollectionAction {
    Create,
    CreateAndAdd(MediaRef),
    ToggleMember(MediaRef, String),
    Open(String),
    Back,
    BackToLibrary,
    BeginRename(String),
    ApplyRename,
    CancelRename,
    BeginDelete(String),
    ConfirmDelete(String),
    CancelDelete,
    RemoveMember(String, String),
    MoveMember(String, String, MoveDirection),
}

pub(crate) type CollectionActionHandler = Rc<dyn Fn(CollectionAction, &mut Window, &mut App)>;

pub(crate) fn member_count_label(count: usize) -> String {
    if count == 1 {
        "1 title".to_string()
    } else {
        format!("{count} titles")
    }
}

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

fn collection_card(
    summary: &CollectionSummary,
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let open_action = on_action.clone();
    let open_id = summary.id.clone();
    div()
        .id(format!("collection-card-{}", summary.id))
        .test_support()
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

pub(crate) fn collections_row(
    summaries: &[CollectionSummary],
    on_action: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .gap(rems(0.875))
        .child(
            div()
                .id("collections-heading")
                .role(Role::Heading)
                .aria_label("Collections")
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.375))
                .font_bold()
                .text_color(cx.theme().foreground)
                .child("Collections"),
        )
        .child(
            h_flex()
                .id("collections-row")
                .test_support()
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
