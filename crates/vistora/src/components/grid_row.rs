use gpui_kit::base::h_flex;
use gpui_kit::{Div, IntoElement, ParentElement as _, Styled as _};

pub(crate) fn grid_row(children: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex().items_start().gap_3().children(children)
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use gpui_kit::base::{Root, h_flex, v_flex};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, TestSupportExt as _, Window, div,
        px, rems, size,
    };

    use super::grid_row;

    fn cards(prefix: &str) -> [AnyElement; 2] {
        [
            div()
                .id(format!("grid-{prefix}-a"))
                .test_support()
                .w(rems(2.))
                .h(rems(1.))
                .into_any_element(),
            div()
                .id(format!("grid-{prefix}-b"))
                .test_support()
                .w(rems(3.))
                .h(rems(2.))
                .into_any_element(),
        ]
    }

    struct GridRowHarness;

    impl Render for GridRowHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .items_start()
                .gap_4()
                .child(
                    v_flex()
                        .id("grid-row-actual")
                        .test_support()
                        .child(grid_row(cards("actual"))),
                )
                .child(
                    v_flex()
                        .id("grid-row-reference")
                        .test_support()
                        .child(h_flex().items_start().gap_3().children(cards("reference"))),
                )
        }
    }

    #[gpui_kit::test]
    fn grid_row_matches_direct_gap_3_row_geometry(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let handle = cx.open_window(size(px(800.), px(600.)), |window, cx| {
            let view = cx.new(|_| GridRowHarness);
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let actual_row = window.find("grid-row-actual").bounds();
            let reference_row = window.find("grid-row-reference").bounds();
            assert_eq!(
                actual_row.size.width.as_f32(),
                reference_row.size.width.as_f32()
            );
            assert_eq!(
                actual_row.size.height.as_f32(),
                reference_row.size.height.as_f32()
            );
            for slot in ["a", "b"] {
                let actual = window.find(format!("grid-actual-{slot}")).bounds();
                let reference = window.find(format!("grid-reference-{slot}")).bounds();
                assert_eq!(
                    actual.size.width.as_f32(),
                    reference.size.width.as_f32(),
                    "width {slot}"
                );
                assert_eq!(
                    actual.size.height.as_f32(),
                    reference.size.height.as_f32(),
                    "height {slot}"
                );
                assert_eq!(
                    actual.origin.x.as_f32() - actual_row.origin.x.as_f32(),
                    reference.origin.x.as_f32() - reference_row.origin.x.as_f32(),
                    "left offset {slot}"
                );
                assert_eq!(
                    actual.origin.y.as_f32() - actual_row.origin.y.as_f32(),
                    reference.origin.y.as_f32() - reference_row.origin.y.as_f32(),
                    "top offset {slot}"
                );
            }
            let actual_a = window.find("grid-actual-a").bounds();
            let actual_b = window.find("grid-actual-b").bounds();
            assert_eq!(
                actual_a.origin.y.as_f32(),
                actual_b.origin.y.as_f32(),
                "items_start aligns tops"
            );
            let gap = actual_b.origin.x.as_f32()
                - actual_a.origin.x.as_f32()
                - actual_a.size.width.as_f32();
            let expected_gap = 0.75 * window.rem_size().as_f32();
            assert!(
                (gap - expected_gap).abs() < 0.01,
                "gap {gap} matches rem gap {expected_gap}"
            );
        })
        .expect("render grid rows");
    }
}
