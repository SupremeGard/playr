use std::path::Path;

use crate::error::{Error, Result};

pub(crate) const DISK_HEADROOM_BYTES: u64 = 512 * 1024 * 1024;

/// Total bytes required for a video payload, optional subtitle, and headroom.
#[must_use]
pub const fn required_bytes(video_len: u64, subtitle_len: u64) -> u64 {
    video_len
        .saturating_add(subtitle_len)
        .saturating_add(DISK_HEADROOM_BYTES)
}

#[must_use]
pub(crate) const fn has_space(available: u64, required: u64) -> bool {
    available >= required
}

pub(crate) fn check_space(path: &Path, required_bytes: u64, available_bytes: u64) -> Result<()> {
    if has_space(available_bytes, required_bytes) {
        Ok(())
    } else {
        Err(Error::InsufficientDiskSpace {
            path: path.to_path_buf(),
            required_bytes,
            available_bytes,
        })
    }
}

/// Check that `path` has at least `required_bytes` free.
///
/// # Errors
///
/// Returns [`Error::InsufficientDiskSpace`] when space is short or
/// [`Error::TorrentFailed`] when free space cannot be queried.
pub fn ensure_space_for(path: &Path, required_bytes: u64) -> Result<()> {
    let available = fs4::available_space(path).map_err(|source| Error::TorrentFailed {
        detail: format!(
            "could not check free disk space at {}: {source}",
            path.display()
        ),
    })?;
    check_space(path, required_bytes, available)
}

#[cfg(test)]
mod tests {
    use std::process::ExitCode;

    use super::*;
    use crate::EXIT_FAILURE;

    #[test]
    fn required_bytes_adds_video_subtitle_and_headroom_with_saturating_adds() {
        assert_eq!(DISK_HEADROOM_BYTES, 512 * 1024 * 1024);
        assert_eq!(required_bytes(1_000, 250), 1_250 + DISK_HEADROOM_BYTES);
        assert_eq!(required_bytes(1_000, 0), 1_000 + DISK_HEADROOM_BYTES);
        assert_eq!(required_bytes(u64::MAX, 1), u64::MAX);
        assert_eq!(required_bytes(1, u64::MAX), u64::MAX);
        assert_eq!(required_bytes(u64::MAX - DISK_HEADROOM_BYTES, 1), u64::MAX);
    }

    #[test]
    fn space_fit_boundary_allows_exact_required_and_rejects_one_byte_short() {
        let path = Path::new("/tmp/playr-session");
        assert!(has_space(100, 100));
        assert!(!has_space(99, 100));
        assert!(check_space(path, 100, 100).is_ok());

        let error = check_space(path, 100, 99).expect_err("one byte short must fail");
        match &error {
            Error::InsufficientDiskSpace {
                path: reported,
                required_bytes,
                available_bytes,
            } => {
                assert_eq!(reported, path);
                assert_eq!(*required_bytes, 100);
                assert_eq!(*available_bytes, 99);
            }
            other => panic!("expected InsufficientDiskSpace, got {other:?}"),
        }
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    }

    #[test]
    fn ensure_space_for_reads_real_filesystem_and_reports_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        ensure_space_for(dir.path(), 0).expect("zero required always fits");

        let error = ensure_space_for(dir.path(), u64::MAX)
            .expect_err("u64::MAX required cannot fit on a real filesystem");
        match &error {
            Error::InsufficientDiskSpace {
                path,
                required_bytes,
                available_bytes,
            } => {
                assert_eq!(path, dir.path());
                assert_eq!(*required_bytes, u64::MAX);
                assert!(*available_bytes < *required_bytes);
            }
            other => panic!("expected InsufficientDiskSpace, got {other:?}"),
        }
        assert!(!error.is_usage());
    }

    #[test]
    fn ensure_space_for_fails_closed_when_free_space_query_fails() {
        // Windows free-space lookup can resolve a missing child path through
        // its existing parent and succeed, so it needs an invalid empty path.
        #[cfg(windows)]
        let error = ensure_space_for(Path::new(""), 1).expect_err("invalid path must fail closed");
        #[cfg(not(windows))]
        let error = {
            let dir = tempfile::tempdir().expect("tempdir");
            let missing = dir.path().join("does-not-exist");
            ensure_space_for(&missing, 1).expect_err("missing path must fail closed")
        };
        assert!(!error.is_usage());
        assert!(matches!(error, Error::TorrentFailed { .. }), "{error:?}");
        assert!(error.to_string().contains("free disk space"), "{error}");
    }
}
