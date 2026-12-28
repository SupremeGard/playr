use std::path::Path;

pub(crate) const EXTERNAL_AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "ac3", "aif", "aiff", "ape", "dts", "dtshd", "eac3", "flac", "m4a", "m4b", "mka", "mp3",
    "oga", "ogg", "opus", "thd", "truehd", "wav", "wave", "wma", "wv",
];

#[must_use]
pub(crate) fn external_audio_extension_supported(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|extension| EXTERNAL_AUDIO_EXTENSIONS.contains(&extension.as_str()))
}

pub(crate) fn validate_external_audio_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("audio file path is empty".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("audio file path contains control characters".to_string());
    }
    let metadata = std::fs::metadata(trimmed).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "audio file was not found".to_string()
        } else {
            format!("audio file cannot be read: {error}")
        }
    })?;
    if !metadata.is_file() {
        return Err("audio path is not a regular file".to_string());
    }
    if !external_audio_extension_supported(trimmed) {
        return Err("unsupported audio file format".to_string());
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_audio_path_validation_accepts_supported_files_and_rejects_bad_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let valid = dir.path().join("track.FLAC");
        std::fs::write(&valid, b"audio").expect("write fixture");
        let valid_text = valid.to_string_lossy().into_owned();
        assert_eq!(
            validate_external_audio_path(&format!("  {valid_text}  ")),
            Ok(valid_text)
        );

        let unsupported = dir.path().join("notes.txt");
        std::fs::write(&unsupported, b"text").expect("write unsupported fixture");
        assert_eq!(
            validate_external_audio_path(&unsupported.to_string_lossy()),
            Err("unsupported audio file format".to_string())
        );
        assert_eq!(
            validate_external_audio_path("   "),
            Err("audio file path is empty".to_string())
        );
        assert_eq!(
            validate_external_audio_path("/tmp/does-not-exist-anywhere.mp3"),
            Err("audio file was not found".to_string())
        );
        assert_eq!(
            validate_external_audio_path(&dir.path().to_string_lossy()),
            Err("audio path is not a regular file".to_string())
        );
        assert!(
            validate_external_audio_path("track\u{0000}.mp3")
                .expect_err("control character rejected")
                .contains("control")
        );
        assert!(external_audio_extension_supported("track.mka"));
        assert!(!external_audio_extension_supported("track.txt"));
        assert!(!external_audio_extension_supported("track"));
    }
}
