use super::filters_panel_width_rems;
use super::groups::{FilterToggle, toggle_spec};
use crate::services::catalog_service::CatalogFilters;

#[test]
fn filters_panel_width_is_compact_on_desktop_and_fluid_on_phone() {
    assert!((filters_panel_width_rems(1440., false) - 27.0).abs() < 0.01);
    assert!((filters_panel_width_rems(820., false) - 27.0).abs() < 0.01);
    assert!((filters_panel_width_rems(390., true) - 22.375).abs() < 0.01);
}

#[test]
fn filter_toggles_keep_ids_labels_and_field_mapping() {
    let rows: Vec<(&str, &str)> = FilterToggle::ALL
        .into_iter()
        .map(|toggle| (toggle.id(), toggle.label()))
        .collect();
    assert_eq!(
        rows,
        [
            ("explore-missing-metadata", "Missing metadata"),
            ("explore-missing-artwork", "Missing artwork"),
            ("explore-local-only", "Local only"),
            ("explore-available-only", "Available only"),
        ],
        "toggle ids and labels stay exact and in order"
    );

    for toggle in FilterToggle::ALL {
        let off = CatalogFilters::default();
        assert!(!toggle.is_on(&off), "{toggle:?} starts off");
        let spec = toggle_spec(toggle, &off);
        assert_eq!(spec.id, toggle.id());
        assert_eq!(spec.label, toggle.label());
        assert!(!spec.selected);

        let mut on = off.clone();
        toggle.toggle(&mut on);
        assert!(toggle.is_on(&on), "{toggle:?} turns on");
        assert_eq!(
            (
                on.missing_metadata_only,
                on.missing_artwork_only,
                on.local_only,
                on.available_only,
            ),
            (
                toggle == FilterToggle::MissingMetadata,
                toggle == FilterToggle::MissingArtwork,
                toggle == FilterToggle::LocalOnly,
                toggle == FilterToggle::AvailableOnly,
            ),
            "{toggle:?} toggles only its own field"
        );
        assert_eq!(spec.next, on);

        let on_spec = toggle_spec(toggle, &on);
        assert!(on_spec.selected);
        let mut back_off = on.clone();
        toggle.toggle(&mut back_off);
        assert_eq!(back_off, CatalogFilters::default());
    }
}
