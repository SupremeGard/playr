use std::path::Path;

pub(crate) fn write_new_private_file(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(contents.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

pub(crate) fn is_managed_temp_path(path: &Path) -> bool {
    path.parent() == Some(std::env::temp_dir().as_path())
}

pub(crate) fn cleanup_managed_temp_file(path: &Path, failure_message: &'static str) {
    if !is_managed_temp_path(path) {
        return;
    }
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(
            ?error,
            path = %path.display(),
            "{failure_message}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{cleanup_managed_temp_file, is_managed_temp_path, write_new_private_file};

    fn unique_temp_path(label: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "playr-player-temp-{label}-{}-{stamp}.tmp",
            std::process::id()
        ))
    }

    #[test]
    fn managed_temp_path_must_be_a_direct_child_of_process_temp_dir() {
        let direct = unique_temp_path("direct");
        assert!(is_managed_temp_path(&direct));
        assert!(
            !is_managed_temp_path(std::path::Path::new("playr-player-temp-relative.tmp")),
            "relative paths are not managed temp paths"
        );

        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!is_managed_temp_path(&dir.path().join("nested.tmp")));
    }

    #[test]
    fn cleanup_removes_managed_temp_file_and_skips_missing_or_unmanaged() {
        let managed = unique_temp_path("cleanup");
        write_new_private_file(&managed, "temp").expect("write managed temp file");
        cleanup_managed_temp_file(&managed, "test cleanup failed");
        assert!(!managed.exists(), "managed temp file removed");
        cleanup_managed_temp_file(&managed, "test cleanup failed");

        let dir = tempfile::tempdir().expect("tempdir");
        let outside = dir.path().join("outside.tmp");
        write_new_private_file(&outside, "outside").expect("write outside file");
        cleanup_managed_temp_file(&outside, "test cleanup failed");
        assert!(outside.exists(), "cleanup refuses unmanaged paths");
    }
}
