use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tracing::debug;

use crate::error::{Error, Result};

pub(crate) const HISTORY_FILE: &str = "history.json";
pub(crate) const WATCHLIST_FILE: &str = "vistora-watchlist.json";
pub(crate) const SETTINGS_FILE: &str = "vistora-settings.json";
pub(crate) const SEARCH_RECENTS_FILE: &str = "vistora-search-recents.json";
pub(crate) const COLLECTIONS_FILE: &str = "vistora-collections.json";
pub(crate) const RATINGS_FILE: &str = "vistora-ratings.json";
pub(crate) const COMMAND_RECENTS_FILE: &str = "vistora-command-recents.json";
pub(crate) const PROFILE_FILE: &str = "profile.json";

/// Summary of a backup export.
///
/// `destination` is the path written; the remaining fields count each section
/// that was present in the backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    /// Backup file that was written.
    pub destination: PathBuf,
    /// Number of exported history entries, or `None` when absent.
    pub history_entries: Option<usize>,
    /// Number of exported watchlist items, or `None` when absent.
    pub watchlist_items: Option<usize>,
    /// Number of exported settings fields, or `None` when absent.
    pub settings_fields: Option<usize>,
    /// Number of exported search recents, or `None` when absent.
    pub search_recents: Option<usize>,
    /// Number of exported collections, or `None` when absent.
    pub collections: Option<usize>,
    /// Number of exported ratings, or `None` when absent.
    pub ratings: Option<usize>,
    /// Number of exported command recents, or `None` when absent.
    pub command_recents: Option<usize>,
    /// Number of exported profile metadata fields, or `None` when absent.
    pub profile_fields: Option<usize>,
}

/// Summary of a backup import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSummary {
    /// Number of imported history entries, or `None` when absent.
    pub history_entries: Option<usize>,
    /// Number of imported watchlist items, or `None` when absent.
    pub watchlist_items: Option<usize>,
    /// Number of imported settings fields, or `None` when absent.
    pub settings_fields: Option<usize>,
    /// Number of imported search recents, or `None` when absent.
    pub search_recents: Option<usize>,
    /// Number of imported collections, or `None` when absent.
    pub collections: Option<usize>,
    /// Number of imported ratings, or `None` when absent.
    pub ratings: Option<usize>,
    /// Number of imported command recents, or `None` when absent.
    pub command_recents: Option<usize>,
    /// Number of imported profile metadata fields, or `None` when absent.
    pub profile_fields: Option<usize>,
}

/// How a backup import handles existing state files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportMode {
    /// Refuse to overwrite existing state files.
    #[default]
    RefuseExisting,
    /// Replace existing state files.
    Overwrite,
}

const BACKUP_APP: &str = "playr";
const BACKUP_VERSION: u64 = 2;
const MIN_BACKUP_VERSION: u64 = 1;
const SECRET_SETTINGS_KEYS: [&str; 2] = ["tmdb_api_key", "opensubtitles_api_key"];
const SECRET_PIN_KEY: &str = "pin_phc";
const PROFILE_SAFE_KEYS: [&str; 3] = ["display_name", "avatar", "created_at"];

#[must_use]
pub(crate) fn default_state_dir() -> PathBuf {
    crate::history::default_history_path()
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

const fn invalid(detail: String) -> Error {
    Error::BackupInvalid { detail }
}

fn valid_history(value: &Value) -> bool {
    crate::history::has_supported_shape(value)
}

fn valid_array(value: &Value) -> bool {
    value.is_array()
}

fn valid_object(value: &Value) -> bool {
    value.is_object()
}

fn valid_recents(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|rows| rows.iter().all(Value::is_string))
}

fn sanitize_settings(mut value: Value) -> Value {
    if let Value::Object(object) = &mut value {
        for key in SECRET_SETTINGS_KEYS {
            object.remove(key);
        }
        object.remove(SECRET_PIN_KEY);
    }
    value
}

fn sanitize_profile_object(value: Value) -> Option<Map<String, Value>> {
    let Value::Object(object) = value else {
        return None;
    };
    Some(
        object
            .into_iter()
            .filter(|(key, _)| PROFILE_SAFE_KEYS.contains(&key.as_str()))
            .collect(),
    )
}

fn ensure_state_dir_containment(state_dir: &Path) -> Result<()> {
    crate::history::ensure_profile_containment(&state_dir.join(HISTORY_FILE)).map_err(|message| {
        Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ))
    })
}

fn symlink_read_error(path: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        format!("refusing to read symlinked state file {}", path.display()),
    )
}

#[cfg(unix)]
fn read_state_file(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut options = fs::OpenOptions::new();
    options.read(true).custom_flags(libc::O_NOFOLLOW);
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => {
            return Err(symlink_read_error(path));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    match file.read_to_string(&mut text) {
        Ok(_) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn read_state_file(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read as _;

    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(symlink_read_error(path));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    match file.read_to_string(&mut text) {
        Ok(_) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_section(path: &Path) -> Result<Option<Value>> {
    match read_state_file(path) {
        Ok(Some(text)) => Ok(serde_json::from_str::<Value>(&text).ok()),
        Ok(None) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
            ) =>
        {
            Ok(None)
        }
        Err(error) => {
            debug!(path = %path.display(), %error, "backup: state file not readable");
            Err(Error::Io(error))
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    History,
    Watchlist,
    Settings,
    SearchRecents,
    Collections,
    Ratings,
    CommandRecents,
    Profile,
}

impl Section {
    const fn index(self) -> usize {
        self as usize
    }
}

const SECTION_COUNT: usize = 8;

#[derive(Clone, Copy)]
enum Sanitizer {
    None,
    Settings,
    Profile,
}

struct SectionSpec {
    section: Section,
    key: &'static str,
    file: &'static str,
    validator: fn(&Value) -> bool,
    sanitizer: Sanitizer,
    omit_empty_object: bool,
    count: fn(&Value) -> Option<usize>,
}

impl SectionSpec {
    fn sanitize(&self, value: Value) -> Option<Value> {
        match self.sanitizer {
            Sanitizer::None => Some(value),
            Sanitizer::Settings => Some(sanitize_settings(value)),
            Sanitizer::Profile => sanitize_profile_object(value).map(Value::Object),
        }
    }
}

const SECTION_SPECS: [SectionSpec; SECTION_COUNT] = [
    SectionSpec {
        section: Section::History,
        key: "history",
        file: HISTORY_FILE,
        validator: valid_history,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: history_count,
    },
    SectionSpec {
        section: Section::Watchlist,
        key: "watchlist",
        file: WATCHLIST_FILE,
        validator: valid_array,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: array_count,
    },
    SectionSpec {
        section: Section::Settings,
        key: "settings",
        file: SETTINGS_FILE,
        validator: valid_object,
        sanitizer: Sanitizer::Settings,
        omit_empty_object: false,
        count: settings_count,
    },
    SectionSpec {
        section: Section::SearchRecents,
        key: "search_recents",
        file: SEARCH_RECENTS_FILE,
        validator: valid_recents,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: array_count,
    },
    SectionSpec {
        section: Section::Collections,
        key: "collections",
        file: COLLECTIONS_FILE,
        validator: valid_array,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: array_count,
    },
    SectionSpec {
        section: Section::Ratings,
        key: "ratings",
        file: RATINGS_FILE,
        validator: valid_array,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: array_count,
    },
    SectionSpec {
        section: Section::CommandRecents,
        key: "command_recents",
        file: COMMAND_RECENTS_FILE,
        validator: valid_recents,
        sanitizer: Sanitizer::None,
        omit_empty_object: false,
        count: array_count,
    },
    SectionSpec {
        section: Section::Profile,
        key: "profile",
        file: PROFILE_FILE,
        validator: valid_object,
        sanitizer: Sanitizer::Profile,
        omit_empty_object: true,
        count: settings_count,
    },
];

fn to_pretty_text(value: &Value) -> Result<String> {
    let text = serde_json::to_string_pretty(value).map_err(|source| {
        Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, source))
    })?;
    Ok(format!("{text}\n"))
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| Error::Directory {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::OwnerOnly)
        .map_err(Error::Io)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn export_section(state_dir: &Path, spec: &SectionSpec) -> Result<Option<Value>> {
    let raw = read_section(&state_dir.join(spec.file))?;
    Ok(raw
        .filter(spec.validator)
        .and_then(|value| spec.sanitize(value))
        .filter(|value| !spec.omit_empty_object || !value.as_object().is_some_and(Map::is_empty)))
}

/// Write a backup of the profile state files under `state_dir` to `destination`.
///
/// # Errors
///
/// Returns an [`Error`] when a state file is symlinked or another read
/// failure occurs, or when the backup cannot be serialized or written.
/// Missing, invalid-UTF-8, malformed-JSON, and unsupported-shape sections
/// are omitted and written as `null`.
pub fn export_backup(state_dir: &Path, destination: &Path) -> Result<ExportSummary> {
    ensure_state_dir_containment(state_dir)?;
    let mut sections = Sections::empty();
    for spec in &SECTION_SPECS {
        sections.set(spec.section, export_section(state_dir, spec)?);
    }

    let [
        history_entries,
        watchlist_items,
        settings_fields,
        search_recents,
        collections,
        ratings,
        command_recents,
        profile_fields,
    ] = sections.counts();
    let summary = ExportSummary {
        destination: destination.to_path_buf(),
        history_entries,
        watchlist_items,
        settings_fields,
        search_recents,
        collections,
        ratings,
        command_recents,
        profile_fields,
    };

    let mut envelope = Map::new();
    envelope.insert("app".to_string(), Value::String(BACKUP_APP.to_string()));
    envelope.insert("version".to_string(), Value::from(BACKUP_VERSION));
    envelope.insert("created_at".to_string(), Value::from(now_secs()));
    for spec in &SECTION_SPECS {
        envelope.insert(
            spec.key.to_string(),
            sections.take(spec.section).unwrap_or(Value::Null),
        );
    }

    let text = to_pretty_text(&Value::Object(envelope))?;
    write_atomic(destination, &text)?;
    Ok(summary)
}

/// Restore state files under `state_dir` from the backup at `source`.
///
/// # Errors
///
/// Returns an [`Error`] when the backup is invalid, reading it fails, or
/// a state file cannot be written.
pub fn import_backup(state_dir: &Path, source: &Path, mode: ImportMode) -> Result<ImportSummary> {
    let text = fs::read_to_string(source).map_err(Error::Io)?;
    let envelope: Value = serde_json::from_str(&text).map_err(|source_error| {
        invalid(format!("cannot parse {}: {source_error}", source.display()))
    })?;
    let sections = validated_sections(&envelope)?;

    if matches!(mode, ImportMode::RefuseExisting) {
        refuse_existing_targets(state_dir, &sections)?;
    }

    ensure_state_dir_containment(state_dir)?;

    let profile_to_write = sections
        .get(Section::Profile)
        .map(|value| prepare_profile_import(state_dir, value))
        .transpose()?;
    write_imported_sections(state_dir, &sections, profile_to_write.as_ref())
}

fn refuse_existing_targets(state_dir: &Path, sections: &Sections) -> Result<()> {
    for spec in &SECTION_SPECS {
        if sections.get(spec.section).is_some() && state_dir.join(spec.file).exists() {
            let file = spec.file;
            return Err(invalid(format!(
                "{file} already exists in {}; refusing to overwrite it (pass --force to replace existing state files)",
                state_dir.display()
            )));
        }
    }
    Ok(())
}

fn prepare_profile_import(state_dir: &Path, sanitized: &Value) -> Result<Value> {
    let mut fields = sanitized.as_object().cloned().unwrap_or_default();
    let path = state_dir.join(PROFILE_FILE);
    match read_state_file(&path) {
        Ok(Some(text)) => {
            let existing: Value = serde_json::from_str(&text).map_err(|error| {
                invalid(format!("cannot parse existing {}: {error}", path.display()))
            })?;
            let Some(object) = existing.as_object() else {
                return Err(invalid(format!(
                    "existing {} is not a JSON object",
                    path.display()
                )));
            };
            if let Some(pin) = object.get(SECRET_PIN_KEY) {
                fields.insert(SECRET_PIN_KEY.to_string(), pin.clone());
            }
        }
        Ok(None) => {}
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(Error::Io(error));
        }
        Err(error) => {
            return Err(invalid(format!(
                "cannot read existing {}: {error}",
                path.display()
            )));
        }
    }
    Ok(Value::Object(fields))
}

fn write_imported_sections(
    state_dir: &Path,
    sections: &Sections,
    profile_to_write: Option<&Value>,
) -> Result<ImportSummary> {
    for spec in &SECTION_SPECS {
        let value = if spec.section == Section::Profile {
            profile_to_write
        } else {
            sections.get(spec.section)
        };
        if let Some(value) = value {
            write_atomic(&state_dir.join(spec.file), &to_pretty_text(value)?)?;
        }
    }
    let [
        history_entries,
        watchlist_items,
        settings_fields,
        search_recents,
        collections,
        ratings,
        command_recents,
        profile_fields,
    ] = sections.counts();
    Ok(ImportSummary {
        history_entries,
        watchlist_items,
        settings_fields,
        search_recents,
        collections,
        ratings,
        command_recents,
        profile_fields,
    })
}

#[derive(Debug)]
struct Sections {
    values: [Option<Value>; SECTION_COUNT],
}

impl Sections {
    fn empty() -> Self {
        Self {
            values: std::array::from_fn(|_| None),
        }
    }

    fn set(&mut self, section: Section, value: Option<Value>) {
        self.values[section.index()] = value;
    }

    const fn get(&self, section: Section) -> Option<&Value> {
        self.values[section.index()].as_ref()
    }

    const fn take(&mut self, section: Section) -> Option<Value> {
        self.values[section.index()].take()
    }

    fn counts(&self) -> [Option<usize>; SECTION_COUNT] {
        let mut counts = [None; SECTION_COUNT];
        for spec in &SECTION_SPECS {
            counts[spec.section.index()] = self.get(spec.section).and_then(spec.count);
        }
        counts
    }
}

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
        Some(version) if (MIN_BACKUP_VERSION..=BACKUP_VERSION).contains(&version) => {}
        Some(version) => {
            return Err(invalid(format!(
                "backup version {version} is not supported (expected {MIN_BACKUP_VERSION} or {BACKUP_VERSION})"
            )));
        }
        None => {
            return Err(invalid(format!(
                "missing or non-integer \"version\" (expected {MIN_BACKUP_VERSION} or {BACKUP_VERSION}, got {})",
                object
                    .get("version")
                    .map_or_else(|| "<absent>".to_string(), std::string::ToString::to_string)
            )));
        }
    }
    if let Some(created_at) = object.get("created_at")
        && created_at.as_u64().is_none()
    {
        return Err(invalid(format!(
            "\"created_at\" must be a Unix timestamp, got {created_at}"
        )));
    }
    let mut sections = Sections::empty();
    for spec in &SECTION_SPECS {
        let value = present_section(object, spec.key, spec.validator)?;
        sections.set(spec.section, value.and_then(|value| spec.sanitize(value)));
    }
    Ok(sections)
}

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
mod tests;
