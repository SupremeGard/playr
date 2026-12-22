use crate::cli::{BackupAction, BackupArgs, HistoryArgs};
use crate::error::Result;

pub(super) fn history(args: &HistoryArgs) {
    let history = crate::history::load(&crate::history::default_history_path());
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

pub(super) fn backup(args: &BackupArgs) -> Result<()> {
    let state_root = crate::history::resolve_state_home();
    let _state_lock = crate::state_lock::StateLockGuard::try_acquire(state_root.as_deref())?;
    let state_dir = crate::backup::default_state_dir();
    match &args.action {
        BackupAction::Export(export) => {
            let summary = crate::backup::export_backup(&state_dir, &export.path)?;
            print_export_summary(&summary);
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
            print_import_summary(&summary);
        }
    }
    Ok(())
}

fn print_export_summary(summary: &crate::backup::ExportSummary) {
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
    println!(
        "collections: {}",
        count_text(summary.collections, "collections")
    );
    println!("ratings: {}", count_text(summary.ratings, "ratings"));
    println!(
        "command_recents: {}",
        count_text(summary.command_recents, "recents")
    );
    println!("profile: {}", count_text(summary.profile_fields, "fields"));
}

fn print_import_summary(summary: &crate::backup::ImportSummary) {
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
    println!(
        "{}",
        restored_line(
            crate::backup::COLLECTIONS_FILE,
            summary.collections,
            "collections"
        )
    );
    println!(
        "{}",
        restored_line(crate::backup::RATINGS_FILE, summary.ratings, "ratings")
    );
    println!(
        "{}",
        restored_line(
            crate::backup::COMMAND_RECENTS_FILE,
            summary.command_recents,
            "recents"
        )
    );
    println!(
        "{}",
        restored_line(
            crate::backup::PROFILE_FILE,
            summary.profile_fields,
            "fields"
        )
    );
}

fn count_text(count: Option<usize>, noun: &str) -> String {
    count.map_or_else(|| "not included".to_string(), |n| format!("{n} {noun}"))
}

fn restored_line(file: &str, count: Option<usize>, noun: &str) -> String {
    count.map_or_else(
        || format!("skipped {file} (not in backup)"),
        |n| format!("restored {file} ({n} {noun})"),
    )
}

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

fn format_resume(position_secs: Option<u64>) -> String {
    position_secs.map_or_else(
        || "none".to_string(),
        |secs| format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60),
    )
}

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

        let entries = vec![
            HistoryEntry::movie("Sintel", 100),
            HistoryEntry::episode("Dark", Some(1), Some(2), 300).with_position(Some(3723)),
            HistoryEntry::movie("Other Film", 200).with_position(Some(60)),
            HistoryEntry::episode("Tie Show", Some(2), Some(1), 200),
        ];

        let text = history_json(&entries);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");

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

        let visible = visible_history_entries(&entries, false);
        let titles: Vec<&str> = visible.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, ["Sintel", "Dark"]);

        let text = history_json(&visible);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");
        let json_titles: Vec<&str> = listed
            .iter()
            .map(|entry| entry["title"].as_str().expect("title"))
            .collect();
        assert_eq!(json_titles, ["Dark", "Sintel"]);

        let text_titles: Vec<&str> = sorted_history_entries(&visible)
            .iter()
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(text_titles, ["Dark", "Sintel"]);

        let visible = visible_history_entries(&entries, true);
        assert_eq!(visible.len(), 4);
    }

    #[test]
    fn history_line_formats_episode_suffix_resume_and_played_at() {
        use crate::history::HistoryEntry;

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
