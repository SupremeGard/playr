//! Storage maintenance (issue #68): cache clearing, expired-temp
//! sweep, and the GUI backup/restore wrappers over `crate::backup`.
//!
//! Safety contract (hard): these helpers only ever touch entries
//! directly under our own known cache/temp directories, never follow
//! symlinks out of them (a symlinked root is refused outright), and
//! never touch user media or recoverable state (history, settings,
//! watchlist, recents). Cache clears are pattern-scoped: the TVMaze
//! cache directory defaults to the shared state directory, so only
//! `tvmaze-episodes-<id>.json` files are ever removed there.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tracing::debug;

use super::super::error::{Result, ServiceError};

/// Our known temp subdirectories directly under `std::env::temp_dir()`
/// (issue #68): legacy shared remux outputs, librqbit session dirs, and
/// the moderation frame grabs. The sweep only ever removes *contents* of
/// these, never the directories themselves. New remux sessions use
/// unique `playr-remux-<pid>-<nanos>-<seq>` root directories (issue #111)
/// swept as aged root entries.
pub(crate) const KNOWN_TEMP_SUBDIRS: [&str; 3] =
    ["playr-remux", "playr-torrent", "playr-moderation"];

/// Conservative age gate for the temp sweep (24 h): live sessions
/// write/stream continuously, so anything this young is treated as
/// possibly in use by a live (or concurrent-process) session and
/// kept. Per-session tracked cleanup remains the primary mechanism;
/// this sweep only reclaims crash orphans.
pub(crate) const TEMP_SWEEP_MAX_AGE: Duration = Duration::from_hours(24);

/// What a cache clear removed (or failed to remove).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ClearReport {
    /// Files (and matching symlink entries) removed.
    pub removed_files: usize,
    /// Bytes freed by removed regular files (symlinks count 0).
    pub removed_bytes: u64,
    /// Matching entries whose removal failed (left in place).
    pub failed: usize,
}

/// What an expired-temp sweep removed/refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SweepReport {
    /// Entries removed (files, symlink entries, aged directories).
    pub removed_entries: usize,
    /// Roots refused untouched because they are symlinks (or the
    /// temp root itself is a symlink/not a directory).
    pub refused_roots: usize,
}

/// Human-readable byte size (`512 B`, `1.5 KiB`, `512.0 MiB`, …).
/// The one implementation, shared by the Settings/Storage rows, the
/// Library duplicates view (via the settings-page wrapper), and the
/// diagnostics torrent summary.
#[must_use]
pub(crate) fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut divisor: u64 = 1;
    let mut unit = 0;
    while unit < UNITS.len() - 1 && bytes >= divisor.saturating_mul(1024) {
        divisor *= 1024;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        // One decimal, truncated: display only, computed in integers.
        let whole = bytes / divisor;
        let tenth = (bytes % divisor) * 10 / divisor;
        format!("{whole}.{tenth} {}", UNITS[unit])
    }
}

/// Checked root for every walker/clear below: `Ok(())` only when
/// `dir` exists as a real (non-symlink) directory. `Err(missing)`
/// when it does not exist; the caller decides whether missing means
/// `None`/zero (diagnostics, clear) or a refusal.
enum RootCheck {
    RealDir,
    Missing,
    Refused(String),
}

fn check_root(dir: &Path) -> RootCheck {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            RootCheck::Refused(format!("{} is a symlink", dir.display()))
        }
        Ok(metadata) if metadata.is_dir() => RootCheck::RealDir,
        Ok(_) => RootCheck::Refused(format!("{} is not a directory", dir.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => RootCheck::Missing,
        Err(error) => RootCheck::Refused(format!("{}: {error}", dir.display())),
    }
}

/// Total `(bytes, regular-file count)` under `dir`, walked
/// iteratively. Symlinks are never followed or counted (a linked
/// tree can neither inflate the total nor loop). `None` when the
/// root is missing, unreadable, not a directory, or a symlink —
/// the same semantics the artwork-cache row has always had (#70).
#[must_use]
pub(crate) fn dir_stats(dir: &Path) -> Option<(u64, u64)> {
    match check_root(dir) {
        RootCheck::RealDir => {}
        RootCheck::Missing | RootCheck::Refused(_) => return None,
    }
    let mut total: u64 = 0;
    let mut count: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) if current.as_path() == dir => return None,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file()
                && let Ok(metadata) = entry.metadata()
            {
                total = total.saturating_add(metadata.len());
                count = count.saturating_add(1);
            }
            // Symlinks and anything else: skipped, never followed.
        }
    }
    Some((total, count))
}

/// `(bytes, count)` of the regular files *directly* under `dir`
/// whose names `keep` accepts. Used for the TVMaze cache, whose
/// directory is the shared state dir: only `tvmaze-episodes-*`
/// files count, state files never do. `None` under the same root
/// conditions as [`dir_stats`].
#[must_use]
pub(crate) fn matching_files_stats(dir: &Path, keep: fn(&str) -> bool) -> Option<(u64, u64)> {
    match check_root(dir) {
        RootCheck::RealDir => {}
        RootCheck::Missing | RootCheck::Refused(_) => return None,
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut total: u64 = 0;
    let mut count: u64 = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(ToString::to_string) else {
            continue;
        };
        if keep(&name)
            && let Ok(metadata) = entry.metadata()
        {
            total = total.saturating_add(metadata.len());
            count = count.saturating_add(1);
        }
    }
    Some((total, count))
}

/// Remove the entries directly under `dir` whose names `keep`
/// accepts: regular files are deleted, matching symlink entries are
/// unlinked themselves (never followed), and matching directories
/// are left alone entirely (a cache clear never descends). The
/// directory itself is kept.
///
/// A missing root clears as zero (nothing to clear); a symlinked or
/// non-directory root is refused with `Err` and nothing is touched.
///
/// # Errors
/// `ServiceError::Containment` when the root exists but is a symlink
/// or not a directory (fail-closed containment), or
/// `ServiceError::Io` when the directory cannot be listed (with its
/// context preserved).
pub(crate) fn clear_matching(dir: &Path, keep: fn(&str) -> bool) -> Result<ClearReport> {
    match check_root(dir) {
        RootCheck::RealDir => {}
        RootCheck::Missing => return Ok(ClearReport::default()),
        RootCheck::Refused(reason) => {
            return Err(ServiceError::Containment(format!(
                "refusing to clear {reason}"
            )));
        }
    }
    let entries = fs::read_dir(dir).map_err(|error| {
        ServiceError::io_with_context(format!("cannot list {}: {error}", dir.display()), &error)
    })?;
    let mut report = ClearReport::default();
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(ToString::to_string) else {
            continue;
        };
        if !keep(&name) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            continue; // never descend into or delete subdirectories
        }
        if !file_type.is_file() && !file_type.is_symlink() {
            continue;
        }
        let len = if file_type.is_file() {
            entry.metadata().map_or(0, |metadata| metadata.len())
        } else {
            0
        };
        match fs::remove_file(entry.path()) {
            Ok(()) => {
                report.removed_files += 1;
                report.removed_bytes = report.removed_bytes.saturating_add(len);
            }
            Err(error) => {
                report.failed += 1;
                debug!(path = %entry.path().display(), %error, "storage: clear could not remove cache entry");
            }
        }
    }
    Ok(report)
}

/// Clear the artwork cache: our own files (SHA-256-named images)
/// directly under the dedicated artwork cache dir. Foreign files
/// and subdirectories are left alone, mirroring the automatic
/// sweep's containment rule.
///
/// # Errors
/// `ServiceError::Containment` when the cache root is a
/// symlink/not a directory (see [`clear_matching`]).
pub(crate) fn clear_artwork_cache() -> Result<ClearReport> {
    clear_artwork_cache_in(&super::super::artwork_service::cache_dir())
}

/// [`clear_artwork_cache`] over an explicit dir (the test seam).
///
/// # Errors
/// `ServiceError::Containment` when the root is a symlink/not a
/// directory (see [`clear_matching`]).
pub(crate) fn clear_artwork_cache_in(dir: &Path) -> Result<ClearReport> {
    clear_matching(
        dir,
        super::super::artwork_service::is_artwork_cache_file_name,
    )
}

/// Clear the TVMaze episode cache: only `tvmaze-episodes-<id>.json`
/// files directly under the resolved TVMaze cache dir. Because that
/// dir defaults to the shared state dir, pattern-scoping is what
/// keeps history/settings/watchlist (recoverable state) untouchable.
///
/// # Errors
/// `ServiceError::Containment` when the cache root is a
/// symlink/not a directory (see [`clear_matching`]).
pub(crate) fn clear_tvmaze_cache() -> Result<ClearReport> {
    clear_tvmaze_cache_in(&crate::tvmaze::cache_dir())
}

/// [`clear_tvmaze_cache`] over an explicit dir (the test seam).
///
/// # Errors
/// `ServiceError::Containment` when the root is a symlink/not a
/// directory (see [`clear_matching`]).
pub(crate) fn clear_tvmaze_cache_in(dir: &Path) -> Result<ClearReport> {
    clear_matching(dir, crate::tvmaze::is_episode_cache_file_name)
}

/// Whether `name` is one of the embedded player's per-play HTML
/// files: `vistora-player-<pid>-<nanos>-<seq>.html` (all-numeric
/// parts). Pure.
#[must_use]
pub(crate) fn is_player_html_name(name: &str) -> bool {
    let Some(inner) = name
        .strip_prefix("vistora-player-")
        .and_then(|rest| rest.strip_suffix(".html"))
    else {
        return false;
    };
    is_three_numeric_parts(inner)
}

/// Whether `name` is a merged-download temp dir leaf:
/// `playr-<pid>-<nanos>-<seq>` (all-numeric parts). Pure.
#[must_use]
pub(crate) fn is_merged_download_name(name: &str) -> bool {
    let Some(inner) = name.strip_prefix("playr-") else {
        return false;
    };
    is_three_numeric_parts(inner)
}

/// Whether `name` is one per-remux session directory leaf:
/// `playr-remux-<pid>-<nanos>-<seq>` (all-numeric parts). Pure.
#[must_use]
pub(crate) fn is_remux_session_dir_name(name: &str) -> bool {
    let Some(inner) = name.strip_prefix("playr-remux-") else {
        return false;
    };
    is_three_numeric_parts(inner)
}

/// Exactly three non-empty all-digit `-`-separated parts.
fn is_three_numeric_parts(inner: &str) -> bool {
    let mut parts = inner.split('-');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c), None)
            if !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && a.bytes().all(|byte| byte.is_ascii_digit())
                && b.bytes().all(|byte| byte.is_ascii_digit())
                && c.bytes().all(|byte| byte.is_ascii_digit())
    )
}

/// Whether an entry's own mtime is at or before `cutoff`.
/// Unreadable mtimes keep the entry (fail-safe).
fn is_aged(metadata: &fs::Metadata, cutoff: SystemTime) -> bool {
    metadata.modified().is_ok_and(|modified| modified <= cutoff)
}

/// Remove one aged entry under a known root: directories go with
/// `remove_dir_all` (std does not follow symlinks inside — links
/// are unlinked), files/symlinks with `remove_file` (a symlink
/// entry loses the link itself, never its target). Best-effort:
/// failures are logged and simply not counted.
fn remove_aged_entry(path: &Path, is_dir: bool, report: &mut SweepReport) {
    let result = if is_dir {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Ok(()) => report.removed_entries += 1,
        Err(error) => {
            debug!(path = %path.display(), %error, "storage: temp sweep could not remove aged entry");
        }
    }
}

/// Sweep expired temps directly under `temp_root` as of `now`:
/// removes entries older than `max_age` from our known subdirs
/// ([`KNOWN_TEMP_SUBDIRS`]) plus aged player-HTML files and
/// merged-download dirs at the root. A symlinked root or subdir is
/// refused whole (`refused_roots` counts them) — fail-closed: a
/// symlinked `TMPDIR` simply disables the sweep, documented here
/// and in Settings. Live-session protection is the age gate:
/// in-progress sessions are far younger than 24 h (see
/// [`TEMP_SWEEP_MAX_AGE`]).
#[must_use]
pub(crate) fn sweep_expired_temps_at(
    temp_root: &Path,
    now: SystemTime,
    max_age: Duration,
) -> SweepReport {
    let mut report = SweepReport::default();
    match check_root(temp_root) {
        RootCheck::RealDir => {}
        RootCheck::Missing => return report,
        RootCheck::Refused(reason) => {
            debug!(reason, "storage: temp sweep refused");
            report.refused_roots += 1;
            return report;
        }
    }
    let cutoff = now.checked_sub(max_age).unwrap_or(SystemTime::UNIX_EPOCH);

    // Known subdirs: contents only, never the subdir itself.
    for name in KNOWN_TEMP_SUBDIRS {
        let subdir = temp_root.join(name);
        match check_root(&subdir) {
            RootCheck::RealDir => {}
            RootCheck::Missing => continue,
            RootCheck::Refused(reason) => {
                debug!(reason, "storage: temp sweep subdir refused");
                report.refused_roots += 1;
                continue;
            }
        }
        if let Ok(entries) = fs::read_dir(&subdir) {
            for entry in entries.flatten() {
                let Ok(metadata) = entry.path().symlink_metadata() else {
                    continue;
                };
                if !is_aged(&metadata, cutoff) {
                    continue;
                }
                let file_type = metadata.file_type();
                remove_aged_entry(&entry.path(), file_type.is_dir(), &mut report);
            }
        }
    }

    // Loose root entries: player HTML files and merged-download dirs.
    if let Ok(entries) = fs::read_dir(temp_root) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(ToString::to_string) else {
                continue;
            };
            let player_html = is_player_html_name(&name);
            let merged = is_merged_download_name(&name);
            let remux_session = is_remux_session_dir_name(&name);
            if !player_html && !merged && !remux_session {
                continue;
            }
            let Ok(metadata) = entry.path().symlink_metadata() else {
                continue;
            };
            if !is_aged(&metadata, cutoff) {
                continue;
            }
            let file_type = metadata.file_type();
            if player_html && file_type.is_dir() {
                continue; // HTML files only; a dir wearing the name stays
            }
            if remux_session && !file_type.is_dir() {
                continue; // session dirs only; a file/symlink wearing the name stays
            }
            remove_aged_entry(&entry.path(), file_type.is_dir(), &mut report);
        }
    }
    report
}

/// Production sweep: [`sweep_expired_temps_at`] over the real
/// `std::env::temp_dir()` with [`TEMP_SWEEP_MAX_AGE`]. Safe to run
/// at boot before any profile unlock: it touches only machine temp
/// space under our own known names, never profile data.
#[must_use]
pub(crate) fn sweep_expired_temps() -> SweepReport {
    sweep_expired_temps_at(&std::env::temp_dir(), SystemTime::now(), TEMP_SWEEP_MAX_AGE)
}

/// The GUI backup's default destination: `playr-backup.json` beside
/// the active profile's state files. Pure.
#[must_use]
pub(crate) fn default_backup_path(state_dir: &Path) -> PathBuf {
    state_dir.join("playr-backup.json")
}

/// Resolve a backup path field: blank means [`default_backup_path`],
/// anything else is the trimmed text as a path (relative stays
/// relative to the process cwd). Pure.
#[must_use]
pub(crate) fn resolve_backup_path(input: &str, state_dir: &Path) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        default_backup_path(state_dir)
    } else {
        PathBuf::from(trimmed)
    }
}

fn count_phrase(count: Option<usize>, one: &str, many: &str) -> String {
    count.map_or_else(
        || "absent".to_string(),
        |n| format!("{n} {}{}", one, if n == 1 { "" } else { many }),
    )
}

/// Map a core backup failure onto the service error: the core `Io`
/// cause stays typed, a rejected backup file is a
/// `ServiceError::Validation`, and any other core failure (none are
/// modelled here) is `ServiceError::External` — in every case the
/// core Display text is preserved verbatim.
fn from_backup_error(error: crate::error::Error) -> ServiceError {
    match error {
        crate::error::Error::Io(inner) => ServiceError::Io(inner),
        other => {
            let text = other.to_string();
            if matches!(other, crate::error::Error::BackupInvalid { .. }) {
                ServiceError::Validation(text)
            } else {
                ServiceError::External(text)
            }
        }
    }
}

/// Export the active-profile state in `state_dir` to `destination`
/// via the core backup writer (atomic; `tmdb_api_key` and PIN
/// material stripped by construction — see `crate::backup`).
/// Returns the user-facing result line.
///
/// # Errors
/// The core export failure mapped by `from_backup_error` (`Io` stays
/// typed; its text is preserved verbatim).
pub(crate) fn export_to(state_dir: &Path, destination: &Path) -> Result<String> {
    let summary =
        crate::backup::export_backup(state_dir, destination).map_err(from_backup_error)?;
    Ok(format!(
        "Backup written to {} (history: {}, watchlist: {}, settings: {} fields, search recents: {})",
        destination.display(),
        count_phrase(summary.history_entries, "entry", "entries"),
        count_phrase(summary.watchlist_items, "item", "items"),
        summary
            .settings_fields
            .map_or_else(|| "absent".to_string(), |n| n.to_string()),
        count_phrase(summary.search_recents, "recent", "recents"),
    ))
}

/// Restore the backup at `source` into `state_dir` via the core
/// importer. The GUI always passes
/// [`crate::backup::ImportMode::Overwrite`] *after* its
/// two-step confirmation panel; sections absent from the backup
/// leave current files untouched (core semantics). Returns the
/// user-facing result line.
///
/// # Errors
/// The core import failure mapped by `from_backup_error` (corrupt
/// envelope, unreadable source, containment refusal); its text is
/// preserved verbatim.
pub(crate) fn import_from(
    state_dir: &Path,
    source: &Path,
    mode: crate::backup::ImportMode,
) -> Result<String> {
    let summary =
        crate::backup::import_backup(state_dir, source, mode).map_err(from_backup_error)?;
    Ok(format!(
        "Restored backup (history: {}, watchlist: {}, settings: {} fields, search recents: {})",
        count_phrase(summary.history_entries, "entry", "entries"),
        count_phrase(summary.watchlist_items, "item", "items"),
        summary
            .settings_fields
            .map_or_else(|| "absent".to_string(), |n| n.to_string()),
        count_phrase(summary.search_recents, "recent", "recents"),
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use super::*;

    fn write_aged(path: &Path, bytes: usize, modified: SystemTime) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(path, vec![0xABu8; bytes]).expect("write file");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open file");
        file.set_times(fs::FileTimes::new().set_modified(modified))
            .expect("backdate file");
    }

    fn set_dir_modified(path: &Path, modified: SystemTime) {
        // `File::open` (read-only) is the way to get a dir fd on
        // Unix; `set_times` futimens succeeds for the owner.
        let dir = fs::File::open(path).expect("open dir");
        dir.set_times(fs::FileTimes::new().set_modified(modified))
            .expect("backdate dir");
    }

    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "test predicate only: fixture files are written with lowercase names by construction"
    )]
    fn keep_jpg(name: &str) -> bool {
        name.ends_with(".jpg")
    }

    #[test]
    fn dir_stats_sums_nested_regular_files_and_counts() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.jpg"), [0_u8; 100]).expect("write a");
        let nested = dir.path().join("sub");
        fs::create_dir(&nested).expect("mkdir");
        fs::write(nested.join("b.jpg"), [0_u8; 23]).expect("write b");
        assert_eq!(dir_stats(dir.path()), Some((123, 2)));
    }

    #[test]
    fn dir_stats_missing_empty_and_file_roots() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(dir_stats(&dir.path().join("never-created")), None);
        assert_eq!(dir_stats(dir.path()), Some((0, 0)));
        let file = dir.path().join("plain.txt");
        fs::write(&file, "x").expect("write file");
        assert_eq!(dir_stats(&file), None);
    }

    #[cfg(unix)]
    #[test]
    fn dir_stats_skips_symlinks_and_refuses_symlinked_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("real.jpg"), [0_u8; 10]).expect("write real");
        let outside = tempfile::tempdir().expect("tempdir");
        fs::write(outside.path().join("big.jpg"), [0_u8; 100]).expect("write outside");
        std::os::unix::fs::symlink(outside.path(), dir.path().join("linked-dir"))
            .expect("link dir");
        std::os::unix::fs::symlink(
            outside.path().join("big.jpg"),
            dir.path().join("linked.jpg"),
        )
        .expect("link file");
        assert_eq!(dir_stats(dir.path()), Some((10, 1)));
        // A symlinked root is refused (None), never walked through.
        let link_root = tempfile::tempdir().expect("tempdir");
        let root_link = link_root.path().join("root-link");
        std::os::unix::fs::symlink(dir.path(), &root_link).expect("link root");
        assert_eq!(dir_stats(&root_link), None);
    }

    #[test]
    fn matching_stats_counts_only_matching_direct_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("tvmaze-episodes-1.json"), [0_u8; 10]).expect("cache 1");
        fs::write(dir.path().join("tvmaze-episodes-22.json"), [0_u8; 5]).expect("cache 2");
        fs::write(dir.path().join("history.json"), [0_u8; 100]).expect("state");
        fs::write(dir.path().join("vistora-settings.json"), [0_u8; 50]).expect("settings");
        let nested = dir.path().join("tvmaze-episodes-3.json");
        fs::create_dir(&nested).expect("mkdir dir wearing cache name");
        fs::write(nested.join("inner.json"), [0_u8; 7]).expect("nested");
        let keep = |name: &str| crate::tvmaze::is_episode_cache_file_name(name);
        assert_eq!(matching_files_stats(dir.path(), keep), Some((15, 2)));
        assert_eq!(
            matching_files_stats(&dir.path().join("never-created"), keep),
            None
        );
    }

    #[test]
    fn clear_matching_removes_only_matching_files_and_keeps_the_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.jpg"), [0_u8; 10]).expect("write a");
        fs::write(dir.path().join("b.jpg"), [0_u8; 5]).expect("write b");
        fs::write(dir.path().join("notes.txt"), "keep me").expect("write notes");
        // A directory wearing a matching name is never descended into
        // or removed by a cache clear.
        let matching_dir = dir.path().join("c.jpg");
        fs::create_dir(&matching_dir).expect("mkdir matching dir");
        fs::write(matching_dir.join("inner.jpg"), [0_u8; 3]).expect("inner");

        let report = clear_matching(dir.path(), keep_jpg).expect("clear succeeds");
        assert_eq!(report.removed_files, 2);
        assert_eq!(report.removed_bytes, 15);
        assert_eq!(report.failed, 0);
        assert!(dir.path().exists(), "cache dir itself is kept");
        assert!(!dir.path().join("a.jpg").exists());
        assert!(!dir.path().join("b.jpg").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("notes.txt")).expect("notes survive"),
            "keep me"
        );
        assert!(matching_dir.join("inner.jpg").exists(), "dir contents kept");
    }

    #[test]
    fn clear_matching_missing_root_is_ok_zero_and_symlinked_root_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let report =
            clear_matching(&dir.path().join("never-created"), keep_jpg).expect("missing is ok");
        assert_eq!(report.removed_files, 0);
        #[cfg(unix)]
        {
            let link = dir.path().join("linked-cache");
            std::os::unix::fs::symlink(dir.path(), &link).expect("link root");
            let error = clear_matching(&link, keep_jpg).expect_err("symlinked root refused");
            assert!(
                matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
                "{error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn clear_matching_unlinks_matching_symlink_without_touching_its_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let victim = outside.path().join("victim.jpg");
        fs::write(&victim, [0_u8; 42]).expect("write victim");
        std::os::unix::fs::symlink(&victim, dir.path().join("linked.jpg")).expect("link");
        let report = clear_matching(dir.path(), keep_jpg).expect("clear succeeds");
        assert_eq!(report.removed_files, 1);
        assert!(
            dir.path().join("linked.jpg").symlink_metadata().is_err()
                || !dir
                    .path()
                    .join("linked.jpg")
                    .symlink_metadata()
                    .expect("metadata")
                    .file_type()
                    .is_symlink(),
            "the link entry itself is gone"
        );
        assert_eq!(
            fs::read(&victim).expect("target intact len"),
            vec![0_u8; 42],
            "symlink target outside the cache is untouched"
        );
    }

    #[test]
    fn clear_tvmaze_never_touches_state_files_in_the_shared_dir() {
        // The TVMaze cache dir defaults to the shared state dir; a
        // clear there must remove only episode-cache files.
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("history.json"), "{}").expect("history");
        fs::write(dir.path().join("vistora-settings.json"), "{}").expect("settings");
        fs::write(dir.path().join("vistora-watchlist.json"), "[]").expect("watchlist");
        fs::write(dir.path().join("tvmaze-episodes-7.json"), "{}").expect("cache");
        let report = clear_tvmaze_cache_in(dir.path()).expect("clear succeeds");
        assert_eq!(report.removed_files, 1);
        assert!(dir.path().join("history.json").exists());
        assert!(dir.path().join("vistora-settings.json").exists());
        assert!(dir.path().join("vistora-watchlist.json").exists());
        assert!(!dir.path().join("tvmaze-episodes-7.json").exists());
    }

    #[test]
    fn sweep_removes_only_aged_entries_under_known_temp_roots() {
        let root = tempfile::tempdir().expect("tempdir");
        let now = SystemTime::now();
        let old = now - Duration::from_hours(48);
        let young = now - Duration::from_hours(1);

        // playr-remux: old file goes, young file stays.
        write_aged(&root.path().join("playr-remux/old.mp4"), 10, old);
        write_aged(&root.path().join("playr-remux/new.mp4"), 10, young);
        // playr-torrent: aged session dir goes whole, young stays.
        write_aged(
            &root.path().join("playr-torrent/oldhash-1/movie.mkv"),
            10,
            old,
        );
        set_dir_modified(&root.path().join("playr-torrent/oldhash-1"), old);
        write_aged(
            &root.path().join("playr-torrent/newhash-2/movie.mkv"),
            10,
            young,
        );
        set_dir_modified(&root.path().join("playr-torrent/newhash-2"), young);
        // playr-moderation frames.
        write_aged(&root.path().join("playr-moderation/frame-old.jpg"), 10, old);
        write_aged(
            &root.path().join("playr-moderation/frame-new.jpg"),
            10,
            young,
        );
        // Loose player HTML, merged-download and remux-session dirs at the root.
        write_aged(&root.path().join("vistora-player-111-222-3.html"), 10, old);
        write_aged(
            &root.path().join("vistora-player-111-222-4.html"),
            10,
            young,
        );
        write_aged(&root.path().join("playr-111-222-3/movie.bin"), 10, old);
        set_dir_modified(&root.path().join("playr-111-222-3"), old);
        write_aged(&root.path().join("playr-remux-111-222-3/clip.mp4"), 10, old);
        set_dir_modified(&root.path().join("playr-remux-111-222-3"), old);
        write_aged(
            &root.path().join("playr-remux-111-222-4/clip.mp4"),
            10,
            young,
        );
        set_dir_modified(&root.path().join("playr-remux-111-222-4"), young);
        // Foreign entries are never touched, however old.
        write_aged(&root.path().join("someone-elses-file.txt"), 10, old);
        write_aged(&root.path().join("playr-remux-backup/old.mp4"), 10, old);
        write_aged(&root.path().join("vistora-player-notes.html"), 10, old);

        let report = sweep_expired_temps_at(root.path(), now, Duration::from_hours(24));
        assert_eq!(report.removed_entries, 6, "{report:?}");
        assert_eq!(report.refused_roots, 0);
        assert!(!root.path().join("playr-remux/old.mp4").exists());
        assert!(root.path().join("playr-remux/new.mp4").exists());
        assert!(!root.path().join("playr-torrent/oldhash-1").exists());
        assert!(
            root.path()
                .join("playr-torrent/newhash-2/movie.mkv")
                .exists()
        );
        assert!(!root.path().join("playr-moderation/frame-old.jpg").exists());
        assert!(root.path().join("playr-moderation/frame-new.jpg").exists());
        assert!(!root.path().join("vistora-player-111-222-3.html").exists());
        assert!(root.path().join("vistora-player-111-222-4.html").exists());
        assert!(!root.path().join("playr-111-222-3").exists());
        assert!(!root.path().join("playr-remux-111-222-3").exists());
        assert!(root.path().join("playr-remux-111-222-4/clip.mp4").exists());
        assert!(root.path().join("someone-elses-file.txt").exists());
        assert!(root.path().join("playr-remux-backup/old.mp4").exists());
        assert!(root.path().join("vistora-player-notes.html").exists());
        // The known subdirs themselves survive.
        assert!(root.path().join("playr-remux").is_dir());
        assert!(root.path().join("playr-torrent").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn sweep_refuses_symlinked_subdir_and_unlinks_symlink_entries_only() {
        let root = tempfile::tempdir().expect("tempdir");
        let now = SystemTime::now();
        let old = now - Duration::from_hours(48);
        let outside = tempfile::tempdir().expect("tempdir");
        write_aged(&outside.path().join("precious.mp4"), 10, old);
        // A symlinked playr-remux root is refused whole.
        std::os::unix::fs::symlink(outside.path(), root.path().join("playr-remux"))
            .expect("link subdir");
        // An aged symlink entry inside a real known subdir is unlinked
        // itself; its outside target stays intact.
        fs::create_dir_all(root.path().join("playr-moderation")).expect("mkdir moderation");
        let link = root.path().join("playr-moderation/frame-link.jpg");
        std::os::unix::fs::symlink(outside.path().join("precious.mp4"), &link).expect("link file");
        // Backdate the link itself (symlink_metadata mtime).
        write_aged(&outside.path().join("placeholder"), 1, old);
        let report = sweep_expired_temps_at(root.path(), now, Duration::from_hours(24));
        assert_eq!(report.refused_roots, 1, "{report:?}");
        assert!(
            outside.path().join("precious.mp4").exists(),
            "target intact"
        );
        assert!(
            root.path().join("playr-remux").exists(),
            "link root not removed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn sweep_refuses_a_symlinked_temp_root() {
        let root = tempfile::tempdir().expect("tempdir");
        let now = SystemTime::now();
        let link = root.path().join("root-link");
        std::os::unix::fs::symlink(root.path(), &link).expect("link root");
        let report = sweep_expired_temps_at(&link, now, Duration::from_hours(24));
        assert_eq!(report.removed_entries, 0);
        assert_eq!(report.refused_roots, 1);
    }

    #[test]
    fn temp_name_patterns_are_strict() {
        assert!(is_player_html_name(
            "vistora-player-42-1700000000000000000-7.html"
        ));
        assert!(!is_player_html_name("vistora-player-notes.html"));
        assert!(!is_player_html_name("vistora-player-42.html"));
        assert!(!is_player_html_name("vistora-player-42-1-2.htm"));
        assert!(!is_player_html_name("playr-42-1-2.html"));
        assert!(is_merged_download_name("playr-42-1700000000000000000-7"));
        assert!(!is_merged_download_name("playr-remux"));
        assert!(!is_merged_download_name("playr-42-x-7"));
        assert!(!is_merged_download_name("playr-42-1"));
        assert!(!is_merged_download_name("playr-42-1-2-3"));
        assert!(is_remux_session_dir_name(
            "playr-remux-42-1700000000000000000-7"
        ));
        assert!(!is_remux_session_dir_name("playr-remux"));
        assert!(!is_remux_session_dir_name("playr-remux-backup-1-2-3"));
        assert!(!is_remux_session_dir_name("playr-remux-42-x-7"));
        assert!(!is_remux_session_dir_name("playr-remux-42-1"));
        assert!(!is_remux_session_dir_name("playr-remux-42-1-2-3"));
    }

    #[test]
    fn backup_path_resolution_defaults_and_trims() {
        let state = Path::new("/state/playr");
        assert_eq!(
            resolve_backup_path("", state),
            Path::new("/state/playr/playr-backup.json")
        );
        assert_eq!(
            resolve_backup_path("   ", state),
            Path::new("/state/playr/playr-backup.json")
        );
        assert_eq!(
            resolve_backup_path("  backups/a.json ", state),
            Path::new("backups/a.json")
        );
        assert_eq!(
            resolve_backup_path("/tmp/abs.json", state),
            Path::new("/tmp/abs.json")
        );
        assert_eq!(
            default_backup_path(state),
            Path::new("/state/playr/playr-backup.json")
        );
    }

    #[test]
    fn gui_backup_roundtrip_strips_secrets() {
        let src = tempfile::tempdir().expect("tempdir");
        let dst = tempfile::tempdir().expect("tempdir");
        fs::write(
            src.path().join("history.json"),
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100}]}"#,
        )
        .expect("history");
        fs::write(
            src.path().join("vistora-settings.json"),
            r#"{"player":"vlc","tmdb_api_key":"SUPER-SECRET","pin_phc":"FAKEPHC"}"#,
        )
        .expect("settings");
        let destination = src.path().join("playr-backup.json");
        let message = export_to(src.path(), &destination).expect("export");
        assert!(message.contains("history: 1 entry"), "{message}");
        let exported = fs::read_to_string(&destination).expect("read backup");
        assert!(!exported.contains("SUPER-SECRET"), "{exported}");
        assert!(!exported.contains("FAKEPHC"), "{exported}");

        let message = import_from(
            dst.path(),
            &destination,
            crate::backup::ImportMode::Overwrite,
        )
        .expect("import");
        assert!(message.contains("history: 1 entry"), "{message}");
        let restored =
            fs::read_to_string(dst.path().join("vistora-settings.json")).expect("settings");
        assert!(!restored.contains("SUPER-SECRET"), "{restored}");
        assert!(!restored.contains("tmdb_api_key"), "{restored}");
        assert!(dst.path().join("history.json").exists());
    }

    #[test]
    fn format_bytes_scales_by_unit() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(512 * 1024 * 1024), "512.0 MiB");
    }
}
