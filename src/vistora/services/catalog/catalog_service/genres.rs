use super::super::super::MediaRef;

/// Maximum selected genres retained by [`sanitize_genres`] (issue #61):
/// a selection is a handful of names; the bound keeps a hand-edited
/// settings file from bloating the persisted set without limit.
pub(crate) const MAX_FILTER_GENRES: usize = 20;

/// Trimmed, blank-dropped, case-insensitively deduplicated genres
/// (first casing wins), bounded to [`MAX_FILTER_GENRES`] (issue #61).
/// Pure.
#[must_use]
pub(crate) fn sanitize_genres(genres: &[String]) -> Vec<String> {
    let mut sanitized = dedup_trimmed(genres);
    sanitized.truncate(MAX_FILTER_GENRES);
    sanitized
}

/// [`sanitize_genres`] without the count bound (for computing the
/// genres actually present, and for cycle lists over them).
fn dedup_trimmed(genres: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for genre in genres {
        let trimmed = genre.trim();
        if trimmed.is_empty() {
            continue;
        }
        if out
            .iter()
            .any(|kept| kept.to_lowercase() == trimmed.to_lowercase())
        {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

/// The distinct genres present in `items` (issue #61): trimmed,
/// non-blank, case-insensitively distinct (first casing wins), sorted
/// case-insensitively so UI cycles/chips are deterministic. This is
/// the only genre list the filter bar offers — a genre no loaded item
/// carries is never presented as a working control.
#[must_use]
pub(crate) fn available_genres(items: &[MediaRef]) -> Vec<String> {
    let mut present: Vec<String> = Vec::new();
    for media in items {
        present.extend(media.genres.iter().cloned());
    }
    let mut genres = dedup_trimmed(&present);
    genres.sort_by_cached_key(|genre| genre.to_lowercase());
    genres
}

/// The next single-genre selection in a cycle over `available`
/// (issue #61): empty → first available → … → last → empty. A custom
/// selection (multiple genres, or one not in `available`) restarts at
/// empty, mirroring the Year/Seed preset cycles. Matching is trimmed
/// and case-insensitive; the returned name uses `available`'s casing.
#[must_use]
pub(crate) fn cycle_genre_selection(current: &[String], available: &[String]) -> Vec<String> {
    let available = dedup_trimmed(available);
    let Some(first) = available.first() else {
        return Vec::new();
    };
    let current = dedup_trimmed(current);
    if current.is_empty() {
        return vec![first.clone()];
    }
    if current.len() != 1 {
        return Vec::new();
    }
    let wanted = current[0].to_lowercase();
    match available
        .iter()
        .position(|genre| genre.to_lowercase() == wanted)
    {
        Some(index) if index + 1 < available.len() => vec![available[index + 1].clone()],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::MediaRef;
    use super::super::filters::CatalogFilters;
    use super::*;

    fn media(
        id: &str,
        title: &str,
        year: Option<i64>,
        kind: &str,
        quality: Option<u32>,
        seeds: i64,
    ) -> MediaRef {
        use crate::vistora::services::MediaKind;

        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            // Fixtures pass the legacy label spellings; derive the
            // structured kind from them so fixtures stay meaningful
            // under the structured-only `allows`.
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
            source_label: "Catalog".to_string(),
            quality,
            seeds,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            // `external_ids` = default via the spread.
            ..MediaRef::default()
        }
    }

    fn ids(items: &[MediaRef]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    fn rich(id: &str, title: &str) -> MediaRef {
        let mut item = media(id, title, Some(2020), "movie", None, 0);
        item.overview = "A synopsis.".to_string();
        item.rating = Some(8.0);
        item.genres = vec!["Drama".to_string()];
        item
    }

    #[test]
    fn issue61_genre_any_of_and_unknown_genre_excluded_when_selected() {
        let mut comedy = rich("c", "Funny");
        comedy.genres = vec!["Comedy".to_string()];
        let mut none = rich("n", "Genreless");
        none.genres = Vec::new();
        let items = vec![rich("d", "Serious"), comedy, none];
        let drama = CatalogFilters {
            genres: vec!["drama".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&drama.apply(&items)), ["d"]);
        let either = CatalogFilters {
            genres: vec![" Comedy ".to_string(), "Horror".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&either.apply(&items)), ["c"]);
        // Empty selection = no constraint (genre-less items pass again).
        assert_eq!(
            ids(&CatalogFilters::default().apply(&items)),
            ["d", "c", "n"]
        );
        // Blank-only selections restrict nothing.
        let blank = CatalogFilters {
            genres: vec!["  ".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&blank.apply(&items)), ["d", "c", "n"]);
    }

    #[test]
    fn issue61_available_genres_and_cycle_selection() {
        let mut a = rich("a", "A");
        a.genres = vec![" Drama ".to_string(), "comedy".to_string()];
        let mut b = rich("b", "B");
        b.genres = vec!["drama".to_string(), String::new(), "Horror".to_string()];
        let items = vec![a, b, rich("c", "C")];
        // Deterministic: trimmed, case-insensitively distinct (first
        // casing wins), sorted case-insensitively.
        assert_eq!(available_genres(&items), ["comedy", "Drama", "Horror"]);
        let available = available_genres(&items);
        assert_eq!(cycle_genre_selection(&[], &available), ["comedy"]);
        assert_eq!(
            cycle_genre_selection(&["comedy".to_string()], &available),
            ["Drama"]
        );
        assert_eq!(
            cycle_genre_selection(&["Horror".to_string()], &available),
            [] as [String; 0]
        );
        // Custom/multi or unavailable selections restart at Any (empty).
        assert_eq!(
            cycle_genre_selection(&["Nope".to_string()], &available),
            [] as [String; 0]
        );
        assert_eq!(
            cycle_genre_selection(&["Comedy".to_string(), "Drama".to_string()], &available),
            [] as [String; 0]
        );
        assert_eq!(cycle_genre_selection(&[], &[]), [] as [String; 0]);
    }
}
