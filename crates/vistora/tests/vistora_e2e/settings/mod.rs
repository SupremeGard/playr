mod pin;
mod preferences;
mod shell_settings;
mod shortcuts;

pub(crate) use self::pin::pin_gate_flow;
pub(crate) use self::preferences::{
    settings_capture_flow, settings_save_flow, settings_transfer_flow,
};
pub(crate) use self::shell_settings::{
    settings_status_toast_flow, tmdb_key_snapshot_avoids_disk_reads,
};
pub(crate) use self::shortcuts::shortcuts_accessibility_flow;
