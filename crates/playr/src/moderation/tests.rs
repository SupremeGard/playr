use super::*;
use crate::error::Engine;
use crate::search::HitSource;

fn hit(title: &str, source_name: Option<&str>, source: HitSource) -> Hit {
    Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds: 0,
        quality: None,
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: source_name.map(ToString::to_string),
        source,
    }
}

#[test]
fn blank_title_is_uncertain() {
    assert_eq!(check("", &[], None), Verdict::Uncertain);
    assert_eq!(check("   ", &[], None), Verdict::Uncertain);
    assert_eq!(
        check_hit(&hit(
            " ",
            None,
            HitSource::Archive {
                identifier: "x".to_string()
            }
        )),
        Verdict::Uncertain
    );
}

#[test]
fn blocked_title_is_block() {
    assert_eq!(
        check("Hot.Porn.Stars.XXX.2023 1080p", &[], None),
        Verdict::Block
    );
    assert_eq!(check("Sintel 2010 1080p", &[], None), Verdict::Allow);
}

#[test]
fn tainted_extra_text_is_block() {
    assert_eq!(
        check("Clean Title 2024", &["a pornographic description"], None),
        Verdict::Block
    );
    assert_eq!(
        check("Clean Title 2024", &["a wholesome description"], None),
        Verdict::Allow
    );
}

#[test]
fn denylisted_source_substring_is_block() {
    assert_eq!(
        check("Clean Title 2024", &[], Some("PornHub mirror")),
        Verdict::Block
    );
    assert_eq!(
        check("Clean Title 2024", &[], Some("xvideos.example")),
        Verdict::Block
    );
    assert_eq!(
        check("Clean Title 2024", &[], Some("1337x")),
        Verdict::Allow
    );
    assert_eq!(check("Clean Title 2024", &[], Some("YTS")), Verdict::Allow);
}

#[test]
fn check_hit_uses_source_name_and_engine() {
    let magnet = || HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
        engine: Engine::Knaben,
    };
    assert_eq!(
        check_hit(&hit("Clean Title 2024", Some("spankbang"), magnet())),
        Verdict::Block
    );
    assert_eq!(
        check_hit(&hit("Clean Title 2024", Some("1337x"), magnet())),
        Verdict::Allow
    );
    assert_eq!(
        check_hit(&hit(
            "Clean Title 2024",
            None,
            HitSource::Archive {
                identifier: "sintel".to_string()
            }
        )),
        Verdict::Allow
    );
}

#[test]
fn verdicts_are_cached_consistently() {
    for _ in 0..2 {
        assert_eq!(check("Sintel 2010 1080p", &[], Some("YTS")), Verdict::Allow);
        assert_eq!(
            check("Sintel 2010 1080p", &["porn"], Some("YTS")),
            Verdict::Block
        );
    }
}

#[test]
fn admin_file_lines_parser_skips_comments_blanks_and_dupes() {
    let text = "# comment\n\n  Example.COM  \n#another\nfoo.example\n\nEXAMPLE.com\n  # indented comment\n";
    assert_eq!(
        parse_blocked_source_lines(text),
        ["example.com", "foo.example"]
    );
    assert_eq!(parse_blocked_source_lines("").len(), 0);
    assert_eq!(parse_blocked_source_lines("# only comments\n\n").len(), 0);
}

#[test]
fn env_sources_parser_splits_colons_and_skips_empties() {
    assert_eq!(
        parse_blocked_source_env("Example.com: foo.example ::EXAMPLE.com:"),
        ["example.com", "foo.example"]
    );
    assert_eq!(parse_blocked_source_env("").len(), 0);
    assert_eq!(parse_blocked_source_env("::").len(), 0);
}

#[test]
fn source_denylist_matching_is_case_insensitive_substring() {
    let tokens = vec!["bad.example".to_string()];
    assert!(source_is_denied("BAD.EXAMPLE", &tokens));
    assert!(source_is_denied("mirror.bad.example.org", &tokens));
    assert!(!source_is_denied("badexample", &tokens));
    assert!(!source_is_denied("anything", &tokens));
    assert!(!source_is_denied("anything", &[]));
}

#[test]
fn unrequested_allow_adult_never_takes_effect() {
    assert!(!effective_allow_adult(false));
}

#[test]
fn is_visible_hides_blank_blocked_denylisted_and_tainted_without_override() {
    assert!(!is_visible_with_override("", &[], None, false));
    assert!(!is_visible_with_override("   ", &[], None, false));
    assert!(is_visible_with_override(
        "Sintel 2010 1080p",
        &[],
        None,
        false
    ));
    assert!(is_visible_with_override(
        "Clean Title 2024",
        &["a wholesome description"],
        Some("YTS"),
        false
    ));
    assert!(!is_visible_with_override(
        "Hot.Porn.Stars.XXX.2023 1080p",
        &[],
        None,
        false
    ));
    assert!(!is_visible_with_override(
        "Clean Title 2024",
        &["a pornographic description"],
        None,
        false
    ));
    assert!(!is_visible_with_override(
        "Clean Title 2024",
        &[],
        Some("PornHub mirror"),
        false
    ));
}

#[test]
fn is_visible_override_lifts_every_direction() {
    assert!(is_visible_with_override("", &[], None, true));
    assert!(is_visible_with_override(
        "Hot.Porn.Stars.XXX.2023 1080p",
        &["a pornographic description"],
        Some("PornHub mirror"),
        true
    ));
}

#[test]
fn is_visible_delegates_to_inner_with_current_admin_env() {
    let _env = lock_moderation_admin_env();
    let cases: &[(&str, &[&str], Option<&str>)] = &[
        ("", &[], None),
        ("Sintel 2010 1080p", &[], Some("YTS")),
        ("Clean Title 2024", &["a pornographic description"], None),
        ("Clean Title 2024", &[], Some("xvideos.example")),
    ];
    for (title, extras, source) in cases {
        assert_eq!(
            is_visible(title, extras, *source),
            is_visible_with_override(title, extras, *source, admin_override()),
            "title={title:?} source={source:?}"
        );
    }
}

#[test]
fn verdict_cache_len_counts_cached_verdicts() {
    let before = verdict_cache_len();
    let _verdict = check("A Genuinely Unique Title For Cache Len 987654", &[], None);
    assert!(verdict_cache_len() > before);
}

#[test]
fn status_summary_reports_always_on_and_counts() {
    let _env = lock_moderation_admin_env();
    let summary = status_summary();
    assert!(
        summary.starts_with("Adult blocking: always on"),
        "{summary}"
    );
    assert!(summary.contains("admin override:"), "{summary}");
    assert!(summary.contains("built-in"), "{summary}");
    assert!(summary.contains("configured"), "{summary}");
}

#[test]
fn verdict_cache_evicts_oldest_when_it_reaches_the_bound() {
    let mut cache = VerdictCache::new();
    for index in 0..MAX_VERDICT_CACHE_ENTRIES {
        cache.insert(format!("title-{index}"), Verdict::Allow);
    }
    assert_eq!(cache.len(), MAX_VERDICT_CACHE_ENTRIES);
    cache.insert("overflow".to_string(), Verdict::Block);
    assert_eq!(cache.len(), MAX_VERDICT_CACHE_ENTRIES);
    assert_eq!(cache.get("title-0"), None, "oldest entry is evicted");
    assert_eq!(cache.get("overflow"), Some(Verdict::Block));

    cache.insert("overflow".to_string(), Verdict::Allow);
    assert_eq!(cache.len(), MAX_VERDICT_CACHE_ENTRIES);
    assert_eq!(cache.get("overflow"), Some(Verdict::Allow));
}
