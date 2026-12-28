use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use sha1_smol::Sha1;

use super::validation::validate_torrent_bytes;
use super::{
    MAX_DEFAULT_PIECE_LENGTH, MAX_SHARE_PIECE_LENGTH, MIN_DEFAULT_PIECE_LENGTH, PIECE_LENGTH_STEP,
    READ_BUFFER_BYTES, SHA1_BYTES, ShareError, ShareFile, ShareOptions, SharePlan,
};

pub(super) struct InfoSpec<'a> {
    pub(super) name: &'a str,
    pub(super) piece_length: u32,
    pub(super) total_length: u64,
    pub(super) single_file: bool,
    pub(super) files: &'a [ShareFile],
    pub(super) pieces: &'a [u8],
}

pub(super) fn sha1_raw(bytes: &[u8]) -> [u8; SHA1_BYTES] {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hasher.digest().bytes()
}

pub(super) fn sha1_hex(bytes: &[u8]) -> String {
    let digest = sha1_raw(bytes);
    let mut out = String::with_capacity(SHA1_BYTES * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Trackers embedded in new shares for the active discovery mode.
///
/// Public sharing includes the fallback tracker list so a copied magnet can
/// reach peers; local-only sharing embeds no public trackers.
#[must_use]
pub fn share_trackers_for_mode(mode: crate::torrent::discovery::DiscoveryMode) -> Vec<String> {
    if mode.is_local() {
        return Vec::new();
    }
    crate::torrent::trackers::fallback_trackers()
        .iter()
        .map(|tracker| (*tracker).to_string())
        .collect()
}

/// Format a magnet link from name, infohash, and trackers.
#[must_use]
pub fn format_magnet(name: &str, info_hash: &str, trackers: &[String]) -> String {
    let mut magnet = format!(
        "magnet:?xt=urn:btih:{info_hash}&dn={}",
        crate::search::percent_encode(name, false)
    );
    for tracker in trackers {
        magnet.push_str("&tr=");
        magnet.push_str(&crate::search::percent_encode(tracker, false));
    }
    magnet
}

fn validate_share_name(name: &str, path: &Path) -> Result<(), ShareError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(ShareError::UnsafeName {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn validate_relative_component(
    component: &std::ffi::OsStr,
    path: &Path,
) -> Result<String, ShareError> {
    let Some(text) = component.to_str() else {
        return Err(ShareError::UnsafeName {
            path: path.to_path_buf(),
        });
    };
    if text.is_empty()
        || text == "."
        || text == ".."
        || text.contains('/')
        || text.contains('\\')
        || text.contains('\0')
    {
        return Err(ShareError::UnsafeName {
            path: path.to_path_buf(),
        });
    }
    Ok(text.to_string())
}

pub(super) fn inspect(path: &Path) -> Result<fs::Metadata, ShareError> {
    fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            ShareError::Missing {
                path: path.to_path_buf(),
            }
        } else {
            ShareError::Inspect {
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

fn collect_directory_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<ShareFile>,
) -> Result<(), ShareError> {
    let entries = fs::read_dir(dir).map_err(|source| ShareError::Inspect {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut entries =
        entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| ShareError::Inspect {
                path: dir.to_path_buf(),
                source,
            })?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let metadata = inspect(&path)?;
        if metadata.file_type().is_symlink() {
            return Err(ShareError::Symlink { path });
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|_| ShareError::UnsafeName { path: path.clone() })?
            .to_path_buf();
        for component in relative.components() {
            let Component::Normal(component) = component else {
                return Err(ShareError::UnsafeName { path: path.clone() });
            };
            let _ = validate_relative_component(component, &path)?;
        }
        if metadata.is_dir() {
            collect_directory_files(root, &path, out)?;
        } else if metadata.is_file() {
            out.push(ShareFile {
                relative_path: relative,
                source_path: path,
                length: metadata.len(),
            });
        } else {
            return Err(ShareError::NotRegular { path });
        }
    }
    Ok(())
}

pub(super) fn choose_default_piece_length(total_length: u64) -> u32 {
    let target = (total_length / PIECE_LENGTH_STEP).max(1);
    let mut piece = MIN_DEFAULT_PIECE_LENGTH;
    while piece < MAX_DEFAULT_PIECE_LENGTH && u64::from(piece) < target {
        piece = piece.saturating_mul(2);
    }
    piece
}

pub(super) fn hash_files(
    files: &[(PathBuf, u64)],
    piece_length: u32,
) -> Result<(Vec<[u8; SHA1_BYTES]>, u64), ShareError> {
    let mut pieces = Vec::<[u8; SHA1_BYTES]>::new();
    let mut hasher = Sha1::new();
    let mut piece_remaining = piece_length;
    let mut piece_has_bytes = false;
    let mut total_read = 0_u64;
    let mut buffer = vec![0_u8; READ_BUFFER_BYTES];
    for (path, expected_len) in files {
        let mut file = fs::File::open(path).map_err(|source| ShareError::Read {
            path: path.clone(),
            source,
        })?;
        let mut file_read = 0_u64;
        loop {
            let read = file.read(&mut buffer).map_err(|source| ShareError::Read {
                path: path.clone(),
                source,
            })?;
            if read == 0 {
                break;
            }
            file_read = file_read.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
            let mut offset = 0_usize;
            while offset < read {
                let available = read - offset;
                let take = available.min(piece_remaining as usize);
                hasher.update(&buffer[offset..offset + take]);
                piece_has_bytes = true;
                piece_remaining =
                    piece_remaining.saturating_sub(u32::try_from(take).unwrap_or(u32::MAX));
                offset += take;
                if piece_remaining == 0 {
                    pieces.push(hasher.digest().bytes());
                    hasher = Sha1::new();
                    piece_remaining = piece_length;
                    piece_has_bytes = false;
                }
            }
        }
        if file_read != *expected_len {
            return Err(ShareError::ContentChanged(format!(
                "{} changed size while hashing ({file_read} bytes read, {} expected)",
                path.display(),
                expected_len
            )));
        }
        total_read = total_read.saturating_add(file_read);
    }
    if piece_has_bytes {
        pieces.push(hasher.digest().bytes());
    }
    Ok((pieces, total_read))
}

pub(super) fn verify_source_files(
    source: &Path,
    single_file: bool,
    files: &[(PathBuf, u64)],
) -> Result<(), ShareError> {
    if single_file {
        let metadata = inspect(source)?;
        if metadata.file_type().is_symlink() {
            return Err(ShareError::Symlink {
                path: source.to_path_buf(),
            });
        }
        if !metadata.is_file() {
            return Err(ShareError::NotRegular {
                path: source.to_path_buf(),
            });
        }
    } else {
        let metadata = inspect(source)?;
        if metadata.file_type().is_symlink() {
            return Err(ShareError::Symlink {
                path: source.to_path_buf(),
            });
        }
        if !metadata.is_dir() {
            return Err(ShareError::NotRegular {
                path: source.to_path_buf(),
            });
        }
    }
    for (path, expected_len) in files {
        let metadata = inspect(path)?;
        if metadata.file_type().is_symlink() {
            return Err(ShareError::Symlink { path: path.clone() });
        }
        if !metadata.is_file() {
            return Err(ShareError::NotRegular { path: path.clone() });
        }
        if metadata.len() != *expected_len {
            return Err(ShareError::ContentChanged(format!(
                "{} changed size ({} bytes, {} expected)",
                path.display(),
                metadata.len(),
                expected_len
            )));
        }
    }
    Ok(())
}

pub(super) fn bencode_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

pub(super) fn bencode_str(out: &mut Vec<u8>, text: &str) {
    bencode_bytes(out, text.as_bytes());
}

pub(super) fn bencode_uint(out: &mut Vec<u8>, value: u64) {
    out.push(b'i');
    out.extend_from_slice(value.to_string().as_bytes());
    out.push(b'e');
}

pub(super) fn encode_info(spec: &InfoSpec<'_>) -> Result<Vec<u8>, ShareError> {
    let mut out = Vec::new();
    out.push(b'd');
    if spec.single_file {
        out.extend_from_slice(b"6:length");
        bencode_uint(&mut out, spec.total_length);
        out.extend_from_slice(b"4:name");
        bencode_str(&mut out, spec.name);
        out.extend_from_slice(b"12:piece length");
        bencode_uint(&mut out, u64::from(spec.piece_length));
        out.extend_from_slice(b"6:pieces");
        bencode_bytes(&mut out, spec.pieces);
    } else {
        out.extend_from_slice(b"5:files");
        out.push(b'l');
        for file in spec.files {
            out.push(b'd');
            out.extend_from_slice(b"6:length");
            bencode_uint(&mut out, file.length);
            out.extend_from_slice(b"4:path");
            out.push(b'l');
            for component in file.relative_path.components() {
                let Component::Normal(component) = component else {
                    return Err(ShareError::UnsafeName {
                        path: file.source_path.clone(),
                    });
                };
                let text = validate_relative_component(component, &file.source_path)?;
                bencode_str(&mut out, &text);
            }
            out.push(b'e');
            out.push(b'e');
        }
        out.push(b'e');
        out.extend_from_slice(b"4:name");
        bencode_str(&mut out, spec.name);
        out.extend_from_slice(b"12:piece length");
        bencode_uint(&mut out, u64::from(spec.piece_length));
        out.extend_from_slice(b"6:pieces");
        bencode_bytes(&mut out, spec.pieces);
    }
    out.push(b'e');
    Ok(out)
}

pub(super) fn encode_torrent(info_bytes: &[u8], trackers: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'd');
    if let Some(first) = trackers.first() {
        out.extend_from_slice(b"8:announce");
        bencode_str(&mut out, first);
    }
    if !trackers.is_empty() {
        out.extend_from_slice(b"13:announce-list");
        out.push(b'l');
        for tracker in trackers {
            out.push(b'l');
            bencode_str(&mut out, tracker);
            out.push(b'e');
        }
        out.push(b'e');
    }
    out.extend_from_slice(b"8:encoding");
    bencode_str(&mut out, "UTF-8");
    out.extend_from_slice(b"4:info");
    out.extend_from_slice(info_bytes);
    out.push(b'e');
    out
}

struct PlannedSource {
    absolute: PathBuf,
    name: String,
    single_file: bool,
    output_folder: PathBuf,
    files: Vec<ShareFile>,
}

fn resolve_planned_source(source: &Path) -> Result<PlannedSource, ShareError> {
    let absolute = std::path::absolute(source).map_err(|source_error| ShareError::Inspect {
        path: source.to_path_buf(),
        source: source_error,
    })?;
    let metadata = inspect(&absolute)?;
    if metadata.file_type().is_symlink() {
        return Err(ShareError::Symlink { path: absolute });
    }
    let name = absolute
        .file_name()
        .ok_or_else(|| ShareError::UnsafeName {
            path: absolute.clone(),
        })?
        .to_str()
        .ok_or_else(|| ShareError::UnsafeName {
            path: absolute.clone(),
        })?
        .to_string();
    validate_share_name(&name, &absolute)?;
    let mut files = Vec::new();
    let (single_file, output_folder) = if metadata.is_file() {
        let relative = PathBuf::from(&name);
        for component in relative.components() {
            let Component::Normal(component) = component else {
                return Err(ShareError::UnsafeName {
                    path: absolute.clone(),
                });
            };
            let _ = validate_relative_component(component, &absolute)?;
        }
        files.push(ShareFile {
            relative_path: relative,
            source_path: absolute.clone(),
            length: metadata.len(),
        });
        let parent = absolute
            .parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
        (true, parent)
    } else if metadata.is_dir() {
        collect_directory_files(&absolute, &absolute, &mut files)?;
        (false, absolute.clone())
    } else {
        return Err(ShareError::NotRegular { path: absolute });
    };
    if files.is_empty() {
        return Err(ShareError::EmptySource);
    }
    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(PlannedSource {
        absolute,
        name,
        single_file,
        output_folder,
        files,
    })
}

fn normalize_trackers(trackers: &[String]) -> Vec<String> {
    let mut unique = Vec::new();
    for tracker in trackers {
        let trimmed = tracker.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !unique.iter().any(|existing| existing == trimmed) {
            unique.push(trimmed.to_string());
        }
    }
    unique
}

fn hash_plan_pieces(
    files: &[ShareFile],
    piece_length: u32,
    total_length: u64,
) -> Result<(Vec<[u8; SHA1_BYTES]>, Vec<u8>), ShareError> {
    let hash_inputs: Vec<(PathBuf, u64)> = files
        .iter()
        .map(|file| (file.source_path.clone(), file.length))
        .collect();
    let (pieces, hashed_total) = hash_files(&hash_inputs, piece_length)?;
    if hashed_total != total_length {
        return Err(ShareError::ContentChanged(format!(
            "hashed {hashed_total} bytes, expected {total_length}"
        )));
    }
    let expected_pieces = total_length.div_ceil(u64::from(piece_length));
    if u64::try_from(pieces.len()).unwrap_or(u64::MAX) != expected_pieces {
        return Err(ShareError::ContentChanged(format!(
            "computed {} pieces, expected {expected_pieces}",
            pieces.len()
        )));
    }
    let mut pieces_raw = Vec::with_capacity(pieces.len() * SHA1_BYTES);
    for piece in &pieces {
        pieces_raw.extend_from_slice(piece);
    }
    Ok((pieces, pieces_raw))
}

/// Build a deterministic, verified torrent plan for a file or folder.
///
/// Nothing is written to the source folder during planning. The returned plan
/// contains the piece hashes, infohash, magnet, and `.torrent` bytes.
///
/// # Errors
///
/// Returns a [`ShareError`] for missing paths, symlinks, special files,
/// invalid names, empty sources, invalid piece lengths, or read failures.
pub fn build_share_plan(source: &Path, options: &ShareOptions) -> Result<SharePlan, ShareError> {
    let source = resolve_planned_source(source)?;
    let total_length = source.files.iter().try_fold(0_u64, |total, file| {
        total
            .checked_add(file.length)
            .ok_or_else(|| ShareError::ContentChanged("share size overflowed".to_string()))
    })?;
    if total_length == 0 {
        return Err(ShareError::EmptySource);
    }
    let piece_length = options
        .piece_length
        .unwrap_or_else(|| choose_default_piece_length(total_length));
    if piece_length == 0 || piece_length > MAX_SHARE_PIECE_LENGTH {
        return Err(ShareError::InvalidPieceLength(piece_length));
    }
    let trackers = normalize_trackers(&options.trackers);
    let (pieces, pieces_raw) = hash_plan_pieces(&source.files, piece_length, total_length)?;
    let info_bytes = encode_info(&InfoSpec {
        name: &source.name,
        piece_length,
        total_length,
        single_file: source.single_file,
        files: &source.files,
        pieces: &pieces_raw,
    })?;
    let info_hash = sha1_hex(&info_bytes);
    let torrent_bytes = encode_torrent(&info_bytes, &trackers);
    let magnet = format_magnet(&source.name, &info_hash, &trackers);
    let plan = SharePlan {
        name: source.name,
        source: source.absolute,
        output_folder: source.output_folder,
        single_file: source.single_file,
        files: source.files,
        total_length,
        piece_length,
        pieces,
        info_hash,
        trackers,
        magnet,
        torrent_bytes,
    };
    let summary = validate_torrent_bytes(&plan.torrent_bytes).map_err(|error| {
        ShareError::ContentChanged(format!("generated torrent failed validation: {error}"))
    })?;
    if summary.info_hash != plan.info_hash
        || summary.total_length != plan.total_length
        || summary.piece_count != u32::try_from(plan.pieces.len()).unwrap_or(u32::MAX)
    {
        return Err(ShareError::ContentChanged(
            "generated torrent summary disagrees with the plan".to_string(),
        ));
    }
    Ok(plan)
}
