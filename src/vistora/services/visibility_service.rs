//! Display-moderation visibility filters (issue #83): the fail-closed
//! predicates deciding whether a row may be shown live in the service
//! layer, one per DTO.
//!
//! Slice 1 (issue #83) moves only the [`MediaRef`] predicate here; the
//! predicates for the other DTOs (`TmdbTitle`, history, watchlist,
//! ratings, collections) still live in `app.rs` pending later slices.
//!
//! Filtering is display-only: persisted rows are never deleted. The
//! predicates are fail-closed, and the admin override — derived from
//! the environment at the call sites and passed in as a `bool` —
//! lifts the denylisted/blank directions when it allows.

use super::MediaRef;

/// Whether a [`MediaRef`] row may be shown: title + source label,
/// with overview/genres/cast, the play target and the poster path as
/// extra texts (all already on the row). `allow_override` must be the
/// captured [`crate::moderation::admin_override`] flag.
pub fn media_ref_is_visible(media: &MediaRef, allow_override: bool) -> bool {
    let genres = media.genres.join(" ");
    let poster = media
        .poster_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let mut extras: Vec<&str> = vec![media.overview.as_str()];
    if !genres.is_empty() {
        extras.push(genres.as_str());
    }
    if let Some(play_target) = media.play_target.as_deref() {
        extras.push(play_target);
    }
    if let Some(poster) = poster.as_deref() {
        extras.push(poster);
    }
    extras.extend(media.cast.iter().map(String::as_str));
    crate::moderation::is_visible_with_override(
        &media.title,
        &extras,
        Some(&media.source_label),
        allow_override,
    )
}

/// Drop every [`MediaRef`] row failing [`media_ref_is_visible`].
pub fn retain_visible_media_refs(items: &mut Vec<MediaRef>, allow_override: bool) {
    items.retain(|item| media_ref_is_visible(item, allow_override));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media_ref(title: &str, source_label: &str, overview: &str) -> MediaRef {
        MediaRef {
            id: format!("id-{title}"),
            title: title.to_string(),
            year: None,
            kind_label: "movie".to_string(),
            source_label: source_label.to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: overview.to_string(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            ..MediaRef::default()
        }
    }

    #[test]
    fn retain_visible_media_refs_hides_blank_denylisted_and_tainted_without_override() {
        let mut items = vec![
            media_ref("Sintel", "Catalog", "A wholesome short film."),
            media_ref("  ", "Catalog", ""),
            media_ref("Clean Title 2024", "PornHub mirror", ""),
            media_ref("Clean Title 2024", "Catalog", "a pornographic description"),
            media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
        ];
        retain_visible_media_refs(&mut items, false);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Sintel"]);

        // Admin override lifts every direction.
        let mut items = vec![
            media_ref("  ", "Catalog", ""),
            media_ref("Hot.Porn.Stars.XXX.2023", "PornHub mirror", "pornographic"),
        ];
        retain_visible_media_refs(&mut items, true);
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn person_search_blocked_title_never_surfaces_through_display_filter() {
        // Issue #64 moderation regression: rows arriving via the TMDB
        // person-search path are labelled Catalog exactly like title
        // search rows (MediaRef::from_tmdb), and the same display
        // filter that gates every other result path drops blocked
        // ones — a blocked person-search hit must never surface.
        let mut items = vec![
            media_ref("Dune: Part Two", "Catalog", "A wholesome epic."),
            media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
        ];
        retain_visible_media_refs(&mut items, false);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Dune: Part Two"]);
    }
}
