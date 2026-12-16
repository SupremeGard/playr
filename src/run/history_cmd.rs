//! `playr history` and `playr backup` subcommands and their formatting.

use crate::cli::{BackupAction, BackupArgs, HistoryArgs};
use crate::error::Result;

/// `playr history`: print the watch history, most recent first.
///
/// [`crate::history::load`] reads a missing or corrupt file as an empty
/// history, so an empty history prints `{"entries":[]}` (JSON) or
/// `no watch history` (text) rather than failing. Entries failing
/// display moderation are omitted from both forms (see
/// [`visible_history_entries`]); the history file is not modified.
pub(super) fn history(args: &HistoryArgs) {
    let history = crate::history::load(&crate::history::default_history_path());
    // Display-only moderation: hidden entries stay in the history
    // file untouched; both the text and `--json` paths print only the
    // visible subset (fail-closed, admin override is the only lift).
    let visible = visible_history_entries(&history.entries, crate::moderation::admin_override());
    if args.json {
        println!("{}", history_json(&visible));
    } else if visible.is_empty() {
        println!("no watch history");
    } else {
        for (index, entry) in sorted_history_entries(&visible).iter().enumerate() {
            println!("{}", history_line(index + 1, entry));
        }
    }
}

/// `playr backup export|import`: back up (or restore) the state files
/// next to the history file — history, watchlist, settings (API keys
/// stripped), and search recents — via [`crate::backup`]. The state
/// directory is the history file's parent, exactly where the VISTORA
/// services resolve their files, so this works in the default CLI
/// build without the `vistora` feature.
pub(super) fn backup(args: &BackupArgs) -> Result<()> {
    let state_dir = crate::backup::default_state_dir();
    match &args.action {
        BackupAction::Export(export) => {
            let summary = crate::backup::export_backup(&state_dir, &export.path)?;
            println!("backup written to {}", summary.destination.display());
            println!(
                "history: {}",
                count_text(summary.history_entries, "entries")
            );
            println!(
                "watchlist: {}",
                count_text(summary.watchlist_items, "items")
            );
            match summary.settings_fields {
                Some(fields) => {
                    println!("settings: {fields} fields (api keys stripped)");
                }
                None => println!("settings: not included"),
            }
            println!(
                "search_recents: {}",
                count_text(summary.search_recents, "recents")
            );
        }
        BackupAction::Import(import) => {
            let summary = crate::backup::import_backup(
                &state_dir,
                &import.path,
                if import.force {
                    crate::backup::ImportMode::Overwrite
                } else {
                    crate::backup::ImportMode::RefuseExisting
                },
            )?;
            println!(
                "{}",
                restored_line(
                    crate::backup::HISTORY_FILE,
                    summary.history_entries,
                    "entries"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::WATCHLIST_FILE,
                    summary.watchlist_items,
                    "items"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::SETTINGS_FILE,
                    summary.settings_fields,
                    "fields"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::SEARCH_RECENTS_FILE,
                    summary.search_recents,
                    "recents"
                )
            );
        }
    }
    Ok(())
}

/// `{n} {noun}` for a present section count, `not included` otherwise.
fn count_text(count: Option<usize>, noun: &str) -> String {
    count.map_or_else(|| "not included".to_string(), |n| format!("{n} {noun}"))
}

/// One import summary line: `restored <file> ({n} {noun})` for a
/// restored section, `skipped <file> (not in backup)` otherwise.
fn restored_line(file: &str, count: Option<usize>, noun: &str) -> String {
    count.map_or_else(
        || format!("skipped {file} (not in backup)"),
        |n| format!("restored {file} ({n} {noun})"),
    )
}

/// The [`crate::history::HistoryEntry`] rows `playr history` may show:
/// those passing [`crate::moderation::is_visible_with_override`] for
/// their title alone (history stores no source or extra texts).
/// `allow_override` must already be [`crate::moderation::admin_override`]-gated
/// by the caller.
fn visible_history_entries(
    entries: &[crate::history::HistoryEntry],
    allow_override: bool,
) -> Vec<crate::history::HistoryEntry> {
    entries
        .iter()
        .filter(|entry| {
            crate::moderation::is_visible_with_override(&entry.title, &[], None, allow_override)
        })
        .cloned()
        .collect()
}

/// History entries in display order: `played_at` descending, with ties
/// broken by later on-disk order first (the order `entries` is stored in).
fn sorted_history_entries(
    entries: &[crate::history::HistoryEntry],
) -> Vec<&crate::history::HistoryEntry> {
    let mut indexed: Vec<(usize, &crate::history::HistoryEntry)> =
        entries.iter().enumerate().collect();
    indexed.sort_by(|left, right| {
        right
            .1
            .played_at
            .cmp(&left.1.played_at)
            .then_with(|| right.0.cmp(&left.0))
    });
    indexed.into_iter().map(|(_, entry)| entry).collect()
}

/// One text line for `playr history`:
/// `{n}. {title}[ S{season:02}E{episode:02}] · resume {h:mm:ss|none} · played {played_at}`.
fn history_line(n: usize, entry: &crate::history::HistoryEntry) -> String {
    use crate::history::HistoryKind;

    let episode_suffix = if entry.kind == HistoryKind::Episode {
        match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => format!(" S{season:02}E{episode:02}"),
            _ => String::new(),
        }
    } else {
        String::new()
    };
    format!(
        "{n}. {}{episode_suffix} · resume {} · played {}",
        entry.title,
        format_resume(entry.position_secs),
        entry.played_at
    )
}

/// A resume position as `h:mm:ss`, or `none` when none was recorded.
fn format_resume(position_secs: Option<u64>) -> String {
    position_secs.map_or_else(
        || "none".to_string(),
        |secs| format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60),
    )
}

/// One compact JSON object for `playr history --json`:
/// `{"entries":[...]}` most recent first (see [`sorted_history_entries`]).
/// Unlike the on-disk format, absent season/episode/position are explicit
/// `null`s here for parser simplicity.
fn history_json(entries: &[crate::history::HistoryEntry]) -> String {
    use crate::history::HistoryKind;

    let values: Vec<serde_json::Value> = sorted_history_entries(entries)
        .iter()
        .map(|entry| {
            let kind = match entry.kind {
                HistoryKind::Movie => "movie",
                HistoryKind::Episode => "episode",
            };
            serde_json::json!({
                "title": entry.title,
                "kind": kind,
                "season": entry.season,
                "episode": entry.episode,
                "played_at": entry.played_at,
                "position_secs": entry.position_secs,
            })
        })
        .collect();
    serde_json::json!({ "entries": values }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_json_orders_most_recent_first_ties_later_on_disk_first_and_nulls_are_explicit() {
        use crate::history::HistoryEntry;

        // Arrange: on-disk order is Sintel, Dark, Other, Tie Episode.
        let entries = vec![
            HistoryEntry::movie("Sintel", 100),
            HistoryEntry::episode("Dark", Some(1), Some(2), 300).with_position(Some(3723)),
            HistoryEntry::movie("Other Film", 200).with_position(Some(60)),
            HistoryEntry::episode("Tie Show", Some(2), Some(1), 200),
        ];

        // Act
        let text = history_json(&entries);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");

        // Assert: played_at descending; the 200 tie puts the later
        // on-disk entry ("Tie Show") before "Other Film".
        let titles: Vec<&str> = listed
            .iter()
            .map(|entry| entry["title"].as_str().expect("title"))
            .collect();
        assert_eq!(titles, ["Dark", "Tie Show", "Other Film", "Sintel"]);

        let dark = &listed[0];
        assert_eq!(dark["kind"], "episode");
        assert_eq!(dark["season"], 1);
        assert_eq!(dark["episode"], 2);
        assert_eq!(dark["played_at"], 300);
        assert_eq!(dark["position_secs"], 3723);

        let tie_show = &listed[1];
        assert_eq!(tie_show["kind"], "episode");
        assert_eq!(tie_show["season"], 2);
        assert_eq!(tie_show["episode"], 1);
        assert!(tie_show["position_secs"].is_null());

        let sintel = &listed[3];
        assert_eq!(sintel["kind"], "movie");
        assert!(sintel["season"].is_null());
        assert!(sintel["episode"].is_null());
        assert!(sintel["position_secs"].is_null());
        assert_eq!(sintel["played_at"], 100);

        // Empty history is exactly the documented empty shape.
        assert_eq!(history_json(&[]), "{\"entries\":[]}");
    }

    #[test]
    fn visible_history_entries_hides_blank_and_adult_for_both_text_and_json_paths() {
        use crate::history::HistoryEntry;

        let entries = vec![
            HistoryEntry::movie("Sintel", 100),
            HistoryEntry::movie("", 400),
            HistoryEntry::movie("Hot.Porn.Stars.XXX.2023", 300),
            HistoryEntry::episode("Dark", Some(1), Some(2), 200),
        ];

        // The display filter the `history` command applies before both
        // the text loop and `history_json` (history file untouched).
        let visible = visible_history_entries(&entries, false);
        let titles: Vec<&str> = visible.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, ["Sintel", "Dark"]);

        // JSON path over the filtered entries excludes hidden rows.
        let text = history_json(&visible);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");
        let json_titles: Vec<&str> = listed
            .iter()
            .map(|entry| entry["title"].as_str().expect("title"))
            .collect();
        assert_eq!(json_titles, ["Dark", "Sintel"]);

        // Text path over the filtered entries applies the same filter.
        let text_titles: Vec<&str> = sorted_history_entries(&visible)
            .iter()
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(text_titles, ["Dark", "Sintel"]);

        // Admin override lifts every direction.
        let visible = visible_history_entries(&entries, true);
        assert_eq!(visible.len(), 4);
    }

    #[test]
    fn history_line_formats_episode_suffix_resume_and_played_at() {
        use crate::history::HistoryEntry;

        // Arrange / Assert (independently computed expectations).
        let movie = HistoryEntry::movie("Sintel", 100).with_position(Some(3723));
        assert_eq!(
            history_line(1, &movie),
            "1. Sintel · resume 1:02:03 · played 100"
        );

        let episode = HistoryEntry::episode("Dark", Some(1), Some(2), 200);
        assert_eq!(
            history_line(2, &episode),
            "2. Dark S01E02 · resume none · played 200"
        );

        let zero = HistoryEntry::movie("Zero", 0).with_position(Some(0));
        assert_eq!(
            history_line(3, &zero),
            "3. Zero · resume 0:00:00 · played 0"
        );

        let long = HistoryEntry::movie("Long", 5).with_position(Some(90_061));
        assert_eq!(
            history_line(4, &long),
            "4. Long · resume 25:01:01 · played 5"
        );
    }
}
