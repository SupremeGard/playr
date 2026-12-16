//! Shared persistence helper for Vistora service JSON stores.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::dto::ProfileContext;
use super::error::{Result, ServiceError};

/// Write `value` to `path` atomically as pretty JSON plus a trailing
/// newline: profile containment first, then parent creation, then a
/// unique sibling temp file renamed over `path`. `mode` creates
/// the file `0600` on unix for [`crate::util::FileMode::OwnerOnly`]
/// (settings); profile stores pass [`crate::util::FileMode::User`].
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, `ServiceError::Io` when the directory or file cannot be
/// written, or `ServiceError::Json` when serialization fails.
pub(crate) fn save_json_to(
    path: &Path,
    value: &serde_json::Value,
    mode: crate::util::FileMode,
) -> super::error::Result<()> {
    crate::history::ensure_profile_containment(path)
        .map_err(super::error::ServiceError::Containment)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), mode)?;
    Ok(())
}

/// Write `rows` to `path` atomically as a pretty-printed JSON array
/// (see [`save_json_to`]); the profile-store form, created with
/// [`crate::util::FileMode::User`].
///
/// # Errors
/// Those of [`save_json_to`].
pub(crate) fn save_json_array_to(path: &Path, rows: impl IntoIterator<Item = Value>) -> Result<()> {
    save_json_to(
        path,
        &Value::Array(rows.into_iter().collect()),
        crate::util::FileMode::User,
    )
}

/// Load and decode the JSON document at `path`, quarantining a
/// corrupt file instead of overwriting it on the next save.
///
/// `decode` owns the service's top-level shape: it returns `None`
/// for a shape (or format version) the service rejects, and `Some`
/// for an accepted document — individually malformed entries are
/// skipped inside `decode`, so a partially valid file loads without
/// quarantine. A file that exists but is unparseable (invalid
/// UTF-8/JSON, or `decode` rejecting it) is quarantined once via
/// `history::quarantine_corrupt`; a missing or otherwise unreadable
/// file quarantines nothing. Both failure shapes return `None`, so
/// callers fall back to their empty/default value.
pub(crate) fn load_json_from<T>(
    path: &Path,
    decode: impl FnOnce(&Value) -> Option<T>,
) -> Option<T> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| decode(&value))
            .map_or_else(
                || {
                    crate::history::quarantine_corrupt(path);
                    None
                },
                Some,
            ),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            crate::history::quarantine_corrupt(path);
            None
        }
        Err(_) => None,
    }
}

/// Decode a JSON array of strings, skipping non-string elements; `None`
/// when `value` is not an array. Shared by string-list stores and nested
/// string-array fields without imposing a schema on malformed rows.
#[must_use]
pub(crate) fn decode_string_array(value: &Value) -> Option<Vec<String>> {
    let rows = value.as_array()?;
    Some(
        rows.iter()
            .filter_map(Value::as_str)
            .map(ToString::to_string)
            .collect(),
    )
}

/// The `ctx`-scoped path for a sibling file `file_name` (resolved
/// through [`ProfileContext::path`]) after the front-door
/// containment check (issue #51): a symlinked `profiles/<slug>`
/// escaping the state home is refused, so loads through it read
/// nothing and mutations through it write nothing.
///
/// # Errors
/// `ServiceError::Containment` when containment refuses the path.
pub(crate) fn guarded_profile_path(ctx: &ProfileContext, file_name: &str) -> Result<PathBuf> {
    let path = ctx.path(file_name);
    crate::history::validate_profile_containment(&path).map_err(ServiceError::Containment)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::super::error::ServiceError;
    use super::super::{StateHomeGuard, corrupt_backups};
    use super::*;
    use crate::util::FileMode;

    fn decode_strings(value: &Value) -> Option<Vec<String>> {
        decode_string_array(value)
    }

    #[test]
    fn decode_string_array_keeps_only_strings_and_rejects_non_arrays() {
        assert_eq!(
            decode_string_array(&json!([
                "Dune",
                42,
                null,
                true,
                {"id": "x"},
                ["nested"],
                "  ",
                "Sintel"
            ])),
            Some(vec![
                "Dune".to_string(),
                "  ".to_string(),
                "Sintel".to_string()
            ]),
            "non-string elements are skipped; order and whitespace are preserved"
        );
        assert_eq!(
            decode_string_array(&json!(["only", "strings"])),
            Some(vec!["only".to_string(), "strings".to_string()])
        );
        assert_eq!(
            decode_string_array(&json!([42, null, {"x": 1}])),
            Some(Vec::new()),
            "an array with no string elements is still an accepted array"
        );
        assert_eq!(decode_string_array(&json!([])), Some(Vec::new()));
        for non_array in [
            json!("nope"),
            json!(42),
            json!(null),
            json!(true),
            json!({"a": "b"}),
        ] {
            assert_eq!(
                decode_string_array(&non_array),
                None,
                "non-array value must reject the document: {non_array}"
            );
        }
    }

    #[test]
    fn load_json_from_missing_file_is_none_and_creates_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-store-test.json");

        assert_eq!(
            load_json_from(&path, decode_strings),
            None,
            "missing file loads as None"
        );
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn load_json_from_quarantines_corrupt_and_wrong_shape_once() {
        let cases: &[&[u8]] = &[b"\xff\xfe not json {", b"{not json", b"{\"x\": 1}"];
        for garbage in cases {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-store-test.json");
            fs::write(&path, garbage).expect("write corrupt file");

            assert_eq!(
                load_json_from(&path, decode_strings),
                None,
                "corrupt input {garbage:?} loads as None"
            );
            assert!(!path.exists(), "corrupt original must be moved aside");
            let backups = corrupt_backups(dir.path(), "vistora-store-test.json");
            assert_eq!(backups.len(), 1, "exactly one quarantine backup");
            assert_eq!(
                fs::read(&backups[0]).expect("read backup"),
                garbage.to_vec(),
                "quarantine preserves the corrupt bytes"
            );

            // Second load sees a missing file: no further quarantine.
            assert_eq!(load_json_from(&path, decode_strings), None);
            assert_eq!(
                corrupt_backups(dir.path(), "vistora-store-test.json").len(),
                1
            );
        }
    }

    #[test]
    fn load_json_from_partial_array_decodes_without_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-store-test.json");
        fs::write(&path, r#"["a", 42, "b"]"#).expect("write partial array");

        assert_eq!(
            load_json_from(&path, decode_strings),
            Some(vec!["a".to_string(), "b".to_string()]),
            "bad entries are skipped by the decode closure"
        );
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-store-test.json").len(),
            0,
            "partial corruption must not quarantine"
        );
    }

    #[cfg(unix)]
    #[test]
    fn guarded_profile_path_and_save_refuse_symlinked_profile_dir() {
        let dir = tempfile::tempdir().expect("state home tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let profiles = dir.path().join("playr").join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
        let escaped = outside.path().join("vistora-store-test.json");
        fs::write(&escaped, r#"["escaped"]"#).expect("write escaped file");
        let _guard = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));

        let guarded = guarded_profile_path(&ctx, "vistora-store-test.json");
        assert!(
            matches!(guarded, Err(ServiceError::Containment(_))),
            "symlinked profile dir must refuse the guarded path: {guarded:?}"
        );
        let result = save_json_array_to(
            &ctx.path("vistora-store-test.json"),
            [Value::String("x".to_string())],
        );
        assert!(
            matches!(result, Err(ServiceError::Containment(_))),
            "symlinked profile dir must fail save with Containment: {result:?}"
        );
        assert_eq!(
            fs::read_to_string(&escaped).expect("read escaped file"),
            r#"["escaped"]"#,
            "no load or save may escape through the symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_json_to_owner_only_writes_0600_and_round_trips() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-store-test.json");
        save_json_to(&path, &json!({"k": true}), FileMode::OwnerOnly).expect("save");

        assert_eq!(
            fs::metadata(&path).expect("metadata").permissions().mode() & 0o777,
            0o600,
            "owner-only file must be 0600"
        );
        assert_eq!(
            load_json_from(&path, |value| Some(value.clone())),
            Some(json!({"k": true})),
            "saved document loads back unchanged"
        );
    }
}
