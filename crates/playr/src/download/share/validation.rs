use std::collections::HashSet;
use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::plan::sha1_hex;
use super::plan::sha1_raw;
use super::{
    BENCODE_MAX_DEPTH, ExportError, SHA1_BYTES, ShareError, TorrentError, TorrentFileEntry,
    TorrentSummary,
};

static EXPORT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

struct DictEntry<'a> {
    key: &'a [u8],
    value: BValue<'a>,
    raw_value: &'a [u8],
}

enum BValue<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<BValue<'a>>),
    Dict(Vec<DictEntry<'a>>),
}

struct BencodeParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BencodeParser<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn peek(&self) -> Result<u8, TorrentError> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| TorrentError::Malformed("unexpected end of input".to_string()))
    }

    fn parse_bytes(&mut self) -> Result<&'a [u8], TorrentError> {
        let start = self.pos;
        while let Some(byte) = self.bytes.get(self.pos).copied() {
            if byte == b':' {
                break;
            }
            if !byte.is_ascii_digit() {
                return Err(TorrentError::Malformed(
                    "byte string length is not numeric".to_string(),
                ));
            }
            self.pos += 1;
        }
        let colon = self.pos;
        if self.bytes.get(colon) != Some(&b':') {
            return Err(TorrentError::Malformed(
                "byte string is missing length separator".to_string(),
            ));
        }
        let length_text = std::str::from_utf8(&self.bytes[start..colon])
            .map_err(|_| TorrentError::Malformed("invalid string length".to_string()))?;
        let length = length_text.parse::<usize>().map_err(|_| {
            TorrentError::Malformed(format!("invalid byte string length {length_text:?}"))
        })?;
        self.pos = colon.saturating_add(1);
        let end = self
            .pos
            .checked_add(length)
            .ok_or_else(|| TorrentError::Malformed("byte string length overflow".to_string()))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| TorrentError::Malformed("byte string exceeds input".to_string()))?;
        self.pos = end;
        Ok(slice)
    }

    fn parse_int(&mut self) -> Result<i64, TorrentError> {
        self.pos += 1;
        let start = self.pos;
        let end = self.bytes[start..]
            .iter()
            .position(|byte| *byte == b'e')
            .map(|offset| start + offset)
            .ok_or_else(|| TorrentError::Malformed("unterminated integer".to_string()))?;
        let text = std::str::from_utf8(&self.bytes[start..end])
            .map_err(|_| TorrentError::Malformed("invalid integer bytes".to_string()))?;
        let value = text
            .parse::<i64>()
            .map_err(|_| TorrentError::Malformed(format!("invalid integer {text:?}")))?;
        self.pos = end + 1;
        Ok(value)
    }

    fn parse_value(&mut self, depth: usize) -> Result<(BValue<'a>, &'a [u8]), TorrentError> {
        if depth > BENCODE_MAX_DEPTH {
            return Err(TorrentError::Malformed(
                "bencode nesting is too deep".to_string(),
            ));
        }
        let start = self.pos;
        let marker = self.peek()?;
        let value = match marker {
            b'i' => BValue::Int(self.parse_int()?),
            b'l' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    if self.peek()? == b'e' {
                        self.pos += 1;
                        break;
                    }
                    let (value, _) = self.parse_value(depth + 1)?;
                    items.push(value);
                }
                BValue::List(items)
            }
            b'd' => {
                self.pos += 1;
                let mut entries = Vec::new();
                loop {
                    if self.peek()? == b'e' {
                        self.pos += 1;
                        break;
                    }
                    if !self.peek()?.is_ascii_digit() {
                        return Err(TorrentError::Malformed(
                            "dictionary key must be a byte string".to_string(),
                        ));
                    }
                    let key = self.parse_bytes()?;
                    let (value, raw_value) = self.parse_value(depth + 1)?;
                    entries.push(DictEntry {
                        key,
                        value,
                        raw_value,
                    });
                }
                BValue::Dict(entries)
            }
            b'0'..=b'9' => BValue::Bytes(self.parse_bytes()?),
            _ => {
                return Err(TorrentError::Malformed(format!(
                    "unexpected byte 0x{marker:02x}"
                )));
            }
        };
        Ok((value, &self.bytes[start..self.pos]))
    }
}

fn dict_entry<'a>(entries: &'a [DictEntry<'a>], key: &[u8]) -> Option<&'a DictEntry<'a>> {
    entries.iter().find(|entry| entry.key == key)
}

fn required_bytes<'a>(
    entries: &'a [DictEntry<'a>],
    key: &[u8],
    field: &'static str,
) -> Result<&'a [u8], TorrentError> {
    match dict_entry(entries, key) {
        Some(DictEntry {
            value: BValue::Bytes(bytes),
            ..
        }) => Ok(bytes),
        Some(_) => Err(TorrentError::InvalidField {
            field,
            detail: "expected a byte string".to_string(),
        }),
        None => Err(TorrentError::MissingField(field)),
    }
}

fn required_non_negative_int(
    entries: &[DictEntry<'_>],
    key: &[u8],
    field: &'static str,
) -> Result<u64, TorrentError> {
    match dict_entry(entries, key) {
        Some(DictEntry {
            value: BValue::Int(value),
            ..
        }) if *value >= 0 => u64::try_from(*value).map_err(|_| TorrentError::InvalidField {
            field,
            detail: "integer out of range".to_string(),
        }),
        Some(DictEntry {
            value: BValue::Int(_),
            ..
        }) => Err(TorrentError::InvalidField {
            field,
            detail: "expected a non-negative integer".to_string(),
        }),
        Some(_) => Err(TorrentError::InvalidField {
            field,
            detail: "expected an integer".to_string(),
        }),
        None => Err(TorrentError::MissingField(field)),
    }
}

fn parse_safe_component(bytes: &[u8], field: &'static str) -> Result<String, TorrentError> {
    let text = std::str::from_utf8(bytes).map_err(|_| TorrentError::InvalidField {
        field,
        detail: "path component is not UTF-8".to_string(),
    })?;
    if text.is_empty()
        || text == "."
        || text == ".."
        || text.contains('/')
        || text.contains('\\')
        || text.contains('\0')
    {
        return Err(TorrentError::InvalidField {
            field,
            detail: format!("unsafe path component {text:?}"),
        });
    }
    Ok(text.to_string())
}

fn parse_root_entries(bytes: &[u8]) -> Result<Vec<DictEntry<'_>>, TorrentError> {
    let mut parser = BencodeParser::new(bytes);
    let (root, _) = parser.parse_value(0)?;
    if parser.pos != bytes.len() {
        return Err(TorrentError::Malformed(
            "trailing bytes after torrent dictionary".to_string(),
        ));
    }
    let BValue::Dict(root_entries) = root else {
        return Err(TorrentError::Malformed(
            "torrent root is not a dictionary".to_string(),
        ));
    };
    Ok(root_entries)
}

struct ValidatedInfo<'a> {
    name: String,
    piece_length: u32,
    pieces: &'a [u8],
}

fn validate_info_header<'a>(
    info_entries: &'a [DictEntry<'a>],
) -> Result<ValidatedInfo<'a>, TorrentError> {
    let name_bytes = required_bytes(info_entries, b"name", "name")?;
    let name = parse_safe_component(name_bytes, "name")?;
    let piece_length_u64 =
        required_non_negative_int(info_entries, b"piece length", "piece length")?;
    let piece_length = u32::try_from(piece_length_u64).map_err(|_| TorrentError::InvalidField {
        field: "piece length",
        detail: "piece length exceeds u32".to_string(),
    })?;
    if piece_length == 0 {
        return Err(TorrentError::InvalidField {
            field: "piece length",
            detail: "must be positive".to_string(),
        });
    }
    let pieces = required_bytes(info_entries, b"pieces", "pieces")?;
    if pieces.len() % SHA1_BYTES != 0 {
        return Err(TorrentError::InvalidField {
            field: "pieces",
            detail: "hash bytes are not a multiple of 20".to_string(),
        });
    }
    Ok(ValidatedInfo {
        name,
        piece_length,
        pieces,
    })
}

struct ParsedContent {
    total_length: u64,
    files: Vec<TorrentFileEntry>,
}

fn parse_file_path(file_entries: &[DictEntry<'_>]) -> Result<String, TorrentError> {
    let BValue::List(path_parts) = &dict_entry(file_entries, b"path")
        .ok_or(TorrentError::MissingField("files.path"))?
        .value
    else {
        return Err(TorrentError::InvalidField {
            field: "files.path",
            detail: "expected a list".to_string(),
        });
    };
    if path_parts.is_empty() {
        return Err(TorrentError::InvalidField {
            field: "files.path",
            detail: "path list is empty".to_string(),
        });
    }
    let mut parts = Vec::with_capacity(path_parts.len());
    for part in path_parts {
        let BValue::Bytes(part_bytes) = part else {
            return Err(TorrentError::InvalidField {
                field: "files.path",
                detail: "path component is not a byte string".to_string(),
            });
        };
        parts.push(parse_safe_component(part_bytes, "files.path")?);
    }
    Ok(parts.join("/"))
}

fn parse_file_entry(
    entry: &BValue<'_>,
    seen: &mut HashSet<String>,
) -> Result<(TorrentFileEntry, u64), TorrentError> {
    let BValue::Dict(file_entries) = entry else {
        return Err(TorrentError::InvalidField {
            field: "files",
            detail: "file entry is not a dictionary".to_string(),
        });
    };
    let file_length = required_non_negative_int(file_entries, b"length", "files.length")?;
    let relative_path = parse_file_path(file_entries)?;
    if !seen.insert(relative_path.clone()) {
        return Err(TorrentError::InvalidField {
            field: "files.path",
            detail: format!("duplicate file path {relative_path:?}"),
        });
    }
    Ok((
        TorrentFileEntry {
            relative_path,
            length: file_length,
        },
        file_length,
    ))
}

fn parse_multi_file_content(
    files_list_entry: &DictEntry<'_>,
) -> Result<ParsedContent, TorrentError> {
    let BValue::List(entries) = &files_list_entry.value else {
        return Err(TorrentError::InvalidField {
            field: "files",
            detail: "expected a list".to_string(),
        });
    };
    if entries.is_empty() {
        return Err(TorrentError::InvalidField {
            field: "files",
            detail: "must not be empty".to_string(),
        });
    }
    let mut seen = HashSet::new();
    let mut total_length = 0_u64;
    let mut files = Vec::new();
    for entry in entries {
        let (file, file_length) = parse_file_entry(entry, &mut seen)?;
        total_length =
            total_length
                .checked_add(file_length)
                .ok_or_else(|| TorrentError::InvalidField {
                    field: "length",
                    detail: "total length overflow".to_string(),
                })?;
        files.push(file);
    }
    Ok(ParsedContent {
        total_length,
        files,
    })
}

fn parse_torrent_content(
    info_entries: &[DictEntry<'_>],
    name: &str,
) -> Result<ParsedContent, TorrentError> {
    let length_entry = dict_entry(info_entries, b"length");
    let files_entry = dict_entry(info_entries, b"files");
    match (length_entry, files_entry) {
        (Some(_), Some(_)) => Err(TorrentError::InvalidField {
            field: "info",
            detail: "has both single-file length and multi-file list".to_string(),
        }),
        (Some(_), None) => {
            let length = required_non_negative_int(info_entries, b"length", "length")?;
            Ok(ParsedContent {
                total_length: length,
                files: vec![TorrentFileEntry {
                    relative_path: name.to_string(),
                    length,
                }],
            })
        }
        (None, Some(files_list_entry)) => parse_multi_file_content(files_list_entry),
        (None, None) => Err(TorrentError::MissingField("length")),
    }
}

fn validate_piece_counts(
    pieces: &[u8],
    total_length: u64,
    piece_length: u32,
) -> Result<u32, TorrentError> {
    let expected_pieces =
        u32::try_from(total_length.div_ceil(u64::from(piece_length))).map_err(|_| {
            TorrentError::InvalidField {
                field: "pieces",
                detail: "piece count exceeds u32".to_string(),
            }
        })?;
    let actual_pieces =
        u32::try_from(pieces.len() / SHA1_BYTES).map_err(|_| TorrentError::InvalidField {
            field: "pieces",
            detail: "piece hash count exceeds u32".to_string(),
        })?;
    if actual_pieces != expected_pieces {
        if actual_pieces == expected_pieces.saturating_add(1)
            && pieces.get(pieces.len().saturating_sub(SHA1_BYTES)..) == Some(&sha1_raw(b"")[..])
        {
            return Err(TorrentError::TrailingEmptyPiece {
                expected: expected_pieces,
                actual: actual_pieces,
            });
        }
        return Err(TorrentError::PieceCountMismatch {
            expected: expected_pieces,
            actual: actual_pieces,
        });
    }
    Ok(actual_pieces)
}

/// Validate torrent bytes and extract the infohash and piece plan.
///
/// Rejects trailing empty pieces (the librqbit `create_torrent` quirk) and any
/// piece count that does not match the content length and piece length.
///
/// # Errors
///
/// Returns a [`TorrentError`] for malformed bencode, missing or invalid fields,
/// unsafe paths, trailing empty pieces, or piece-count mismatches.
pub fn validate_torrent_bytes(bytes: &[u8]) -> Result<TorrentSummary, TorrentError> {
    let root_entries = parse_root_entries(bytes)?;
    let info_entry =
        dict_entry(&root_entries, b"info").ok_or(TorrentError::MissingField("info"))?;
    let BValue::Dict(info_entries) = &info_entry.value else {
        return Err(TorrentError::InvalidField {
            field: "info",
            detail: "expected a dictionary".to_string(),
        });
    };
    let ValidatedInfo {
        name,
        piece_length,
        pieces,
    } = validate_info_header(info_entries)?;
    let content = parse_torrent_content(info_entries, &name)?;
    if content.total_length == 0 {
        return Err(TorrentError::InvalidField {
            field: "length",
            detail: "torrent content length is zero".to_string(),
        });
    }
    let piece_count = validate_piece_counts(pieces, content.total_length, piece_length)?;
    Ok(TorrentSummary {
        info_hash: sha1_hex(info_entry.raw_value),
        name,
        piece_length,
        total_length: content.total_length,
        piece_count,
        files: content.files,
    })
}

struct ExportTarget<'a> {
    file_name: &'a str,
    parent: &'a Path,
}

fn validate_export_destination(destination: &Path) -> Result<ExportTarget<'_>, ExportError> {
    if !destination.is_absolute() {
        return Err(ExportError::NotAbsolute(destination.to_path_buf()));
    }
    if destination
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(ExportError::UnsafePath(destination.to_path_buf()));
    }
    let Some(file_name) = destination
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
    else {
        return Err(ExportError::UnsafePath(destination.to_path_buf()));
    };
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| ExportError::UnsafePath(destination.to_path_buf()))?;
    let parent_metadata = match fs::symlink_metadata(parent) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ExportError::ParentMissing(parent.to_path_buf()));
        }
        Err(source) => {
            return Err(ExportError::Io {
                path: destination.to_path_buf(),
                source,
            });
        }
    };
    if parent_metadata.file_type().is_symlink() {
        return Err(ExportError::ParentSymlink(parent.to_path_buf()));
    }
    if !parent_metadata.is_dir() {
        return Err(ExportError::ParentNotDirectory(parent.to_path_buf()));
    }
    if fs::symlink_metadata(destination).is_ok() {
        return Err(ExportError::AlreadyExists(destination.to_path_buf()));
    }
    Ok(ExportTarget { file_name, parent })
}

fn create_export_temp(
    target: &ExportTarget<'_>,
    destination: &Path,
) -> Result<(PathBuf, fs::File), ExportError> {
    for _ in 0..16 {
        let seq = EXPORT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = target.parent.join(format!(
            ".{}.tmp-{}-{seq}",
            target.file_name,
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(source) => {
                return Err(ExportError::Io {
                    path: destination.to_path_buf(),
                    source,
                });
            }
        }
    }
    Err(ExportError::Io {
        path: destination.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique export temp file",
        ),
    })
}

fn remove_export_temp(temp_path: &Path) {
    if let Err(error) = fs::remove_file(temp_path) {
        tracing::debug!(path = %temp_path.display(), %error, "could not remove export temp");
    }
}

/// Export validated torrent bytes to a new path without overwriting existing content.
///
/// The destination must be an absolute path with no `..` components, an
/// existing non-symlink parent directory, and a path that does not exist yet
/// (including dangling symlinks). Bytes are written to a unique sibling temp
/// file and linked into place so an existing destination is never replaced.
///
/// # Errors
///
/// Returns an [`ExportError`] for invalid torrent bytes, untrusted or existing
/// destinations, missing/non-directory/symlink parents, or write failures.
pub fn export_torrent_bytes(destination: &Path, bytes: &[u8]) -> Result<(), ExportError> {
    let _summary = validate_torrent_bytes(bytes)?;
    let target = validate_export_destination(destination)?;
    let (temp_path, mut file) = create_export_temp(&target, destination)?;
    let write_result = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(source) = write_result {
        remove_export_temp(&temp_path);
        return Err(ExportError::Io {
            path: destination.to_path_buf(),
            source,
        });
    }
    if let Err(source) = fs::hard_link(&temp_path, destination) {
        remove_export_temp(&temp_path);
        return if source.kind() == std::io::ErrorKind::AlreadyExists {
            Err(ExportError::AlreadyExists(destination.to_path_buf()))
        } else {
            Err(ExportError::Io {
                path: destination.to_path_buf(),
                source,
            })
        };
    }
    remove_export_temp(&temp_path);
    if let Err(source) = crate::util::sync_parent_dir(destination) {
        return Err(ExportError::Io {
            path: destination.to_path_buf(),
            source,
        });
    }
    Ok(())
}

fn verify_torrent_seed_files(
    summary: &TorrentSummary,
    output_folder: &Path,
) -> Result<(), ShareError> {
    let folder_metadata = super::plan::inspect(output_folder)?;
    if folder_metadata.file_type().is_symlink() {
        return Err(ShareError::Symlink {
            path: output_folder.to_path_buf(),
        });
    }
    if !folder_metadata.is_dir() {
        return Err(ShareError::NotRegular {
            path: output_folder.to_path_buf(),
        });
    }
    for file in &summary.files {
        let parts: Vec<&str> = file.relative_path.split('/').collect();
        let Some((last, parents)) = parts.split_last() else {
            return Err(ShareError::ContentChanged(format!(
                "torrent file path is empty for {}",
                file.relative_path
            )));
        };
        if last.is_empty() || *last == "." || *last == ".." {
            return Err(ShareError::ContentChanged(format!(
                "unsafe torrent file path {}",
                file.relative_path
            )));
        }
        let mut current = output_folder.to_path_buf();
        for parent in parents {
            if parent.is_empty() || *parent == "." || *parent == ".." {
                return Err(ShareError::ContentChanged(format!(
                    "unsafe torrent file path {}",
                    file.relative_path
                )));
            }
            current.push(parent);
            let metadata = super::plan::inspect(&current)?;
            if metadata.file_type().is_symlink() {
                return Err(ShareError::Symlink { path: current });
            }
            if !metadata.is_dir() {
                return Err(ShareError::NotRegular { path: current });
            }
        }
        current.push(last);
        let metadata = super::plan::inspect(&current)?;
        if metadata.file_type().is_symlink() {
            return Err(ShareError::Symlink { path: current });
        }
        if !metadata.is_file() {
            return Err(ShareError::NotRegular { path: current });
        }
        if metadata.len() != file.length {
            return Err(ShareError::ContentChanged(format!(
                "{} has {} bytes, expected {}",
                current.display(),
                metadata.len(),
                file.length
            )));
        }
    }
    Ok(())
}

/// Validate stored `.torrent` bytes and every file they reference under `output_folder`.
///
/// This is the eligibility check before offering or starting a stored-torrent
/// seed: the plan must be valid, every torrent file must exist as a regular
/// file with the expected length, and no path component may be a symlink.
///
/// # Errors
///
/// Returns a [`ShareError`] for invalid torrent bytes, missing files (such as
/// removed unselected placeholders), symlinks, non-regular paths, or size
/// mismatches.
pub fn inspect_seedable_torrent(
    torrent_bytes: &[u8],
    output_folder: &Path,
) -> Result<TorrentSummary, ShareError> {
    let summary = validate_torrent_bytes(torrent_bytes)?;
    verify_torrent_seed_files(&summary, output_folder)?;
    Ok(summary)
}
