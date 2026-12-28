use std::fs;

use super::super::super::{StateHomeGuard, corrupt_backups};
use super::*;
use crate::services::MediaKind;
use crate::services::history_service::HistoryItem;

fn history_item(title: &str, episode_label: Option<&str>) -> HistoryItem {
    HistoryItem {
        title: title.to_string(),
        kind: if episode_label.is_some() {
            MediaKind::Episode
        } else {
            MediaKind::Movie
        },
        episode_label: episode_label.map(ToString::to_string),
        position_secs: None,
        played_at: 0,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed: None,
        watched_secs: 0,
        play_count: 0,
    }
}

fn cmd(title: &str, category: PaletteCategory, keywords: &str) -> PaletteCommand {
    PaletteCommand {
        id: format!("test-{title}"),
        title: title.to_string(),
        category,
        keywords: keywords.to_string(),
        action: PaletteAction::ScanLibrary,
    }
}

fn titles<'a>(commands: &[&'a PaletteCommand]) -> Vec<&'a str> {
    commands
        .iter()
        .map(|command| command.title.as_str())
        .collect()
}

#[test]
fn page_and_action_commands_always_present_no_dead_commands() {
    let commands = build_commands(&[]);
    let ids: Vec<&str> = commands.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        PaletteDestination::SIDEBAR[0],
        PaletteDestination::Home,
        "Home stays first in palette order"
    );
    for destination in PaletteDestination::SIDEBAR {
        assert!(
            ids.contains(&format!("go-{}", destination.id()).as_str()),
            "missing go-to for {destination:?}: {ids:?}"
        );
    }
    assert_eq!(PaletteDestination::Downloads.id(), "downloads");
    assert_eq!(PaletteDestination::Downloads.canonical_label(), "Downloads");
    assert!(
        ids.contains(&"go-downloads"),
        "downloads destination must be reachable from the palette: {ids:?}"
    );
    for expected in ["search-focus", "scan-library", "open-diagnostics"] {
        assert!(ids.contains(&expected), "missing {expected}: {ids:?}");
    }
    assert!(
        !ids.iter().any(|id| id.starts_with("play-recent-")),
        "no play-recent commands without history: {ids:?}"
    );
    assert!(
        !ids.iter().any(|id| id.contains("profile")),
        "dead profile command present: {ids:?}"
    );
    for command in &commands {
        assert_ne!(command.title, "");
        assert_ne!(command.id, "");
    }
}

#[test]
fn recent_play_commands_come_from_history_top_five_deduped() {
    let history = vec![
        history_item("Dune", None),
        history_item("Dark", Some("S01E02")),
        history_item("Dune", None),
        history_item("  ", None),
        history_item("Sintel", None),
        history_item("Arrival", None),
        history_item("Tenet", None),
        history_item("Heat", None),
    ];
    let commands = build_commands(&history);
    let plays: Vec<&PaletteCommand> = commands
        .iter()
        .filter(|c| matches!(c.action, PaletteAction::PlayRecent { .. }))
        .collect();
    assert_eq!(plays.len(), MAX_RECENT_PLAYS);
    let titles: Vec<&str> = plays.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Play Dune",
            "Play Dark S01E02",
            "Play Sintel",
            "Play Arrival",
            "Play Tenet"
        ]
    );
    match &plays[1].action {
        PaletteAction::PlayRecent {
            title,
            episode_label,
        } => {
            assert_eq!(title, "Dark");
            assert_eq!(episode_label.as_deref(), Some("S01E02"));
        }
        other => panic!("expected PlayRecent, got {other:?}"),
    }
}

#[test]
fn filter_empty_query_shows_recents_first_then_build_order() {
    let commands = build_commands(&[]);
    let recents = vec!["scan-library".to_string(), "go-settings".to_string()];
    let filtered = filter_commands(&commands, "", &recents);
    let ids: Vec<&str> = filtered.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids[0], "scan-library");
    assert_eq!(ids[1], "go-settings");
    assert_eq!(filtered.len(), commands.len());
    assert_eq!(ids[2], "go-home");
}

#[test]
fn filter_scoring_prefix_beats_word_beats_substring_beats_subsequence() {
    let commands = vec![
        cmd("Settings", PaletteCategory::GoTo, ""),
        cmd("Go to Settings", PaletteCategory::GoTo, ""),
        cmd("Resetting", PaletteCategory::Action, ""),
        cmd("Some Text Here", PaletteCategory::Action, ""),
    ];
    let filtered = filter_commands(&commands, "set", &[]);
    assert_eq!(
        titles(&filtered),
        ["Settings", "Go to Settings", "Resetting", "Some Text Here"]
    );
    let again = filter_commands(&commands, "set", &[]);
    assert_eq!(titles(&again), titles(&filtered));
}

#[test]
fn filter_tie_breaks_by_category_then_title() {
    let commands = vec![
        cmd("Alpha", PaletteCategory::Action, ""),
        cmd("Alpha", PaletteCategory::GoTo, ""),
    ];
    let filtered = filter_commands(&commands, "alpha", &[]);
    assert_eq!(filtered[0].category, PaletteCategory::GoTo);
    assert_eq!(filtered[1].category, PaletteCategory::Action);

    let commands = vec![
        cmd("Alpha Zulu", PaletteCategory::GoTo, ""),
        cmd("Alpha Bravo", PaletteCategory::GoTo, ""),
    ];
    let filtered = filter_commands(&commands, "alpha", &[]);
    assert_eq!(titles(&filtered), ["Alpha Bravo", "Alpha Zulu"]);
}

#[test]
fn filter_no_match_is_empty_and_keywords_match() {
    let commands = build_commands(&[]);
    assert_eq!(filter_commands(&commands, "zzzznope", &[]).len(), 0);
    let filtered = filter_commands(&commands, "doctor", &[]);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "open-diagnostics");
    let filtered = filter_commands(&commands, "search", &[]);
    assert_eq!(filtered[0].id, "search-focus");
}

#[test]
fn recents_record_dedups_bounds_and_skips_blank() {
    let mut recents: Vec<String> = Vec::new();
    assert!(!record_recent(&mut recents, "  "));
    for i in 0..14 {
        assert!(record_recent(&mut recents, &format!("cmd-{i}")));
    }
    assert_eq!(recents.len(), MAX_RECENT_COMMANDS);
    assert_eq!(recents[0], "cmd-13");
    assert!(record_recent(&mut recents, "cmd-10"));
    assert_eq!(recents[0], "cmd-10");
    assert_eq!(
        recents.iter().filter(|id| *id == "cmd-10").count(),
        1,
        "deduped: {recents:?}"
    );
    assert_eq!(recents.len(), MAX_RECENT_COMMANDS);
}

#[test]
fn recents_save_then_list_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-command-recents.json");
    save_to(
        &path,
        &[
            "go-home".to_string(),
            "go-home".to_string(),
            String::new(),
            "scan-library".to_string(),
        ],
    )
    .expect("save_to");
    assert_eq!(list_from(&path), ["go-home", "scan-library"]);
    let text = fs::read_to_string(&path).expect("read back");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    assert_eq!(value, serde_json::json!(["go-home", "scan-library"]));
}

#[test]
fn recents_list_quarantines_corrupt_file_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-command-recents.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage");
    assert_eq!(list_from(&path).len(), 0);
    assert!(!path.exists(), "corrupt original must be moved aside");
    let backups = corrupt_backups(dir.path(), "vistora-command-recents.json");
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);
    assert_eq!(list_from(&path).len(), 0);
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-command-recents.json").len(),
        1
    );
}

#[test]
fn ctx_save_then_list_round_trips_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    save(&ctx, &["go-home".to_string(), "scan-library".to_string()]).expect("save ctx");
    assert_eq!(
        ctx.path(FILE_NAME),
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join(FILE_NAME)
    );
    assert_eq!(list(&ctx), ["go-home", "scan-library"]);
}

#[test]
fn recents_list_from_skips_bad_entries_without_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-command-recents.json");
    let text = r#"["go-home", 42, null, {"id": "x"}, ["go-settings"], "  ", "scan-library"]"#;
    fs::write(&path, text).expect("write recents");

    assert_eq!(list_from(&path), ["go-home", "scan-library"]);
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-command-recents.json").len(),
        0
    );
}

#[test]
fn recents_path_for_profile_keeps_default_canonical_and_nests_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = Some(dir.path());
    let canonical_dir = dir.path().join("playr");
    assert_eq!(
        recents_path_for_profile(root, None),
        canonical_dir.join("vistora-command-recents.json")
    );
    assert_eq!(
        recents_path_for_profile(root, Some("../x")),
        recents_path_for_profile(root, None)
    );
    assert_eq!(
        recents_path_for_profile(root, Some("kid-zone")),
        canonical_dir
            .join("profiles")
            .join("kid-zone")
            .join("vistora-command-recents.json")
    );
}

#[test]
fn state_machine_open_close_move_wrap_and_keys() {
    let mut state = PaletteState::new();
    assert!(!state.is_open());
    assert_eq!(state.handle_key(PaletteKey::Down), PaletteEffect::None);
    assert_eq!(state.handle_key(PaletteKey::Escape), PaletteEffect::None);

    state.open(vec!["a".into(), "b".into(), "c".into()]);
    assert!(state.is_open());
    assert_eq!(state.selected_id(), Some("a"));
    state.move_next();
    assert_eq!(state.selected_id(), Some("b"));
    state.move_next();
    state.move_next();
    assert_eq!(state.selected_id(), Some("a"));
    state.move_prev();
    assert_eq!(state.selected_id(), Some("c"));

    state.set_query("x", vec!["only".into()]);
    assert_eq!(state.query(), "x");
    assert_eq!(state.selected_id(), Some("only"));

    assert_eq!(state.handle_key(PaletteKey::Escape), PaletteEffect::Close);
    assert!(!state.is_open());
    assert_eq!(state.query(), "");
}
