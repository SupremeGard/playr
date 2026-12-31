use std::path::Path;

use crate::services::downloads_service::{
    SeedingPolicy, ShareProgress, ShareState, rate_limit_from_step, rate_limit_step,
};
use crate::state::downloads_state::DownloadStatus;

#[must_use]
pub(super) fn clamp_percent(progress_bytes: u64, total_bytes: u64) -> u8 {
    if total_bytes == 0 {
        return 0;
    }
    let percent = u128::from(progress_bytes).saturating_mul(100) / u128::from(total_bytes);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

#[must_use]
pub(super) fn format_download_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut divisor = 1u64;
    let mut unit = 0usize;
    while unit + 1 < UNITS.len() && bytes >= divisor.saturating_mul(1024) {
        divisor = divisor.saturating_mul(1024);
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let mut whole = bytes / divisor;
    let remainder = bytes % divisor;
    let mut tenth = (u128::from(remainder) * 10 + u128::from(divisor / 2)) / u128::from(divisor);
    if tenth >= 10 {
        whole = whole.saturating_add(1);
        tenth = 0;
        if whole == 1024 && unit + 1 < UNITS.len() {
            whole = 1;
            unit += 1;
        }
    }
    let tenth = u8::try_from(tenth).unwrap_or(0);
    format!("{whole}.{tenth} {}", UNITS[unit])
}

#[must_use]
pub(super) fn format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", format_download_bytes(bytes_per_sec))
}

#[must_use]
pub(crate) fn format_rate_limit(bps: u32) -> String {
    if bps == 0 {
        "Unlimited".to_string()
    } else {
        format_speed(u64::from(rate_limit_from_step(rate_limit_step(bps))))
    }
}

#[must_use]
pub(crate) const fn seeding_policy_label(policy: SeedingPolicy) -> &'static str {
    match policy {
        SeedingPolicy::Ask => "Ask",
        SeedingPolicy::Seed => "Always",
        SeedingPolicy::Stop => "Off",
    }
}

#[must_use]
pub(super) fn bounded_display(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        return flat;
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = flat.chars().take(keep).collect();
    out.push('…');
    out
}

fn display_file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

fn upload_summary(uploaded_bytes: u64, upload_bps: u64, total_bytes: u64) -> String {
    if total_bytes > 0 {
        format!(
            "uploaded {} ({}%) · ↑ {}",
            format_download_bytes(uploaded_bytes),
            clamp_percent(uploaded_bytes, total_bytes),
            format_speed(upload_bps)
        )
    } else {
        format!(
            "uploaded {} · ↑ {}",
            format_download_bytes(uploaded_bytes),
            format_speed(upload_bps)
        )
    }
}

fn peer_count_label(peers: usize) -> String {
    let noun = if peers == 1 { "peer" } else { "peers" };
    format!("{peers} {noun}")
}

#[must_use]
pub(super) fn status_text(status: &DownloadStatus) -> String {
    match status {
        DownloadStatus::Resolving => "Finding peers…".to_string(),
        DownloadStatus::Checking {
            progress_bytes,
            total_bytes,
        } => {
            let mut parts = vec![
                "Checking…".to_string(),
                format!("{}%", clamp_percent(*progress_bytes, *total_bytes)),
            ];
            if *total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(*progress_bytes),
                    format_download_bytes(*total_bytes)
                ));
            }
            parts.join(" · ")
        }
        DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            download_bps,
            upload_bps,
            uploaded_bytes,
            peers,
        } => {
            let mut parts = vec![
                "Downloading".to_string(),
                format!("{}%", clamp_percent(*progress_bytes, *total_bytes)),
                format!("↓ {}", format_speed(*download_bps)),
                upload_summary(*uploaded_bytes, *upload_bps, *total_bytes),
            ];
            if let Some(peers) = peers {
                parts.push(peer_count_label(*peers));
            }
            if *total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(*progress_bytes),
                    format_download_bytes(*total_bytes)
                ));
            } else {
                parts.push(format!(
                    "{} downloaded",
                    format_download_bytes(*progress_bytes)
                ));
            }
            parts.join(" · ")
        }
        DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => format!("Paused · {}%", clamp_percent(*progress_bytes, *total_bytes)),
        DownloadStatus::Seeding {
            total_bytes,
            uploaded_bytes,
            upload_bps,
            peers,
            ..
        } => {
            let mut parts = vec![
                "Seeding".to_string(),
                upload_summary(*uploaded_bytes, *upload_bps, *total_bytes),
            ];
            if let Some(peers) = peers {
                parts.push(peer_count_label(*peers));
            }
            parts.join(" · ")
        }
        DownloadStatus::Completed { path } => {
            format!("Completed · {}", display_file_name(path))
        }
        DownloadStatus::Failed { message } => {
            format!("Failed · {}", bounded_display(message, 140))
        }
        DownloadStatus::Cancelling => "Stopping…".to_string(),
    }
}

pub(super) const fn share_state_label(state: ShareState) -> &'static str {
    match state {
        ShareState::Checking => "Verifying",
        ShareState::Seeding => "Seeding",
        ShareState::Paused => "Paused",
        ShareState::Failed => "Failed",
        ShareState::Stopped => "Stopped",
    }
}

#[must_use]
pub(super) fn share_status_text(progress: &ShareProgress) -> String {
    match progress.state {
        ShareState::Checking => {
            let mut parts = vec![
                "Verifying…".to_string(),
                format!(
                    "{}%",
                    clamp_percent(progress.verified_bytes, progress.total_bytes)
                ),
            ];
            if progress.total_bytes > 0 {
                parts.push(format!(
                    "{} of {}",
                    format_download_bytes(progress.verified_bytes),
                    format_download_bytes(progress.total_bytes)
                ));
            }
            parts.join(" · ")
        }
        ShareState::Seeding => {
            let mut parts = vec![
                "Seeding".to_string(),
                upload_summary(
                    progress.uploaded_bytes,
                    progress.upload_bps,
                    progress.total_bytes,
                ),
            ];
            if let Some(peers) = progress.peers {
                parts.push(peer_count_label(peers));
            }
            parts.join(" · ")
        }
        ShareState::Paused => format!(
            "Paused seeding · {}",
            upload_summary(progress.uploaded_bytes, 0, progress.total_bytes)
        ),
        ShareState::Failed => format!(
            "Failed · {}",
            bounded_display(progress.error.as_deref().unwrap_or("Sharing failed"), 140)
        ),
        ShareState::Stopped => "Stopped".to_string(),
    }
}
