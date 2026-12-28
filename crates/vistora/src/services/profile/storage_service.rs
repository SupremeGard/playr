use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use tracing::debug;

use super::super::error::{Result, ServiceError};
use playr::backend::temp_names;

mod backup;

#[cfg(test)]
pub(crate) use backup::import_from;
pub(crate) use backup::{
    ImportOutcome, default_backup_path, export_to, import_overwrite, resolve_backup_path,
};

pub(crate) const TEMP_SWEEP_MAX_AGE: Duration = Duration::from_hours(24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ClearReport {
    pub removed_files: usize,
    pub removed_bytes: u64,
    pub failed: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SweepReport {
    pub removed_entries: usize,
    pub refused_roots: usize,
}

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
        let whole = bytes / divisor;
        let tenth = (bytes % divisor) * 10 / divisor;
        format!("{whole}.{tenth} {}", UNITS[unit])
    }
}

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
        }
    }
    Some((total, count))
}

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
            continue;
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

pub(crate) fn clear_artwork_cache() -> Result<ClearReport> {
    clear_artwork_cache_in(&super::super::artwork_service::cache_dir())
}

pub(crate) fn clear_artwork_cache_in(dir: &Path) -> Result<ClearReport> {
    clear_matching(
        dir,
        super::super::artwork_service::is_artwork_cache_file_name,
    )
}

pub(crate) fn clear_tvmaze_cache() -> Result<ClearReport> {
    clear_tvmaze_cache_in(&playr::backend::tvmaze::cache_dir())
}

pub(crate) fn clear_tvmaze_cache_in(dir: &Path) -> Result<ClearReport> {
    clear_matching(dir, playr::backend::tvmaze::is_episode_cache_file_name)
}

fn is_aged(metadata: &fs::Metadata, cutoff: SystemTime) -> bool {
    metadata.modified().is_ok_and(|modified| modified <= cutoff)
}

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

    for name in temp_names::KNOWN_TEMP_SUBDIRS {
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

    if let Ok(entries) = fs::read_dir(temp_root) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(ToString::to_string) else {
                continue;
            };
            let player_html = temp_names::is_player_html_name(&name);
            let player_subtitle = temp_names::is_player_subtitle_name(&name);
            let merged = temp_names::is_temp_leaf_name(&name);
            let remux_session = temp_names::is_remux_session_dir_name(&name);
            if !player_html && !player_subtitle && !merged && !remux_session {
                continue;
            }
            let Ok(metadata) = entry.path().symlink_metadata() else {
                continue;
            };
            if !is_aged(&metadata, cutoff) {
                continue;
            }
            let file_type = metadata.file_type();
            if (player_html || player_subtitle) && file_type.is_dir() {
                continue;
            }
            if remux_session && !file_type.is_dir() {
                continue;
            }
            remove_aged_entry(&entry.path(), file_type.is_dir(), &mut report);
        }
    }
    report
}

#[must_use]
pub(crate) fn sweep_expired_temps() -> SweepReport {
    sweep_expired_temps_at(&std::env::temp_dir(), SystemTime::now(), TEMP_SWEEP_MAX_AGE)
}

#[cfg(test)]
mod tests;
