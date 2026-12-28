use super::*;

#[test]
fn empty_and_blank_inputs_translate_to_an_empty_query() {
    for raw in ["", "   ", "\t\n"] {
        assert_eq!(
            translate(raw, &vocab()),
            StructuredQuery::default(),
            "{raw:?}"
        );
    }
}

#[test]
fn plain_title_is_untouched_terms() {
    let q = translate("Dune Part Two", &vocab());
    assert_eq!(q.terms, "Dune Part Two");
    assert!(!q.has_constraints());
}

#[test]
fn sci_fi_movies_after_2020_parses_every_clause() {
    let q = translate("sci-fi movies after 2020", &vocab());
    assert_eq!(q.genres, ["Science Fiction"]);
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.year_from, Some(2020));
    assert_eq!(q.year_to, None);
    assert_eq!(q.terms, "");
}

#[test]
fn kind_words_movie_alone_and_series_words() {
    assert_eq!(translate("movie", &vocab()).kind, Some(QueryKind::Movie));
    assert_eq!(translate("movie", &vocab()).terms, "");
    assert_eq!(translate("Film", &vocab()).kind, Some(QueryKind::Movie));
    assert_eq!(translate("films", &vocab()).kind, Some(QueryKind::Movie));
    assert_eq!(translate("show", &vocab()).kind, Some(QueryKind::Series));
    assert_eq!(translate("shows", &vocab()).kind, Some(QueryKind::Series));
    assert_eq!(translate("tv", &vocab()).kind, Some(QueryKind::Series));
    assert_eq!(translate("series", &vocab()).kind, Some(QueryKind::Series));
    let q = translate("movie series", &vocab());
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.terms, "");
    let q = translate("tv show", &vocab());
    assert_eq!(q.kind, Some(QueryKind::Series));
    assert_eq!(q.terms, "");
}

#[test]
fn kind_word_inside_a_title_is_consumed_documented_collateral() {
    let q = translate("Movie Night", &vocab());
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.terms, "Night");
}

#[test]
fn bare_year_range_decade_and_clause_years() {
    let q = translate("Dune 2021", &vocab());
    assert_eq!(q.terms, "Dune");
    assert_eq!((q.year_from, q.year_to), (Some(2021), Some(2021)));

    let q = translate("Dune after 2020", &vocab());
    assert_eq!(q.terms, "Dune");
    assert_eq!((q.year_from, q.year_to), (Some(2020), None));

    let q = translate("Dune before 2010", &vocab());
    assert_eq!((q.year_from, q.year_to), (None, Some(2010)));

    let q = translate("Dune 2020s", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(2020), Some(2029)));
    assert_eq!(q.terms, "Dune");

    let q = translate("Dune 1999-2005", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));

    let q = translate("Dune 1999 - 2005", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));
    assert_eq!(q.terms, "Dune");

    let q = translate("Dune from 1999 to 2005", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));
    assert_eq!(q.terms, "Dune");

    let q = translate("Dune in 2021", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(2021), Some(2021)));
    assert_eq!(q.terms, "Dune");

    let q = translate("Dune 2005-1999", &vocab());
    assert_eq!((q.year_from, q.year_to), (Some(1999), Some(2005)));

    let q = translate("2021", &vocab());
    assert_eq!(q.terms, "");
    assert_eq!(q.single_year(), Some(2021));
}

#[test]
fn non_year_numbers_and_out_of_range_years_stay_in_terms() {
    let q = translate("Apollo 13", &vocab());
    assert_eq!(q.terms, "Apollo 13");
    assert_eq!((q.year_from, q.year_to), (None, None));

    let q = translate("Movie 1899", &vocab());
    assert_eq!(q.terms, "1899");
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!((q.year_from, q.year_to), (None, None));

    let q = translate("Dune 2023s", &vocab());
    assert_eq!(q.terms, "Dune 2023s");
    assert_eq!((q.year_from, q.year_to), (None, None));

    let q = translate("Dune after", &vocab());
    assert_eq!(q.terms, "Dune after");
    assert_eq!((q.year_from, q.year_to), (None, None));
}

#[test]
fn punctuation_wrapped_year_is_recognised() {
    let q = translate("Dune: Part Two (2021)", &vocab());
    assert_eq!(q.single_year(), Some(2021));
    assert_eq!(q.terms, "Dune: Part Two");
}

#[test]
fn episode_forms_parse_via_the_release_parser() {
    let q = translate("Breaking Bad S01E02", &vocab());
    assert_eq!(q.episode_pair(), Some((1, 2)));
    assert_eq!(q.terms, "Breaking Bad");

    let q = translate("Dark S01E02-E03", &vocab());
    assert_eq!(q.episode_pair(), Some((1, 2)));
    assert_eq!(q.terms, "Dark");

    let q = translate("S01E02", &vocab());
    assert_eq!(q.episode_pair(), Some((1, 2)));
    assert_eq!(q.terms, "");

    let q = translate("Dark Season 2 Episode 5", &vocab());
    assert_eq!(q.episode_pair(), Some((2, 5)));
    assert_eq!(q.terms, "Dark");

    let q = translate("Dark S03", &vocab());
    assert_eq!(q.season, Some(3));
    assert_eq!(q.episode, None);
    assert_eq!(q.episode_pair(), None);
    assert_eq!(q.terms, "Dark");

    let q = translate("Sintel 2010", &vocab());
    assert_eq!(q.episode_pair(), None);
    assert_eq!(q.season, None);
}

#[test]
fn genre_words_match_the_supplied_vocab_whole_word_only() {
    let q = translate("comedy night 2020", &vocab());
    assert_eq!(q.genres, ["Comedy"]);
    assert_eq!(q.terms, "night");
    assert_eq!(q.single_year(), Some(2020));

    let q = translate("COMEDY Night", &vocab());
    assert_eq!(q.genres, ["Comedy"]);
    assert_eq!(q.terms, "Night");

    let q = translate("action & adventure films", &vocab());
    assert_eq!(q.genres, ["Action & Adventure"]);
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.terms, "");

    let q = translate("Science Fiction epic", &vocab());
    assert_eq!(q.genres, ["Science Fiction"]);
    assert_eq!(q.terms, "epic");

    let q = translate("comedies night", &vocab());
    assert!(q.genres.is_empty(), "{q:?}");
    assert_eq!(q.terms, "comedies night");

    let odd = vec!["sciENCE fiction".to_string()];
    let q = translate("Science Fiction epic", &odd);
    assert_eq!(q.genres, ["sciENCE fiction"]);

    let q = translate("comedy night", &[]);
    assert!(q.genres.is_empty(), "{q:?}");
    assert_eq!(q.terms, "comedy night");
}

#[test]
fn genre_aliases_map_to_canonical_names() {
    for raw in ["sci-fi epic", "scifi epic", "sci fi epic"] {
        let q = translate(raw, &vocab());
        assert_eq!(q.genres, ["Science Fiction"], "{raw}");
        assert_eq!(q.terms, "epic", "{raw}");
    }
}

#[test]
fn default_vocab_covers_the_tmdb_genre_names() {
    let vocab = super::genre_vocab();
    for name in [
        "Action",
        "Comedy",
        "Drama",
        "Horror",
        "Science Fiction",
        "Thriller",
    ] {
        assert!(
            vocab.iter().any(|g| g == name),
            "missing {name} in {vocab:?}"
        );
    }
}

#[test]
fn person_phrasing_extracts_names_and_stops_at_clauses() {
    let q = translate("Dune with Timothee Chalamet", &vocab());
    assert_eq!(q.person_terms, ["Timothee Chalamet"]);
    assert_eq!(q.terms, "Dune");

    let q = translate("Heat directed by Michael Mann", &vocab());
    assert_eq!(q.person_terms, ["Michael Mann"]);
    assert_eq!(q.terms, "Heat");

    let q = translate("starring Sigourney Weaver movies", &vocab());
    assert_eq!(q.person_terms, ["Sigourney Weaver"]);
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.terms, "");

    let q = translate(
        "Dune with Timothee Chalamet directed by Denis Villeneuve",
        &vocab(),
    );
    assert_eq!(q.person_terms, ["Timothee Chalamet", "Denis Villeneuve"]);
    assert_eq!(q.terms, "Dune");

    let q = translate("Dune with Timothee Chalamet after 2020", &vocab());
    assert_eq!(q.person_terms, ["Timothee Chalamet"]);
    assert_eq!(q.year_from, Some(2020));
    assert_eq!(q.terms, "Dune");

    let q = translate("dune with timothee chalamet", &vocab());
    assert_eq!(q.person_terms, ["timothee chalamet"]);
    assert_eq!(q.terms, "dune");
}

#[test]
fn person_phrasing_needs_a_name_and_skips_title_stopwords() {
    let q = translate("Dune with", &vocab());
    assert!(q.person_terms.is_empty(), "{q:?}");
    assert_eq!(q.terms, "Dune with");

    let q = translate("Gone with the Wind", &vocab());
    assert!(q.person_terms.is_empty(), "{q:?}");
    assert_eq!(q.terms, "Gone with the Wind");
}

#[test]
fn combined_natural_language_query() {
    let q = translate("sci-fi movies after 2020 with Timothee Chalamet", &vocab());
    assert_eq!(q.genres, ["Science Fiction"]);
    assert_eq!(q.kind, Some(QueryKind::Movie));
    assert_eq!(q.year_from, Some(2020));
    assert_eq!(q.person_terms, ["Timothee Chalamet"]);
    assert_eq!(q.terms, "");
}

#[test]
fn unknown_phrasing_stays_literal() {
    let q = translate("dunesday the fandango", &vocab());
    assert_eq!(q.terms, "dunesday the fandango");
    assert!(!q.has_constraints());
}

#[test]
fn unicode_and_very_long_inputs_do_not_panic() {
    let q = translate("Amélie 2001", &vocab());
    assert_eq!(q.terms, "Amélie");
    assert_eq!(q.single_year(), Some(2001));

    let q = translate("🎬 Dune 🎬", &vocab());
    assert!(q.terms.contains("Dune"), "{q:?}");

    let long = "word ".repeat(500);
    let q = translate(&long, &vocab());
    assert_eq!(q.terms.split_whitespace().count(), 500);
}

#[test]
fn search_text_falls_back_to_raw_when_terms_are_consumed() {
    let q = translate("2021", &vocab());
    assert_eq!(q.search_text("2021"), "2021");
    let q = translate("S01E02", &vocab());
    assert_eq!(q.search_text("S01E02"), "S01E02");
    let q = translate("Dune 2021", &vocab());
    assert_eq!(q.search_text("Dune 2021"), "Dune");
    let q = translate("movie", &vocab());
    assert_eq!(q.search_text("movie"), "movie");
    assert_eq!(q.search_text("  "), "");
}
