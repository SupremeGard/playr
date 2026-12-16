//! Backup export/import of playr state files (CLI v1).
//!
//! Envelope format (version 1):
//!
//! ```json
//! {
//!   "app": "playr",
//!   "version": 1,
//!   "created_at": 1_700_000_000,
//!   "history": { "entries": [], "version": 1 },
//!   "watchlist": [],
//!   "settings": { },
//!   "search_recents": []
//! }
//! ```
//!
//! Sections are parsed JSON values (not raw bytes) so secrets can be
//! stripped and shapes validated before anything is written. A missing
//! state file at export time becomes a `null` section (a partial backup);
//! a `null`/absent section at import time leaves the current file
//! untouched.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tracing::debug;

use crate::error::{Error, Result};

/// File name of the watch-history state file.
pub(crate) const HISTORY_FILE: &str = "history.json";
/// File name of the VISTORA watchlist state file.
pub(crate) const WATCHLIST_FILE: &str = "vistora-watchlist.json";
/// File name of the VISTORA settings state file (holds a plaintext
/// `tmdb_api_key`, stripped from exports by construction).
pub(crate) const SETTINGS_FILE: &str = "vistora-settings.json";
/// File name of the VISTORA search-recents state file.
pub(crate) const SEARCH_RECENTS_FILE: &str = "vistora-search-recents.json";

/// What an export wrote: per-section entry counts (`None` = absent/null
/// section, i.e. the state file was missing or unusable at export time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExportSummary {
    /// Destination backup file.
    pub destination: PathBuf,
    /// History entries included, when the history section is present.
    pub history_entries: Option<usize>,
    /// Watchlist items included, when present.
    pub watchlist_items: Option<usize>,
    /// Settings fields included (after sanitization), when present.
    pub settings_fields: Option<usize>,
    /// Search recents included, when present.
    pub search_recents: Option<usize>,
}

/// What an import restored: per-section entry counts (`None` = the
/// section was absent/null in the backup and the current file was left
/// untouched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportSummary {
    /// History entries restored, when the history section is present.
    pub history_entries: Option<usize>,
    /// Watchlist items restored, when present.
    pub watchlist_items: Option<usize>,
    /// Settings fields restored (after sanitization), when present.
    pub settings_fields: Option<usize>,
    /// Search recents restored, when present.
    pub search_recents: Option<usize>,
}

/// Whether an import may replace existing state files: the semantic
/// replacement for a `force` boolean. [`ImportMode::RefuseExisting`]
/// is the fail-closed default; only an explicit
/// [`ImportMode::Overwrite`] replaces files that already exist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ImportMode {
    /// Refuse when a state file the import would replace exists.
    #[default]
    RefuseExisting,
    /// Replace existing state files (after the GUI confirmation /
    /// `--force` acknowledgement at the boundary).
    Overwrite,
}

/// Envelope `"app"` tag.
const BACKUP_APP: &str = "playr";
/// Envelope format version written and accepted.
const BACKUP_VERSION: u64 = 1;
/// The one settings field stripped from exports (and from imports, as
/// defense in depth): the plaintext TMDB API key.
const SECRET_SETTINGS_KEY: &str = "tmdb_api_key";
/// Profile-PIN credential key (issue #58) stripped the same way, as
/// defense in depth: PIN material belongs only in a profile's
/// `profile.json` — which is not one of the backup envelope's four
/// files — and never in a settings section.
const SECRET_PIN_KEY: &str = "pin_phc";

/// The state directory holding all four state files: the parent of the
/// default history path (the VISTORA services resolve their files the
/// same way, as siblings of `history.json`), falling back to the
/// relative `playr` directory when there is no parent. GUI callers
/// holding a boot-resolved profile use [`default_state_dir_for_profile`]
/// instead (issue #85 S7); this env-based form is the CLI path.
#[must_use]
pub(crate) fn default_state_dir() -> PathBuf {
    crate::history::default_history_path()
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

/// State directory for an explicit profile selection (issue #85 S7):
/// [`default_state_dir`] with the profile given instead of read from
/// `$PLAYR_PROFILE`; `None` (or an invalid slug) = default profile.
/// GUI callers pass the boot-resolved `ProfileContext` slug; the CLI
/// keeps using [`default_state_dir`]. Delegates to
/// `history::state_dir_for_profile`, whose contract already includes
/// the empty-parent → `"playr"` fallback above.
#[must_use]
#[cfg_attr(not(feature = "vistora"), allow(dead_code))]
pub(crate) fn default_state_dir_for_profile(profile: Option<&str>) -> PathBuf {
    crate::history::state_dir_for_profile(profile)
}

/// Build the typed validation/refusal error (exit code 2, see
/// [`Error::BackupInvalid`]).
const fn invalid(detail: String) -> Error {
    Error::BackupInvalid { detail }
}

/// Whether `value` has the history shape the loader accepts: an object
/// with `version` equal to the history format version and an array
/// `entries` (individually malformed entries are the loader's problem,
/// not the backup's).
fn valid_history(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("version").and_then(Value::as_u64) == Some(crate::history::FORMAT_VERSION)
        && object.get("entries").is_some_and(Value::is_array)
}

/// Whether `value` has the watchlist shape the loader accepts: an
/// array at the top level.
fn valid_watchlist(value: &Value) -> bool {
    value.is_array()
}

/// Whether `value` has the settings shape the loader accepts: an
/// object at the top level.
fn valid_settings(value: &Value) -> bool {
    value.is_object()
}

/// Whether `value` has the search-recents shape: an array of strings.
fn valid_recents(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|rows| rows.iter().all(Value::is_string))
}

/// Remove the secret settings field from a settings value, by
/// construction: the key never reaches the serialized backup.
fn sanitize_settings(mut value: Value) -> Value {
    if let Value::Object(object) = &mut value {
        object.remove(SECRET_SETTINGS_KEY);
        object.remove(SECRET_PIN_KEY);
    }
    value
}

/// Read and parse one state file for export.
///
/// A missing file, invalid UTF-8, invalid JSON, or (after the caller's
/// shape check) a wrong shape yields `None` — a `null` section in the
/// backup (a documented partial backup). Any other read error (e.g.
/// permissions) propagates as [`Error::Io`]. Export never quarantines
/// or modifies state files.
fn read_section(path: &Path) -> Result<Option<Value>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str::<Value>(&text).ok()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => Ok(None),
        Err(error) => {
            debug!(path = %path.display(), %error, "backup: state file not readable");
            Err(Error::Io(error))
        }
    }
}

/// One validated section value, or `None` when the section is usable
/// nowhere (missing/corrupt at export, absent/`null` at import).
fn section_value(raw: Option<Value>, valid: fn(&Value) -> bool) -> Option<Value> {
    raw.filter(valid)
}

fn history_count(value: &Value) -> Option<usize> {
    value
        .as_object()
        .and_then(|object| object.get("entries"))
        .and_then(Value::as_array)
        .map(Vec::len)
}

fn array_count(value: &Value) -> Option<usize> {
    value.as_array().map(Vec::len)
}

fn settings_count(value: &Value) -> Option<usize> {
    value.as_object().map(Map::len)
}

/// Serialize a JSON value pretty-printed with a trailing newline
/// (mirroring `history::save`).
fn to_pretty_text(value: &Value) -> Result<String> {
    let text = serde_json::to_string_pretty(value).map_err(|source| {
        Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, source))
    })?;
    Ok(format!("{text}\n"))
}

/// Write `text` to `path` atomically: the parent directory is created
/// when needed (the friendly-export choice), the text goes to a
/// sibling temporary file, then a rename. The temp file is removed on
/// failure. Only `path` itself is replaced — sibling `.bak` quarantine
/// files are never touched.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|source| Error::TempDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }
    // Unique O_EXCL sibling temp (pid+nanos+seq, issue #71 — the same
    // helper every other state writer uses), 0600 at creation because a
    // backup carries private history/settings, renamed over `path`.
    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::OwnerOnly)
        .map_err(Error::Io)
}

/// Unix seconds now, saturating to `0` before the epoch.
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Export the state files in `state_dir` to a backup envelope at
/// `destination`, atomically (sibling temp file + rename). The
/// destination's parent directory is created when needed. The
/// `tmdb_api_key` field is removed from the settings section.
///
/// # Errors
///
/// [`crate::Error::Io`] when a state file cannot be read (other than
/// being missing, which yields a `null` section) or the backup cannot
/// be written.
pub(crate) fn export_backup(state_dir: &Path, destination: &Path) -> Result<ExportSummary> {
    let history = section_value(read_section(&state_dir.join(HISTORY_FILE))?, valid_history);
    let watchlist = section_value(
        read_section(&state_dir.join(WATCHLIST_FILE))?,
        valid_watchlist,
    );
    let settings = section_value(
        read_section(&state_dir.join(SETTINGS_FILE))?,
        valid_settings,
    )
    .map(sanitize_settings);
    let search_recents = section_value(
        read_section(&state_dir.join(SEARCH_RECENTS_FILE))?,
        valid_recents,
    );

    let summary = ExportSummary {
        destination: destination.to_path_buf(),
        history_entries: history.as_ref().and_then(history_count),
        watchlist_items: watchlist.as_ref().and_then(array_count),
        settings_fields: settings.as_ref().and_then(settings_count),
        search_recents: search_recents.as_ref().and_then(array_count),
    };

    let mut envelope = Map::new();
    envelope.insert("app".to_string(), Value::String(BACKUP_APP.to_string()));
    envelope.insert("version".to_string(), Value::from(BACKUP_VERSION));
    envelope.insert("created_at".to_string(), Value::from(now_secs()));
    envelope.insert("history".to_string(), history.unwrap_or(Value::Null));
    envelope.insert("watchlist".to_string(), watchlist.unwrap_or(Value::Null));
    envelope.insert("settings".to_string(), settings.unwrap_or(Value::Null));
    envelope.insert(
        "search_recents".to_string(),
        search_recents.unwrap_or(Value::Null),
    );

    let text = to_pretty_text(&Value::Object(envelope))?;
    write_atomic(destination, &text)?;
    Ok(summary)
}

/// Import the backup envelope at `source` into `state_dir`.
///
/// The envelope (app tag, version, and every present section's shape)
/// is validated before anything is touched. With
/// [`ImportMode::RefuseExisting`], the import refuses when any state
/// file it would replace already exists. With
/// [`ImportMode::Overwrite`], each present section replaces its state file
/// atomically; absent/`null` sections leave the current file untouched,
/// and `.bak` quarantine files are never touched.
///
/// # Errors
///
/// [`crate::Error::BackupInvalid`] for a corrupt/invalid envelope or a
/// refused no-force overwrite; [`crate::Error::Io`] for read/write
/// failures.
pub(crate) fn import_backup(
    state_dir: &Path,
    source: &Path,
    mode: ImportMode,
) -> Result<ImportSummary> {
    let text = fs::read_to_string(source).map_err(Error::Io)?;
    let envelope: Value = serde_json::from_str(&text).map_err(|source_error| {
        invalid(format!("cannot parse {}: {source_error}", source.display()))
    })?;
    let sections = validated_sections(&envelope)?;

    // Destructive-replace guard, checked before anything is written:
    // under RefuseExisting, refuse when any state file this import
    // would replace already exists.
    if matches!(mode, ImportMode::RefuseExisting) {
        for (file, present) in section_files(&sections) {
            if present && state_dir.join(file).exists() {
                return Err(invalid(format!(
                    "{file} already exists in {}; refusing to overwrite it (pass --force to replace existing state files)",
                    state_dir.display()
                )));
            }
        }
    }

    // Issue #74: importing into a named-profile state dir must not
    // follow a symlinked `profiles/<slug>` either — same containment
    // `history::save` applies. Checked before anything is written.
    crate::history::ensure_profile_containment(&state_dir.join(HISTORY_FILE)).map_err(
        |message| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                message,
            ))
        },
    )?;

    let mut summary = ImportSummary {
        history_entries: None,
        watchlist_items: None,
        settings_fields: None,
        search_recents: None,
    };
    if let Some(value) = &sections.history {
        write_atomic(&state_dir.join(HISTORY_FILE), &to_pretty_text(value)?)?;
        summary.history_entries = history_count(value);
    }
    if let Some(value) = &sections.watchlist {
        write_atomic(&state_dir.join(WATCHLIST_FILE), &to_pretty_text(value)?)?;
        summary.watchlist_items = array_count(value);
    }
    if let Some(value) = &sections.settings {
        write_atomic(&state_dir.join(SETTINGS_FILE), &to_pretty_text(value)?)?;
        summary.settings_fields = settings_count(value);
    }
    if let Some(value) = &sections.search_recents {
        write_atomic(
            &state_dir.join(SEARCH_RECENTS_FILE),
            &to_pretty_text(value)?,
        )?;
        summary.search_recents = array_count(value);
    }
    Ok(summary)
}

/// The four validated sections of a backup envelope (`None` = absent
/// or `null`, i.e. leave the current file untouched).
#[derive(Debug)]
struct Sections {
    history: Option<Value>,
    watchlist: Option<Value>,
    settings: Option<Value>,
    search_recents: Option<Value>,
}

const fn section_files(sections: &Sections) -> [(&'static str, bool); 4] {
    [
        (HISTORY_FILE, sections.history.is_some()),
        (WATCHLIST_FILE, sections.watchlist.is_some()),
        (SETTINGS_FILE, sections.settings.is_some()),
        (SEARCH_RECENTS_FILE, sections.search_recents.is_some()),
    ]
}

/// Validate an envelope before anything is touched: it must be an
/// object tagged `"app": "playr"` at a supported version, and every
/// present (non-`null`) section must have the shape its loader
/// accepts. Settings are sanitized again on the way in, so a
/// hand-made backup cannot smuggle a `tmdb_api_key` past export.
fn validated_sections(envelope: &Value) -> Result<Sections> {
    let Some(object) = envelope.as_object() else {
        return Err(invalid("top level is not a JSON object".to_string()));
    };
    match object.get("app").and_then(Value::as_str) {
        Some(app) if app == BACKUP_APP => {}
        Some(app) => {
            return Err(invalid(format!(
                "expected a playr backup, found app \"{app}\""
            )));
        }
        None => {
            return Err(invalid(
                "missing \"app\" tag (expected \"playr\")".to_string(),
            ));
        }
    }
    match object.get("version").and_then(Value::as_u64) {
        Some(version) if version == BACKUP_VERSION => {}
        Some(version) => {
            return Err(invalid(format!(
                "backup version {version} is not supported (expected {BACKUP_VERSION})"
            )));
        }
        None => {
            return Err(invalid(format!(
                "missing or non-integer \"version\" (expected {BACKUP_VERSION}, got {})",
                object
                    .get("version")
                    .map_or_else(|| "<absent>".to_string(), std::string::ToString::to_string)
            )));
        }
    }
    if let Some(created_at) = object.get("created_at") {
        if created_at.as_u64().is_none() {
            return Err(invalid(format!(
                "\"created_at\" must be a Unix timestamp, got {created_at}"
            )));
        }
    }
    Ok(Sections {
        history: present_section(object, "history", valid_history)?,
        watchlist: present_section(object, "watchlist", valid_watchlist)?,
        settings: present_section(object, "settings", valid_settings)?.map(sanitize_settings),
        search_recents: present_section(object, "search_recents", valid_recents)?,
    })
}

/// One envelope section: absent or `null` is `Ok(None)`; a present
/// value must pass its shape check.
fn present_section(
    object: &Map<String, Value>,
    key: &str,
    valid: fn(&Value) -> bool,
) -> Result<Option<Value>> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) if valid(value) => Ok(Some(value.clone())),
        Some(value) => Err(invalid(format!(
            "\"{key}\" section has the wrong shape: {value}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::{json, Value};

    use super::*;
    use crate::error::Error;

    const SECRET: &str = "super-secret-tmdb-key-value";

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, text).expect("write state file");
        path
    }

    fn read(dir: &Path, name: &str) -> String {
        fs::read_to_string(dir.join(name)).expect("read state file")
    }

    fn read_json(dir: &Path, name: &str) -> Value {
        serde_json::from_str(&read(dir, name)).expect("state file is JSON")
    }

    /// Write a full set of valid state files; returns the settings
    /// section *before* sanitization.
    fn seed_state(dir: &Path) -> Value {
        write(
            dir,
            HISTORY_FILE,
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":200}]}"#,
        );
        write(
            dir,
            WATCHLIST_FILE,
            r#"[{"id":"a","title":"Sintel","kind_label":"movie"},{"id":"b","title":"Dark","kind_label":"series"}]"#,
        );
        let settings = json!({
            "theme": "dark",
            "tmdb_api_key": SECRET,
        });
        write(dir, SETTINGS_FILE, &settings.to_string());
        write(dir, SEARCH_RECENTS_FILE, r#"["sintel","dark"]"#);
        settings
    }

    #[test]
    fn default_state_dir_for_profile_matches_env_default_and_named_suffix() {
        // Issue #85 S7: the explicit-profile twin must reproduce the
        // env-based default exactly for the env-selected profile (in
        // the usual test env, where `$PLAYR_PROFILE` is unset, that is
        // `default_state_dir_for_profile(None) == default_state_dir()`)
        // and nest a named profile under `profiles/<slug>`. The
        // suffix/file-name asserts keep this independent of the
        // ambient `$XDG_STATE_HOME`/`$HOME`, and parameterizing by the
        // env profile keeps it independent of an exported
        // `$PLAYR_PROFILE` in the test process.
        let env_profile = crate::history::env_profile();
        assert_eq!(
            default_state_dir_for_profile(env_profile.as_deref()),
            default_state_dir(),
            "explicit twin for env profile {env_profile:?} must equal default_state_dir()"
        );
        let default_profile = default_state_dir_for_profile(None);
        assert_eq!(
            default_profile.file_name().and_then(|name| name.to_str()),
            Some("playr"),
            "default profile state dir must end in playr: {default_profile:?}"
        );
        let named = default_state_dir_for_profile(Some("alice"));
        assert!(
            named.ends_with(Path::new("profiles").join("alice")),
            "named profile state dir must end in profiles/alice: {named:?}"
        );
        assert_eq!(
            named.file_name().and_then(|name| name.to_str()),
            Some("alice"),
            "named profile state dir file name: {named:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn export_does_not_follow_symlink_at_the_old_predictable_temp_name() {
        // Issue #71: the export temp used to be `{file}.{pid}.tmp`,
        // predictable enough to pre-plant a symlink. The shared
        // O_EXCL helper must never write through it.
        let src = tempfile::tempdir().expect("tempdir");
        let dst = tempfile::tempdir().expect("tempdir");
        seed_state(src.path());
        let victim = write(dst.path(), "victim.txt", "untouched");
        let destination = dst.path().join("backup.json");
        let old_temp = dst
            .path()
            .join(format!("backup.json.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &old_temp).expect("plant symlink");
        export_backup(src.path(), &destination).expect("export succeeds");
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "untouched",
            "export must not write through the planted symlink"
        );
        assert!(destination.exists(), "backup landed at the destination");
    }

    #[test]
    fn export_sanitizes_settings_and_import_roundtrips() {
        let src = tempfile::tempdir().expect("tempdir");
        let dst = tempfile::tempdir().expect("tempdir");
        let settings_before = seed_state(src.path());

        // Nested destination: the parent is created on export.
        let backup_path = src.path().join("nested").join("backup.json");
        let summary = export_backup(src.path(), &backup_path).expect("export");
        assert_eq!(summary.history_entries, Some(2));
        assert_eq!(summary.watchlist_items, Some(2));
        assert_eq!(summary.settings_fields, Some(1));
        assert_eq!(summary.search_recents, Some(2));

        let exported = fs::read_to_string(&backup_path).expect("read backup");
        assert!(!exported.contains(SECRET), "secret leaked: {exported}");
        assert!(!exported.contains("tmdb_api_key"), "{exported}");
        let envelope: Value = serde_json::from_str(&exported).expect("envelope parses");
        assert_eq!(envelope["app"], json!("playr"));
        assert_eq!(envelope["version"], json!(1));
        assert!(envelope["created_at"].as_u64().is_some(), "{envelope}");

        let summary =
            import_backup(dst.path(), &backup_path, ImportMode::RefuseExisting).expect("import");
        assert_eq!(summary.history_entries, Some(2));
        assert_eq!(summary.watchlist_items, Some(2));
        assert_eq!(summary.settings_fields, Some(1));
        assert_eq!(summary.search_recents, Some(2));

        assert_eq!(
            read_json(dst.path(), HISTORY_FILE),
            read_json(src.path(), HISTORY_FILE)
        );
        assert_eq!(
            read_json(dst.path(), WATCHLIST_FILE),
            read_json(src.path(), WATCHLIST_FILE)
        );
        assert_eq!(
            read_json(dst.path(), SEARCH_RECENTS_FILE),
            read_json(src.path(), SEARCH_RECENTS_FILE)
        );
        let mut expected_settings = settings_before;
        expected_settings
            .as_object_mut()
            .expect("settings object")
            .remove("tmdb_api_key");
        assert_eq!(read_json(dst.path(), SETTINGS_FILE), expected_settings);
    }

    #[test]
    fn playback_facts_ride_along_inside_history_entries() {
        // Issue #53: the additive history fields need no envelope
        // change — they are part of the history section value and
        // survive export/import verbatim, secrets still stripped.
        let src = tempfile::tempdir().expect("tempdir");
        let dst = tempfile::tempdir().expect("tempdir");
        write(
            src.path(),
            HISTORY_FILE,
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100,"duration_secs":5400,"completed":true,"watched_secs":5300,"play_count":3}]}"#,
        );
        write(
            src.path(),
            SETTINGS_FILE,
            &json!({ "theme": "dark", "tmdb_api_key": SECRET }).to_string(),
        );
        let backup_path = src.path().join("backup.json");
        export_backup(src.path(), &backup_path).expect("export");
        let exported = fs::read_to_string(&backup_path).expect("read backup");
        assert!(!exported.contains(SECRET), "secret leaked: {exported}");
        assert!(exported.contains("\"duration_secs\": 5400"), "{exported}");
        assert!(exported.contains("\"play_count\": 3"), "{exported}");

        import_backup(dst.path(), &backup_path, ImportMode::RefuseExisting).expect("import");
        assert_eq!(
            read_json(dst.path(), HISTORY_FILE),
            read_json(src.path(), HISTORY_FILE)
        );
        let entry = &read_json(dst.path(), HISTORY_FILE)["entries"][0];
        assert_eq!(entry["completed"], json!(true));
        assert_eq!(entry["watched_secs"], json!(5300));
    }

    #[test]
    fn exported_bytes_contain_no_tmdb_key_value() {
        let src = tempfile::tempdir().expect("tempdir");
        write(
            src.path(),
            SETTINGS_FILE,
            &json!({ "tmdb_api_key": SECRET, "volume": 5 }).to_string(),
        );
        let dest = src.path().join("backup.json");
        export_backup(src.path(), &dest).expect("export");
        let exported = fs::read_to_string(&dest).expect("read backup");
        assert!(!exported.contains(SECRET));
        assert!(!exported.contains("tmdb_api_key"));
        let envelope: Value = serde_json::from_str(&exported).expect("parses");
        assert_eq!(envelope["settings"], json!({ "volume": 5 }));
        // Other sections are missing files: documented null sections.
        assert_eq!(envelope["history"], Value::Null);
        assert_eq!(envelope["watchlist"], Value::Null);
        assert_eq!(envelope["search_recents"], Value::Null);
    }

    #[test]
    fn corrupt_backup_is_refused_and_state_is_untouched() {
        let dst = tempfile::tempdir().expect("tempdir");
        write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
        let backup = write(dst.path(), "backup.json", "{not json");
        let error =
            import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err("must refuse");
        assert!(matches!(error, Error::BackupInvalid { .. }), "{error:?}");
        assert!(error.is_usage(), "{error:?}");
        assert_eq!(
            read(dst.path(), HISTORY_FILE),
            r#"{"version":1,"entries":[]}"#
        );
        assert!(!dst.path().join(WATCHLIST_FILE).exists());
        assert!(!dst.path().join(SETTINGS_FILE).exists());
        assert!(!dst.path().join(SEARCH_RECENTS_FILE).exists());
    }

    #[test]
    fn wrong_app_or_version_is_refused_and_nothing_is_written() {
        for (label, envelope) in [
            (
                "wrong app",
                json!({ "app": "other", "version": 1, "history": { "version": 1, "entries": [] } }),
            ),
            (
                "version 2",
                json!({ "app": "playr", "version": 2, "history": { "version": 1, "entries": [] } }),
            ),
            (
                "missing app",
                json!({ "version": 1, "history": { "version": 1, "entries": [] } }),
            ),
        ] {
            let dst = tempfile::tempdir().expect("tempdir");
            let backup = write(dst.path(), "backup.json", &envelope.to_string());
            let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err(label);
            assert!(
                matches!(error, Error::BackupInvalid { .. }),
                "{label}: {error:?}"
            );
            assert!(!dst.path().join(HISTORY_FILE).exists(), "{label}");
        }
    }

    #[test]
    fn invalid_section_shapes_are_refused_before_any_write() {
        let bad_sections: [(&str, Value); 4] = [
            (
                "history entries not an array",
                json!({ "app": "playr", "version": 1, "history": { "version": 1, "entries": {} } }),
            ),
            (
                "history wrong version",
                json!({ "app": "playr", "version": 1, "history": { "version": 2, "entries": [] } }),
            ),
            (
                "watchlist not an array",
                json!({ "app": "playr", "version": 1, "watchlist": {} }),
            ),
            (
                "recents not strings",
                json!({ "app": "playr", "version": 1, "search_recents": [1, 2] }),
            ),
        ];
        for (label, envelope) in bad_sections {
            let dst = tempfile::tempdir().expect("tempdir");
            let backup = write(dst.path(), "backup.json", &envelope.to_string());
            let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err(label);
            assert!(
                matches!(error, Error::BackupInvalid { .. }),
                "{label}: {error:?}"
            );
            for name in [
                HISTORY_FILE,
                WATCHLIST_FILE,
                SETTINGS_FILE,
                SEARCH_RECENTS_FILE,
            ] {
                assert!(!dst.path().join(name).exists(), "{label}: {name} written");
            }
        }
        // Settings must be an object, too.
        let dst = tempfile::tempdir().expect("tempdir");
        let backup = write(
            dst.path(),
            "backup.json",
            &json!({ "app": "playr", "version": 1, "settings": [] }).to_string(),
        );
        let error =
            import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err("settings shape");
        assert!(matches!(error, Error::BackupInvalid { .. }), "{error:?}");
        assert!(!dst.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn partial_backup_leaves_absent_sections_untouched() {
        let dst = tempfile::tempdir().expect("tempdir");
        let watchlist_before = r#"[{"id":"keep","title":"Keep Me"}]"#;
        write(dst.path(), WATCHLIST_FILE, watchlist_before);
        write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
        let backup_text = json!({
            "app": "playr",
            "version": 1,
            "created_at": 1_700_000_000,
            "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
            "watchlist": null,
            "settings": null,
            "search_recents": null,
        })
        .to_string();
        let backup = write(dst.path(), "backup.json", &backup_text);
        let summary = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect("import");
        assert_eq!(summary.history_entries, Some(1));
        assert_eq!(summary.watchlist_items, None);
        assert_eq!(summary.settings_fields, None);
        assert_eq!(summary.search_recents, None);
        assert_eq!(read(dst.path(), WATCHLIST_FILE), watchlist_before);
        assert_eq!(
            read_json(dst.path(), HISTORY_FILE)["entries"][0]["title"],
            json!("Sintel")
        );
        assert!(!dst.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn no_force_refuses_when_a_target_file_exists() {
        let dst = tempfile::tempdir().expect("tempdir");
        let before = r#"{"version":1,"entries":[]}"#;
        write(dst.path(), HISTORY_FILE, before);
        let backup_text = json!({
            "app": "playr", "version": 1,
            "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
        })
        .to_string();
        let backup = write(dst.path(), "backup.json", &backup_text);
        let error = import_backup(dst.path(), &backup, ImportMode::RefuseExisting)
            .expect_err("must refuse");
        assert!(matches!(error, Error::BackupInvalid { .. }), "{error:?}");
        assert_eq!(read(dst.path(), HISTORY_FILE), before);
    }

    #[cfg(unix)]
    #[test]
    fn import_refuses_a_symlinked_profile_state_dir() {
        // Issue #74: importing into `profiles/<slug>` follows the
        // same containment rule as `history::save`.
        let root = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let profiles = root.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
            .expect("plant profile symlink");
        let state_dir = profiles.join("alice");
        let backup = write(
            root.path(),
            "backup.json",
            &json!({
                "app": "playr", "version": 1,
                "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
            })
            .to_string(),
        );
        let error = import_backup(&state_dir, &backup, ImportMode::Overwrite)
            .expect_err("symlinked profile state dir must be refused");
        assert!(matches!(error, Error::Io(_)), "unexpected error: {error:?}");
        assert!(
            !outside.path().join(HISTORY_FILE).exists(),
            "nothing may be written through the symlink"
        );
    }

    #[test]
    fn import_never_touches_bak_quarantine_files() {
        let dst = tempfile::tempdir().expect("tempdir");
        let bak_name = "history.json.corrupt-123.bak";
        write(dst.path(), bak_name, "quarantined junk");
        write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
        let backup = write(
            dst.path(),
            "backup.json",
            &json!({
                "app": "playr", "version": 1,
                "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
            })
            .to_string(),
        );
        import_backup(dst.path(), &backup, ImportMode::Overwrite).expect("import");
        assert_eq!(read(dst.path(), bak_name), "quarantined junk");
        assert_eq!(
            read_json(dst.path(), HISTORY_FILE)["entries"][0]["title"],
            json!("Sintel")
        );
    }

    #[test]
    fn export_strips_pin_material_from_settings_and_profile_json() {
        // Issue #58: PIN material must never ride a backup. It lives in
        // `profile.json`, which is not one of the envelope's four files
        // (proven here with a sibling `profile.json` in the state dir),
        // and a smuggled `pin_phc` key in the settings section is
        // stripped alongside `tmdb_api_key` as defense in depth.
        let src = tempfile::tempdir().expect("tempdir");
        let fake_phc = "$argon2id$v=19$m=19456,t=2,p=1$FAKESALTFAKE$FAKEHASHFAKE";
        write(
            src.path(),
            SETTINGS_FILE,
            &json!({
                "theme": "dark",
                "tmdb_api_key": SECRET,
                "pin_phc": fake_phc,
            })
            .to_string(),
        );
        write(
            src.path(),
            "profile.json",
            &json!({
                "display_name": "Alice",
                "avatar": "orbit",
                "created_at": 1,
                "pin_phc": fake_phc,
            })
            .to_string(),
        );
        let dest = src.path().join("backup.json");
        export_backup(src.path(), &dest).expect("export");
        let exported = fs::read_to_string(&dest).expect("read backup");
        assert!(!exported.contains(fake_phc), "PIN hash leaked: {exported}");
        assert!(
            !exported.contains("pin_phc"),
            "pin_phc key leaked: {exported}"
        );
        assert!(!exported.contains(SECRET), "secret leaked: {exported}");
        let envelope: Value = serde_json::from_str(&exported).expect("parses");
        assert_eq!(envelope["settings"], json!({ "theme": "dark" }));

        // Defensively on the way in too: a hand-made backup cannot
        // smuggle a `pin_phc` settings key onto disk.
        let import_dir = tempfile::tempdir().expect("tempdir");
        let smuggled = write(
            import_dir.path(),
            "smuggled.json",
            &json!({
                "app": "playr",
                "version": 1,
                "settings": { "theme": "dark", "pin_phc": fake_phc },
            })
            .to_string(),
        );
        import_backup(import_dir.path(), &smuggled, ImportMode::RefuseExisting).expect("import");
        let imported =
            fs::read_to_string(import_dir.path().join(SETTINGS_FILE)).expect("read settings");
        assert!(
            !imported.contains(fake_phc),
            "PIN hash smuggled through import: {imported}"
        );
        assert!(!imported.contains("pin_phc"), "{imported}");
    }

    #[test]
    fn empty_state_exports_all_null_sections() {
        let src = tempfile::tempdir().expect("tempdir");
        let dest = src.path().join("backup.json");
        let summary = export_backup(src.path(), &dest).expect("export");
        assert_eq!(summary.history_entries, None);
        assert_eq!(summary.watchlist_items, None);
        assert_eq!(summary.settings_fields, None);
        assert_eq!(summary.search_recents, None);
        let envelope: Value =
            serde_json::from_str(&fs::read_to_string(&dest).expect("read")).expect("parses");
        for section in ["history", "watchlist", "settings", "search_recents"] {
            assert_eq!(envelope[section], Value::Null, "{section}");
        }
    }
}
