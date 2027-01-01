use std::path::{Path, PathBuf};

use super::super::{Plan, is_mpv_bin, is_vlc_bin};

pub(in crate::player) fn capture_args(bin: &str, socket: &Path) -> Vec<String> {
    #[cfg(unix)]
    if is_vlc_bin(bin) {
        return vec![
            "--extraintf".to_string(),
            "oldrc".to_string(),
            "--rc-fake-tty".to_string(),
            format!("--rc-unix={}", socket.display()),
        ];
    }
    #[cfg(any(unix, windows))]
    if is_mpv_bin(bin) {
        return vec![format!("--input-ipc-server={}", socket.display())];
    }
    let _ = socket;
    Vec::new()
}

pub(in crate::player) fn capture_socket_path(
    bin: &str,
    ipc_socket: Option<&Path>,
) -> Option<PathBuf> {
    let supported =
        (is_mpv_bin(bin) && cfg!(any(unix, windows))) || (is_vlc_bin(bin) && cfg!(unix));
    if supported {
        ipc_socket.map(Path::to_path_buf)
    } else {
        None
    }
}

pub(in crate::player) fn ipc_capture_path(
    bin: &str,
    plan: Plan,
    ipc_socket: Option<&Path>,
) -> Option<PathBuf> {
    if matches!(plan, Plan::Print) {
        None
    } else {
        capture_socket_path(bin, ipc_socket)
    }
}
