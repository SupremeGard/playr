use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

pub(crate) const NO_VPN_TEXT: &str = "No VPN";
pub(crate) const NO_VPN_ACCESSIBLE_LABEL: &str =
    "No VPN — torrent traffic is not using a VPN; other people can see your IP address";
pub(crate) const NO_VPN_BADGE_WIDTH_REMS: f32 = 3.875;

pub(crate) fn no_vpn_badge(
    id: impl Into<ElementId>,
    role: Role,
    cx: &mut App,
) -> impl gpui_kit::IntoElement {
    div()
        .id(id)
        .role(role)
        .aria_label(NO_VPN_ACCESSIBLE_LABEL)
        .test_support()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(rems(0.5))
        .py(rems(0.125))
        .rounded_full()
        .bg(cx.theme().danger.alpha(0.18))
        .border_1()
        .border_color(cx.theme().danger.alpha(0.5))
        .text_size(rems(0.75))
        .font_semibold()
        .text_color(cx.theme().danger)
        .whitespace_nowrap()
        .child(NO_VPN_TEXT)
}
