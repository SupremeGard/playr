use serde_json::{Value, json};

use super::filters::CatalogFilters;

/// Maximum named filter presets kept (issue #61), most recently saved
/// surviving — mirroring the search-recents bound.
pub(crate) const MAX_FILTER_PRESETS: usize = 10;

/// Maximum preset-name length in chars (issue #61).
pub(crate) const MAX_FILTER_PRESET_NAME_CHARS: usize = 40;

/// A named snapshot of a [`CatalogFilters`] set (issue #61), persisted
/// per-profile in settings alongside the active filter set.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FilterPreset {
    /// Sanitized display name (see [`sanitize_filter_preset_name`]).
    pub name: String,
    /// The saved filter set (normalized on save/load).
    pub filters: CatalogFilters,
}

impl FilterPreset {
    /// `self` as a JSON object (`{"name": …, "filters": …}`) for
    /// persistence; see [`filter_presets_from_json_value`].
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        json!({
            "name": sanitize_filter_preset_name(&self.name).unwrap_or_default(),
            "filters": self.filters.to_json_value(),
        })
    }

    /// A preset from a persisted JSON value, or `None` when it carries
    /// no usable name (see [`sanitize_filter_preset_name`]). A missing
    /// or non-object `filters` value loads as the default filter set.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let name = sanitize_filter_preset_name(object.get("name").and_then(Value::as_str)?)?;
        let filters = object
            .get("filters")
            .map_or_else(CatalogFilters::default, CatalogFilters::from_json_value);
        Some(Self { name, filters })
    }
}

/// The sanitized preset name (issue #61): trimmed, truncated to
/// [`MAX_FILTER_PRESET_NAME_CHARS`] chars, or `None` when blank after
/// trimming. Pure.
#[must_use]
pub(crate) fn sanitize_filter_preset_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        trimmed
            .chars()
            .take(MAX_FILTER_PRESET_NAME_CHARS)
            .collect::<String>(),
    )
}

/// Sanitized presets (issue #61): names sanitized (blank dropped),
/// case-insensitive duplicates dropped (first occurrence — the most
/// recent, by [`upsert_filter_preset`] ordering — wins), filters
/// normalized, bounded to [`MAX_FILTER_PRESETS`]. Pure.
#[must_use]
pub(crate) fn sanitize_filter_presets(presets: &[FilterPreset]) -> Vec<FilterPreset> {
    let mut out: Vec<FilterPreset> = Vec::new();
    for preset in presets {
        let Some(name) = sanitize_filter_preset_name(&preset.name) else {
            continue;
        };
        if out
            .iter()
            .any(|kept| kept.name.to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        out.push(FilterPreset {
            name,
            filters: preset.filters.normalized(),
        });
        if out.len() >= MAX_FILTER_PRESETS {
            break;
        }
    }
    out
}

/// Save `filters` under `name` (issue #61, pure): the name is
/// sanitized (a blank name changes nothing and returns `false`); an
/// existing preset with the same name (case-insensitive) is replaced —
/// latest casing wins — and the saved preset moves to the front,
/// mirroring `search_recents::record`. The list is bounded to
/// [`MAX_FILTER_PRESETS`]. Returns whether the list changed.
pub(crate) fn upsert_filter_preset(
    presets: &mut Vec<FilterPreset>,
    name: &str,
    filters: CatalogFilters,
) -> bool {
    let Some(name) = sanitize_filter_preset_name(name) else {
        return false;
    };
    let before = presets.clone();
    *presets = sanitize_filter_presets(presets);
    let lowered = name.to_lowercase();
    presets.retain(|preset| preset.name.to_lowercase() != lowered);
    presets.insert(
        0,
        FilterPreset {
            name,
            filters: filters.normalized(),
        },
    );
    presets.truncate(MAX_FILTER_PRESETS);
    *presets != before
}

/// Remove the preset named `name` (case-insensitive, issue #61, pure).
/// Returns whether the list changed.
pub(crate) fn remove_filter_preset(presets: &mut Vec<FilterPreset>, name: &str) -> bool {
    let Some(name) = sanitize_filter_preset_name(name) else {
        return false;
    };
    let before = presets.clone();
    let lowered = name.to_lowercase();
    presets.retain(|preset| preset.name.to_lowercase() != lowered);
    *presets != before
}

/// Presets as a JSON array for persistence (sanitized form; see
/// [`filter_presets_from_json_value`]).
#[must_use]
pub(crate) fn filter_presets_to_json_value(presets: &[FilterPreset]) -> Value {
    Value::Array(
        sanitize_filter_presets(presets)
            .iter()
            .map(FilterPreset::to_json_value)
            .collect(),
    )
}

/// Presets from a persisted JSON value (issue #61): a non-array yields
/// none; entries without a usable name are skipped individually and
/// the rest are sanitized (see [`sanitize_filter_presets`]).
#[must_use]
pub(crate) fn filter_presets_from_json_value(value: &Value) -> Vec<FilterPreset> {
    let Some(rows) = value.as_array() else {
        return Vec::new();
    };
    let raw: Vec<FilterPreset> = rows
        .iter()
        .filter_map(FilterPreset::from_json_value)
        .collect();
    sanitize_filter_presets(&raw)
}

#[cfg(test)]
mod tests {
    use super::super::filters::{CatalogFilters, WatchedStatus};
    use super::*;

    #[test]
    fn issue61_preset_name_sanitizer_trims_truncates_and_rejects_blank() {
        assert_eq!(
            sanitize_filter_preset_name("  Cozy Nights  ").as_deref(),
            Some("Cozy Nights")
        );
        assert_eq!(sanitize_filter_preset_name("   "), None);
        assert_eq!(sanitize_filter_preset_name(""), None);
        let long = "é".repeat(50);
        let sanitized = sanitize_filter_preset_name(&long).expect("name");
        assert_eq!(sanitized.chars().count(), MAX_FILTER_PRESET_NAME_CHARS);
    }

    #[test]
    fn issue61_preset_upsert_remove_bounds_and_dedup() {
        let drama = CatalogFilters {
            genres: vec!["Drama".to_string()],
            ..CatalogFilters::default()
        };
        let mut presets: Vec<FilterPreset> = Vec::new();
        assert!(upsert_filter_preset(&mut presets, "Weekend", drama.clone()));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "Weekend");
        // Re-saving the identical front preset changes nothing.
        assert!(!upsert_filter_preset(
            &mut presets,
            "Weekend",
            drama.clone()
        ));
        // Case-insensitive replace: latest casing wins, moves to front.
        let rated = CatalogFilters {
            min_rating: Some(8.0),
            ..CatalogFilters::default()
        };
        assert!(upsert_filter_preset(&mut presets, "weekend", rated.clone()));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "weekend");
        assert_eq!(presets[0].filters.min_rating, Some(8.0));
        // Blank names are rejected without touching the list.
        assert!(!upsert_filter_preset(&mut presets, "  ", drama.clone()));
        assert_eq!(presets.len(), 1);
        // Bounded to MAX_FILTER_PRESETS most recent.
        for i in 0..15 {
            assert!(upsert_filter_preset(
                &mut presets,
                &format!("p{i}"),
                CatalogFilters::default()
            ));
        }
        assert_eq!(presets.len(), MAX_FILTER_PRESETS);
        assert_eq!(presets[0].name, "p14");
        // Remove is case-insensitive; absent names change nothing.
        assert!(remove_filter_preset(&mut presets, "P14"));
        assert!(!remove_filter_preset(&mut presets, "no-such"));
        assert_eq!(presets.len(), MAX_FILTER_PRESETS - 1);
    }

    #[test]
    fn issue61_sanitize_presets_dedups_bounds_and_normalizes() {
        let mut raw: Vec<FilterPreset> = vec![
            FilterPreset {
                name: "  First ".to_string(),
                filters: CatalogFilters {
                    min_rating: Some(99.0),
                    ..CatalogFilters::default()
                },
            },
            FilterPreset {
                name: "first".to_string(),
                filters: CatalogFilters::default(),
            },
            FilterPreset {
                name: "  ".to_string(),
                filters: CatalogFilters::default(),
            },
        ];
        for i in 0..15 {
            raw.push(FilterPreset {
                name: format!("p{i}"),
                filters: CatalogFilters::default(),
            });
        }
        let sanitized = sanitize_filter_presets(&raw);
        assert_eq!(sanitized.len(), MAX_FILTER_PRESETS);
        assert_eq!(sanitized[0].name, "First");
        assert_eq!(sanitized[0].filters.min_rating, Some(10.0));
        assert!(
            !sanitized
                .iter()
                .any(|preset| preset.name.contains("first") && preset.name != "First")
        );
    }

    #[test]
    fn issue61_presets_json_roundtrip_and_garbage_entries_skipped() {
        let presets = vec![
            FilterPreset {
                name: "Weekend".to_string(),
                filters: CatalogFilters {
                    genres: vec!["Comedy".to_string()],
                    ..CatalogFilters::default()
                },
            },
            FilterPreset {
                name: "Highly rated".to_string(),
                filters: CatalogFilters {
                    min_rating: Some(8.0),
                    watched: WatchedStatus::Watched,
                    ..CatalogFilters::default()
                },
            },
        ];
        let value = super::filter_presets_to_json_value(&presets);
        assert_eq!(super::filter_presets_from_json_value(&value), presets);
        // Non-array -> empty; bad entries skipped, strangers bounded.
        assert_eq!(
            super::filter_presets_from_json_value(&serde_json::json!({})),
            [] as [FilterPreset; 0]
        );
        let mixed = serde_json::json!([
            {"name": "Ok", "filters": {"min_rating": 7.0}},
            {"filters": {}},
            {"name": "  ", "filters": {}},
            "nope",
            {"name": "Second", "filters": "garbage"},
        ]);
        let loaded = super::filter_presets_from_json_value(&mixed);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "Ok");
        assert_eq!(loaded[1].name, "Second");
        assert_eq!(loaded[1].filters, CatalogFilters::default());
    }
}
