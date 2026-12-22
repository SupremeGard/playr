use super::filters_panel_width_rems;

#[test]
fn filters_panel_width_is_compact_on_desktop_and_fluid_on_phone() {
    assert!((filters_panel_width_rems(1440., false) - 27.0).abs() < 0.01);
    assert!((filters_panel_width_rems(820., false) - 27.0).abs() < 0.01);
    assert!((filters_panel_width_rems(390., true) - 22.375).abs() < 0.01);
}
