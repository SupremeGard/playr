use clap::Parser;

use super::*;

#[test]
fn parses_a_target_and_a_title_search() {
    let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
    assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
    assert!(cli.command.is_none());

    let cli = Cli::parse_from(["playr", "find", "night", "of", "the", "living", "dead"]);
    assert!(cli.target.is_none());
    let Some(Command::Find(find)) = cli.command else {
        panic!("expected the find subcommand");
    };
    assert_eq!(find.query, ["night", "of", "the", "living", "dead"]);
}

#[test]
fn setup_and_doctor_parse_as_bare_subcommands() {
    assert!(matches!(
        Cli::parse_from(["playr", "setup"]).command,
        Some(Command::Setup)
    ));
    assert!(matches!(
        Cli::parse_from(["playr", "doctor"]).command,
        Some(Command::Doctor(_))
    ));
    let cli = Cli::parse_from(["playr", "--player", "mpv", "doctor"]);
    assert!(matches!(cli.command, Some(Command::Doctor(_))));
    assert_eq!(cli.player, "mpv");
}

#[test]
fn doctor_subcommand_parses_with_optional_json_flag() {
    let cli = Cli::parse_from(["playr", "doctor"]);
    assert!(cli.target.is_none());
    let Some(Command::Doctor(doctor)) = &cli.command else {
        panic!("expected the doctor subcommand");
    };
    assert!(!doctor.json);

    let cli = Cli::parse_from(["playr", "doctor", "--json"]);
    let Some(Command::Doctor(doctor)) = cli.command else {
        panic!("expected the doctor subcommand");
    };
    assert!(doctor.json);
}

#[test]
fn history_subcommand_parses_with_optional_json_flag() {
    let cli = Cli::parse_from(["playr", "history"]);
    assert!(cli.target.is_none());
    let Some(Command::History(history)) = &cli.command else {
        panic!("expected the history subcommand");
    };
    assert!(!history.json);

    let cli = Cli::parse_from(["playr", "history", "--json"]);
    let Some(Command::History(history)) = cli.command else {
        panic!("expected the history subcommand");
    };
    assert!(history.json);
}

#[test]
fn season_and_episode_flags_parse_within_range() {
    let cli = Cli::parse_from(["playr", "--season", "2", "--episode", "5", "find", "show"]);
    assert_eq!(cli.season, Some(2));
    assert_eq!(cli.episode, Some(5));
    assert!(Cli::try_parse_from(["playr", "--episode", "5", "find", "show"]).is_err());
    assert!(Cli::try_parse_from(["playr", "--season", "100", "find", "show"]).is_err());
    assert!(Cli::try_parse_from(["playr", "--season", "0", "find", "show"]).is_err());
}

#[test]
fn sub_lang_flag_parses_globally() {
    let cli = Cli::parse_from(["playr", "--sub-lang", "pt-BR", "magnet:?xt=urn:btih:x"]);
    assert_eq!(cli.sub_lang.as_deref(), Some("pt-BR"));
    let cli = Cli::parse_from(["playr", "find", "sintel", "--sub-lang", "en"]);
    assert_eq!(cli.sub_lang.as_deref(), Some("en"));
    let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
    assert_eq!(cli.sub_lang, None);
}

#[test]
fn sub_pick_flag_parses_globally() {
    let cli = Cli::parse_from(["playr", "--sub-pick", "2", "magnet:?xt=urn:btih:x"]);
    assert_eq!(cli.sub_pick, Some(2));
    let cli = Cli::parse_from(["playr", "find", "sintel", "--sub-pick", "2"]);
    assert_eq!(cli.sub_pick, Some(2));
    let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
    assert_eq!(cli.sub_pick, None);
}

#[test]
fn serve_flags_parse_globally_and_on_find() {
    let cli = Cli::parse_from(["playr", "--serve", "magnet:?xt=urn:btih:x"]);
    assert!(cli.serve);
    assert_eq!(cli.target.as_deref(), Some("magnet:?xt=urn:btih:x"));

    let cli = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--pick", "2"]);
    let Some(Command::Find(find)) = cli.command else {
        panic!("expected the find subcommand");
    };
    assert!(find.serve_find);
    assert_eq!(find.pick, Some(2));
    assert!(!cli.serve);

    assert!(Cli::try_parse_from(["playr", "--serve-find", "sintel"]).is_err());
}

#[test]
fn allow_adult_flag_parses_globally() {
    let cli = Cli::parse_from(["playr", "--allow-adult", "find", "sintel"]);
    assert!(cli.allow_adult);
    let cli = Cli::parse_from(["playr", "find", "sintel", "--allow-adult"]);
    assert!(cli.allow_adult);
    let cli = Cli::parse_from(["playr", "find", "sintel"]);
    assert!(!cli.allow_adult);
}

#[test]
fn backup_subcommand_parses_export_and_import() {
    let cli = Cli::parse_from(["playr", "backup", "export", "playr-backup.json"]);
    assert!(cli.target.is_none());
    let Some(Command::Backup(backup)) = cli.command else {
        panic!("expected the backup subcommand");
    };
    let BackupAction::Export(export) = backup.action else {
        panic!("expected the export action");
    };
    assert_eq!(export.path, PathBuf::from("playr-backup.json"));

    let cli = Cli::parse_from(["playr", "backup", "import", "playr-backup.json"]);
    let Some(Command::Backup(backup)) = cli.command else {
        panic!("expected the backup subcommand");
    };
    let BackupAction::Import(import) = backup.action else {
        panic!("expected the import action");
    };
    assert_eq!(import.path, PathBuf::from("playr-backup.json"));
    assert!(!import.force);

    let cli = Cli::parse_from(["playr", "backup", "import", "playr-backup.json", "--force"]);
    let Some(Command::Backup(backup)) = cli.command else {
        panic!("expected the backup subcommand");
    };
    let BackupAction::Import(import) = backup.action else {
        panic!("expected the import action");
    };
    assert!(import.force);

    assert!(Cli::try_parse_from(["playr", "backup"]).is_err());
    assert!(Cli::try_parse_from(["playr", "backup", "export"]).is_err());
    assert!(Cli::try_parse_from(["playr", "backup", "import"]).is_err());
}

#[test]
fn cli_profile_defaults_to_none_when_parsing() {
    let cli = Cli::parse_from(["playr", "https://example.com/a.mp4"]);
    assert_eq!(cli.profile, None);
    let cli = Cli::parse_from(["playr", "find", "sintel"]);
    assert_eq!(cli.profile, None);
}

#[test]
fn find_accepts_playback_flags_after_the_subcommand() {
    let cli = Cli::parse_from(["playr", "find", "sintel", "-q", "720", "--list"]);
    assert_eq!(cli.quality, Height::new(720));
    let Some(Command::Find(find)) = cli.command else {
        panic!("expected the find subcommand");
    };
    assert!(find.list);
}
