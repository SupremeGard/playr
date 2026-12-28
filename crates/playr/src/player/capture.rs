mod args;
mod mpv;
#[cfg(any(unix, windows, test))]
mod parse;
mod path;
#[cfg(test)]
mod tests;
mod vlc;
mod watcher;

pub(super) use args::{capture_args, capture_socket_path, ipc_capture_path};
pub(crate) use mpv::IpcWatcher;
#[cfg(any(unix, test))]
pub(crate) use parse::parse_rc_time;
#[cfg(any(unix, windows, test))]
pub(crate) use parse::parse_time_pos_event;
pub(super) use path::default_ipc_socket_path;
pub(crate) use path::{cleanup_ipc_session_dir, cleanup_ipc_socket};
pub(crate) use vlc::VlcRcWatcher;
pub(crate) use watcher::PositionWatcher;
