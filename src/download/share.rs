use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use sha1_smol::Sha1;

#[cfg(feature = "embedded-torrent")]
use std::net::SocketAddr;
#[cfg(feature = "embedded-torrent")]
use std::num::NonZeroU32;
#[cfg(feature = "embedded-torrent")]
use std::sync::atomic::{AtomicBool, AtomicU32};
#[cfg(feature = "embedded-torrent")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "embedded-torrent")]
use std::thread::JoinHandle;
#[cfg(feature = "embedded-torrent")]
use std::time::{Duration, Instant};

#[cfg(feature = "embedded-torrent")]
use crate::embedded::TorrentDiscoveryConfig;
#[cfg(feature = "embedded-torrent")]
use crate::embedded::VpnPolicy;

const PIECE_LENGTH_STEP: u64 = 1024;
const MIN_DEFAULT_PIECE_LENGTH: u32 = 16 * 1024;
const MAX_DEFAULT_PIECE_LENGTH: u32 = 4 * 1024 * 1024;
const MAX_SHARE_PIECE_LENGTH: u32 = 16 * 1024 * 1024;
const READ_BUFFER_BYTES: usize = 64 * 1024;
const BENCODE_MAX_DEPTH: usize = 24;
const SHA1_BYTES: usize = 20;

static EXPORT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Upload/download rate-limit step in bytes per second (256 KiB/s).
pub const RATE_LIMIT_STEP_BPS: u32 = 256 * 1024;
/// Maximum configurable rate limit in bytes per second (32 MiB/s).
pub const MAX_RATE_LIMIT_BPS: u32 = 32 * 1024 * 1024;
/// Number of positive rate-limit steps up to [`MAX_RATE_LIMIT_BPS`].
pub const RATE_LIMIT_STEPS: u32 = MAX_RATE_LIMIT_BPS / RATE_LIMIT_STEP_BPS;

/// Settings policy for seeding completed torrent downloads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SeedingPolicy {
    /// Ask after completion; stay stopped until the user answers (default).
    #[default]
    Ask,
    /// Keep completed downloads seeding automatically.
    Seed,
    /// Stop seeding when a download completes.
    Stop,
}

/// What the engine should do when a completed download finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedingDecision {
    /// Continue seeding immediately.
    Seed,
    /// Stop seeding and keep the files.
    Stop,
    /// Stop seeding and show the seeding prompt.
    Prompt,
}

impl SeedingPolicy {
    /// Stable lowercase label used in persisted settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Seed => "seed",
            Self::Stop => "stop",
        }
    }

    /// Parse a persisted or environment policy label.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("ask") {
            Some(Self::Ask)
        } else if trimmed.eq_ignore_ascii_case("seed") {
            Some(Self::Seed)
        } else if trimmed.eq_ignore_ascii_case("stop") {
            Some(Self::Stop)
        } else {
            None
        }
    }

    /// Resolve the policy into the engine action after completion.
    #[must_use]
    pub const fn decision(self) -> SeedingDecision {
        match self {
            Self::Ask => SeedingDecision::Prompt,
            Self::Seed => SeedingDecision::Seed,
            Self::Stop => SeedingDecision::Stop,
        }
    }
}

impl std::fmt::Display for SeedingPolicy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Sanitize a persisted rate limit to 0 (unlimited) or a positive step.
#[must_use]
pub const fn sanitize_rate_limit_bps(bps: u32) -> u32 {
    if bps == 0 {
        return 0;
    }
    let step = (bps.saturating_add(RATE_LIMIT_STEP_BPS / 2)) / RATE_LIMIT_STEP_BPS;
    let step = if step < 1 {
        1
    } else if step > RATE_LIMIT_STEPS {
        RATE_LIMIT_STEPS
    } else {
        step
    };
    step * RATE_LIMIT_STEP_BPS
}

/// Step index in `0..=RATE_LIMIT_STEPS`; index 0 means unlimited.
#[must_use]
pub const fn rate_limit_step(bps: u32) -> u32 {
    sanitize_rate_limit_bps(bps) / RATE_LIMIT_STEP_BPS
}

/// Bytes per second for a step index.
#[must_use]
pub const fn rate_limit_from_step(step: u32) -> u32 {
    let clamped = if step > RATE_LIMIT_STEPS {
        RATE_LIMIT_STEPS
    } else {
        step
    };
    clamped * RATE_LIMIT_STEP_BPS
}

/// Move one slider step up or down; step 0 is unlimited.
#[must_use]
pub const fn adjust_rate_limit_bps(bps: u32, increase: bool) -> u32 {
    let step = rate_limit_step(bps);
    if increase {
        if step >= RATE_LIMIT_STEPS {
            MAX_RATE_LIMIT_BPS
        } else {
            rate_limit_from_step(step + 1)
        }
    } else if step <= 1 {
        0
    } else {
        rate_limit_from_step(step - 1)
    }
}

/// Error raised while planning or verifying a share.
#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    /// The source path does not exist.
    #[error("share source does not exist: {path}")]
    Missing {
        /// Missing path.
        path: PathBuf,
    },
    /// A source path could not be inspected.
    #[error("could not inspect share source {path}: {source}")]
    Inspect {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// A symbolic link was found in the source tree.
    #[error("refusing to share symbolic link: {path}")]
    Symlink {
        /// Symlink path.
        path: PathBuf,
    },
    /// A source entry is a device, socket, FIFO, or other non-regular path.
    #[error("refusing to share non-regular path: {path}")]
    NotRegular {
        /// Unsupported path.
        path: PathBuf,
    },
    /// A source path name is empty, non-UTF-8, or contains an unsafe component.
    #[error("refusing to share path with unsafe name: {path}")]
    UnsafeName {
        /// Rejected path.
        path: PathBuf,
    },
    /// The source has zero bytes of content.
    #[error("share source has no data")]
    EmptySource,
    /// The requested piece length is zero or above the supported maximum.
    #[error("invalid piece length: {0}")]
    InvalidPieceLength(u32),
    /// A source file could not be read.
    #[error("could not read share file {path}: {source}")]
    Read {
        /// File that failed.
        path: PathBuf,
        /// Underlying I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// Files changed between planning and verification.
    #[error("share content changed after planning: {0}")]
    ContentChanged(String),
    /// The embedded torrent engine is unavailable in this build.
    #[error("embedded torrent engine is unavailable")]
    EngineDisabled,
    /// The embedded torrent engine rejected the share or seed session.
    #[error("torrent engine failed: {0}")]
    Engine(String),
    /// The torrent bytes are invalid.
    #[error("invalid torrent: {0}")]
    InvalidTorrent(#[from] TorrentError),
}

/// Error raised while validating bencoded torrent bytes.
#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    /// The byte stream is not valid bencode.
    #[error("invalid bencode: {0}")]
    Malformed(String),
    /// The torrent is missing a required field.
    #[error("torrent is missing required field \"{0}\"")]
    MissingField(&'static str),
    /// A field has an invalid type or value.
    #[error("torrent field \"{field}\" is invalid: {detail}")]
    InvalidField {
        /// Field name.
        field: &'static str,
        /// Failure detail.
        detail: String,
    },
    /// The piece hash count does not match the content length and piece length.
    #[error("torrent has {actual} pieces but content requires {expected}")]
    PieceCountMismatch {
        /// Expected piece count.
        expected: u32,
        /// Actual piece hash count.
        actual: u32,
    },
    /// The torrent carries an extra empty SHA-1 piece at the end.
    #[error("torrent has a trailing empty piece: {actual} hashes for {expected} pieces")]
    TrailingEmptyPiece {
        /// Expected piece count.
        expected: u32,
        /// Actual piece hash count including the empty piece.
        actual: u32,
    },
}

/// Error raised while exporting a torrent file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The bytes are not a valid torrent.
    #[error("invalid torrent data: {0}")]
    InvalidTorrent(#[from] TorrentError),
    /// Export paths must be absolute.
    #[error("export path must be absolute: {0}")]
    NotAbsolute(PathBuf),
    /// The export path has an unsafe component or no file name.
    #[error("refusing untrusted export path: {0}")]
    UnsafePath(PathBuf),
    /// A file already exists at the destination.
    #[error("refusing to overwrite existing file: {0}")]
    AlreadyExists(PathBuf),
    /// The destination parent directory does not exist.
    #[error("export parent directory does not exist: {0}")]
    ParentMissing(PathBuf),
    /// The destination parent is not a directory.
    #[error("export parent is not a directory: {0}")]
    ParentNotDirectory(PathBuf),
    /// The destination parent is a symbolic link.
    #[error("export parent is a symbolic link: {0}")]
    ParentSymlink(PathBuf),
    /// The atomic export write failed.
    #[error("could not export torrent to {path}: {source}")]
    Io {
        /// Destination path.
        path: PathBuf,
        /// Underlying failure.
        #[source]
        source: std::io::Error,
    },
}

/// Options for deterministic torrent creation.
#[derive(Debug, Clone, Default)]
pub struct ShareOptions {
    /// Explicit piece length in bytes; omitted picks a deterministic default.
    pub piece_length: Option<u32>,
    /// Trackers embedded in the torrent and magnet.
    pub trackers: Vec<String>,
}

/// One planned file inside a share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareFile {
    relative_path: PathBuf,
    source_path: PathBuf,
    length: u64,
}

impl ShareFile {
    /// Path relative to the torrent root (or the file name for single-file shares).
    #[must_use]
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    /// Original source path on disk.
    #[must_use]
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    /// File length in bytes.
    #[must_use]
    pub const fn length(&self) -> u64 {
        self.length
    }
}

/// A verified torrent plan ready to seed or export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharePlan {
    name: String,
    source: PathBuf,
    output_folder: PathBuf,
    single_file: bool,
    files: Vec<ShareFile>,
    total_length: u64,
    piece_length: u32,
    pieces: Vec<[u8; SHA1_BYTES]>,
    info_hash: String,
    trackers: Vec<String>,
    magnet: String,
    torrent_bytes: Vec<u8>,
}

impl SharePlan {
    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Original shared file or folder path.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Folder librqbit writes relative paths under; the source itself for
    /// directory shares, the parent folder for single-file shares.
    #[must_use]
    pub fn output_folder(&self) -> &Path {
        &self.output_folder
    }

    /// Planned files in deterministic torrent order.
    #[must_use]
    pub fn files(&self) -> &[ShareFile] {
        &self.files
    }

    /// Total content length in bytes.
    #[must_use]
    pub const fn total_length(&self) -> u64 {
        self.total_length
    }

    /// Piece length in bytes.
    #[must_use]
    pub const fn piece_length(&self) -> u32 {
        self.piece_length
    }

    /// Raw SHA-1 piece hashes.
    #[must_use]
    pub fn pieces(&self) -> &[[u8; SHA1_BYTES]] {
        &self.pieces
    }

    /// Lowercase hex v1 infohash.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Magnet link copied by the UI.
    #[must_use]
    pub fn magnet(&self) -> &str {
        &self.magnet
    }

    /// Bencoded `.torrent` bytes.
    #[must_use]
    pub fn torrent_bytes(&self) -> &[u8] {
        &self.torrent_bytes
    }

    /// Tracker list embedded in the torrent.
    #[must_use]
    pub fn trackers(&self) -> &[String] {
        &self.trackers
    }

    /// Re-read the source files and verify the piece hashes still match.
    ///
    /// # Errors
    ///
    /// Returns a [`ShareError`] if a source entry became a symlink, a
    /// non-regular file, a different length, or different content.
    pub fn verify(&self) -> Result<(), ShareError> {
        verify_source_files(
            self.source.as_path(),
            self.single_file,
            &self
                .files
                .iter()
                .map(|file| (file.source_path.clone(), file.length))
                .collect::<Vec<_>>(),
        )?;
        let (pieces, total) = hash_files(
            &self
                .files
                .iter()
                .map(|file| (file.source_path.clone(), file.length))
                .collect::<Vec<_>>(),
            self.piece_length,
        )?;
        if total != self.total_length || pieces != self.pieces {
            return Err(ShareError::ContentChanged(
                "source piece hashes no longer match the share plan".to_string(),
            ));
        }
        let summary = validate_torrent_bytes(&self.torrent_bytes).map_err(|error| {
            ShareError::ContentChanged(format!("generated torrent failed validation: {error}"))
        })?;
        if summary.info_hash != self.info_hash
            || summary.total_length != self.total_length
            || summary.piece_count != u32::try_from(self.pieces.len()).unwrap_or(u32::MAX)
        {
            return Err(ShareError::ContentChanged(
                "torrent summary no longer matches the share plan".to_string(),
            ));
        }
        Ok(())
    }
}

/// Summary of a validated torrent file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentSummary {
    info_hash: String,
    name: String,
    piece_length: u32,
    total_length: u64,
    piece_count: u32,
    files: Vec<TorrentFileEntry>,
}

/// One file entry parsed from a torrent's `info` dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentFileEntry {
    relative_path: String,
    length: u64,
}

impl TorrentFileEntry {
    /// Slash-separated relative path inside the torrent.
    #[must_use]
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    /// File length in bytes.
    #[must_use]
    pub const fn length(&self) -> u64 {
        self.length
    }
}

impl TorrentSummary {
    /// Lowercase hex v1 infohash computed from the raw `info` dictionary.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Piece length in bytes.
    #[must_use]
    pub const fn piece_length(&self) -> u32 {
        self.piece_length
    }

    /// Total content length in bytes.
    #[must_use]
    pub const fn total_length(&self) -> u64 {
        self.total_length
    }

    /// Number of pieces.
    #[must_use]
    pub const fn piece_count(&self) -> u32 {
        self.piece_count
    }

    /// Files in torrent order.
    #[must_use]
    pub fn files(&self) -> &[TorrentFileEntry] {
        &self.files
    }
}

fn sha1_raw(bytes: &[u8]) -> [u8; SHA1_BYTES] {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hasher.digest().bytes()
}

fn sha1_hex(bytes: &[u8]) -> String {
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

fn inspect(path: &Path) -> Result<fs::Metadata, ShareError> {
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

fn choose_default_piece_length(total_length: u64) -> u32 {
    let target = (total_length / PIECE_LENGTH_STEP).max(1);
    let mut piece = MIN_DEFAULT_PIECE_LENGTH;
    while piece < MAX_DEFAULT_PIECE_LENGTH && u64::from(piece) < target {
        piece = piece.saturating_mul(2);
    }
    piece
}

fn hash_files(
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

fn verify_source_files(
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

fn bencode_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

fn bencode_str(out: &mut Vec<u8>, text: &str) {
    bencode_bytes(out, text.as_bytes());
}

fn bencode_uint(out: &mut Vec<u8>, value: u64) {
    out.push(b'i');
    out.extend_from_slice(value.to_string().as_bytes());
    out.push(b'e');
}

fn encode_info(
    name: &str,
    piece_length: u32,
    total_length: u64,
    single_file: bool,
    files: &[ShareFile],
    pieces: &[u8],
) -> Result<Vec<u8>, ShareError> {
    let mut out = Vec::new();
    out.push(b'd');
    if single_file {
        out.extend_from_slice(b"6:length");
        bencode_uint(&mut out, total_length);
        out.extend_from_slice(b"4:name");
        bencode_str(&mut out, name);
        out.extend_from_slice(b"12:piece length");
        bencode_uint(&mut out, u64::from(piece_length));
        out.extend_from_slice(b"6:pieces");
        bencode_bytes(&mut out, pieces);
    } else {
        out.extend_from_slice(b"5:files");
        out.push(b'l');
        for file in files {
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
        bencode_str(&mut out, name);
        out.extend_from_slice(b"12:piece length");
        bencode_uint(&mut out, u64::from(piece_length));
        out.extend_from_slice(b"6:pieces");
        bencode_bytes(&mut out, pieces);
    }
    out.push(b'e');
    Ok(out)
}

fn encode_torrent(info_bytes: &[u8], trackers: &[String]) -> Vec<u8> {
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

/// Build a deterministic, verified torrent plan for a file or folder.
///
/// Nothing is written to the source folder during planning. The returned plan
/// contains the piece hashes, infohash, magnet, and `.torrent` bytes.
///
/// # Errors
///
/// Returns a [`ShareError`] for missing paths, symlinks, special files,
/// invalid names, empty sources, invalid piece lengths, or read failures.
#[expect(
    clippy::too_many_lines,
    reason = "share planning walks, validates, hashes, encodes, and self-validates one plan in a single boundary function"
)]
pub fn build_share_plan(source: &Path, options: &ShareOptions) -> Result<SharePlan, ShareError> {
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
    let total_length = files.iter().try_fold(0_u64, |total, file| {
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
    let mut trackers = Vec::new();
    for tracker in &options.trackers {
        let trimmed = tracker.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trackers.iter().any(|existing| existing == trimmed) {
            trackers.push(trimmed.to_string());
        }
    }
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
    let info_bytes = encode_info(
        &name,
        piece_length,
        total_length,
        single_file,
        &files,
        &pieces_raw,
    )?;
    let info_hash = sha1_hex(&info_bytes);
    let torrent_bytes = encode_torrent(&info_bytes, &trackers);
    let magnet = format_magnet(&name, &info_hash, &trackers);
    let plan = SharePlan {
        name,
        source: absolute,
        output_folder,
        single_file,
        files,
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

/// Validate torrent bytes and extract the infohash and piece plan.
///
/// Rejects trailing empty pieces (the librqbit `create_torrent` quirk) and any
/// piece count that does not match the content length and piece length.
///
/// # Errors
///
/// Returns a [`TorrentError`] for malformed bencode, missing or invalid fields,
/// unsafe paths, trailing empty pieces, or piece-count mismatches.
#[expect(
    clippy::too_many_lines,
    reason = "torrent validation parses bencode, checks path safety, piece counts, and trailing-empty-piece quirk in one boundary function"
)]
pub fn validate_torrent_bytes(bytes: &[u8]) -> Result<TorrentSummary, TorrentError> {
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
    let info_entry =
        dict_entry(&root_entries, b"info").ok_or(TorrentError::MissingField("info"))?;
    let BValue::Dict(info_entries) = &info_entry.value else {
        return Err(TorrentError::InvalidField {
            field: "info",
            detail: "expected a dictionary".to_string(),
        });
    };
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
    let length_entry = dict_entry(info_entries, b"length");
    let files_entry = dict_entry(info_entries, b"files");
    let mut total_length = 0_u64;
    let mut files = Vec::new();
    match (length_entry, files_entry) {
        (Some(_), Some(_)) => {
            return Err(TorrentError::InvalidField {
                field: "info",
                detail: "has both single-file length and multi-file list".to_string(),
            });
        }
        (Some(_), None) => {
            let length = required_non_negative_int(info_entries, b"length", "length")?;
            total_length = length;
            files.push(TorrentFileEntry {
                relative_path: name.clone(),
                length,
            });
        }
        (None, Some(files_list_entry)) => {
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
            let mut seen = std::collections::HashSet::new();
            for entry in entries {
                let BValue::Dict(file_entries) = entry else {
                    return Err(TorrentError::InvalidField {
                        field: "files",
                        detail: "file entry is not a dictionary".to_string(),
                    });
                };
                let file_length =
                    required_non_negative_int(file_entries, b"length", "files.length")?;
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
                let relative_path = parts.join("/");
                if !seen.insert(relative_path.clone()) {
                    return Err(TorrentError::InvalidField {
                        field: "files.path",
                        detail: format!("duplicate file path {relative_path:?}"),
                    });
                }
                total_length = total_length.checked_add(file_length).ok_or_else(|| {
                    TorrentError::InvalidField {
                        field: "length",
                        detail: "total length overflow".to_string(),
                    }
                })?;
                files.push(TorrentFileEntry {
                    relative_path,
                    length: file_length,
                });
            }
        }
        (None, None) => return Err(TorrentError::MissingField("length")),
    }
    if total_length == 0 {
        return Err(TorrentError::InvalidField {
            field: "length",
            detail: "torrent content length is zero".to_string(),
        });
    }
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
    Ok(TorrentSummary {
        info_hash: sha1_hex(info_entry.raw_value),
        name,
        piece_length,
        total_length,
        piece_count: actual_pieces,
        files,
    })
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
#[expect(
    clippy::too_many_lines,
    reason = "atomic export validates torrent, destination path, parent, existing target, temp write, link, and cleanup in one boundary function"
)]
pub fn export_torrent_bytes(destination: &Path, bytes: &[u8]) -> Result<(), ExportError> {
    let _summary = validate_torrent_bytes(bytes)?;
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
    let mut temp = None;
    for _ in 0..16 {
        let seq = EXPORT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temp = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(source) => {
                return Err(ExportError::Io {
                    path: destination.to_path_buf(),
                    source,
                });
            }
        }
    }
    let Some((temp_path, mut file)) = temp else {
        return Err(ExportError::Io {
            path: destination.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "could not allocate a unique export temp file",
            ),
        });
    };
    let write_result = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(source) = write_result {
        if let Err(cleanup) = fs::remove_file(&temp_path) {
            tracing::debug!(path = %temp_path.display(), error = %cleanup, "could not remove export temp");
        }
        return Err(ExportError::Io {
            path: destination.to_path_buf(),
            source,
        });
    }
    if let Err(source) = fs::hard_link(&temp_path, destination) {
        if let Err(cleanup) = fs::remove_file(&temp_path) {
            tracing::debug!(path = %temp_path.display(), error = %cleanup, "could not remove export temp");
        }
        return if source.kind() == std::io::ErrorKind::AlreadyExists {
            Err(ExportError::AlreadyExists(destination.to_path_buf()))
        } else {
            Err(ExportError::Io {
                path: destination.to_path_buf(),
                source,
            })
        };
    }
    if let Err(source) = fs::remove_file(&temp_path) {
        tracing::debug!(path = %temp_path.display(), error = %source, "could not remove export temp");
    }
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
    let folder_metadata = inspect(output_folder)?;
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
            let metadata = inspect(&current)?;
            if metadata.file_type().is_symlink() {
                return Err(ShareError::Symlink { path: current });
            }
            if !metadata.is_dir() {
                return Err(ShareError::NotRegular { path: current });
            }
        }
        current.push(last);
        let metadata = inspect(&current)?;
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

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Observable state of an in-place share or seed.
pub enum ShareState {
    /// Pieces are being verified before any announce.
    Checking,
    /// Verified and actively seeding.
    Seeding,
    /// Seeding is paused by the caller.
    Paused,
    /// Sharing failed.
    Failed,
    /// Sharing stopped cleanly.
    Stopped,
}

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone, PartialEq, Eq)]
/// Snapshot of share/seed progress and upload telemetry.
pub struct ShareProgress {
    /// Current share lifecycle state.
    pub state: ShareState,
    /// Total content bytes.
    pub total_bytes: u64,
    /// Bytes verified against piece hashes.
    pub verified_bytes: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Connected peers, when the engine reports them.
    pub peers: Option<usize>,
    /// Failure detail when the state is [`ShareState::Failed`].
    pub error: Option<String>,
}

#[cfg(feature = "embedded-torrent")]
impl ShareProgress {
    const fn checking(total_bytes: u64, verified_bytes: u64) -> Self {
        Self {
            state: ShareState::Checking,
            total_bytes,
            verified_bytes,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: None,
        }
    }
}

#[cfg(feature = "embedded-torrent")]
/// Options for starting an in-place share or stored-torrent seed.
#[derive(Debug, Clone)]
pub struct ShareStartOptions<'a> {
    /// Discovery and persistent network-state configuration.
    pub discovery: TorrentDiscoveryConfig,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy.
    pub vpn_policy: VpnPolicy,
    /// Initial peers for explicit local transfers.
    pub initial_peers: Option<&'a [SocketAddr]>,
    /// Download rate limit in bytes per second.
    pub download_limit_bps: Option<u32>,
    /// Upload rate limit in bytes per second.
    pub upload_limit_bps: Option<u32>,
}

#[cfg(feature = "embedded-torrent")]
struct ShareShared {
    progress: Mutex<ShareProgress>,
    paused: AtomicBool,
    stop: AtomicBool,
    download_limit: AtomicU32,
    upload_limit: AtomicU32,
    listen_addr: Mutex<Option<SocketAddr>>,
}

#[cfg(feature = "embedded-torrent")]
impl ShareShared {
    fn new(total_bytes: u64, options: &ShareStartOptions<'_>) -> Self {
        Self {
            progress: Mutex::new(ShareProgress::checking(total_bytes, 0)),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            download_limit: AtomicU32::new(options.download_limit_bps.unwrap_or(0)),
            upload_limit: AtomicU32::new(options.upload_limit_bps.unwrap_or(0)),
            listen_addr: Mutex::new(None),
        }
    }

    fn snapshot(&self) -> ShareProgress {
        self.progress
            .lock()
            .expect("share progress lock poisoned")
            .clone()
    }

    fn set_progress(&self, progress: ShareProgress) {
        *self.progress.lock().expect("share progress lock poisoned") = progress;
    }

    fn set_checking(&self, verified_bytes: u64, total_bytes: u64) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.state = ShareState::Checking;
        progress.total_bytes = total_bytes;
        progress.verified_bytes = verified_bytes.min(total_bytes);
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = None;
    }

    fn set_verified_total(&self, total_bytes: u64) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.total_bytes = total_bytes;
        progress.verified_bytes = total_bytes;
    }

    fn fail(&self, detail: impl AsRef<str>) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.state = ShareState::Failed;
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = Some(detail.as_ref().to_string());
    }

    fn mark_stopped(&self) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        if progress.state != ShareState::Failed {
            progress.state = ShareState::Stopped;
        }
        progress.upload_bps = 0;
        progress.peers = None;
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn pause_requested(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    fn limits(&self) -> (Option<NonZeroU32>, Option<NonZeroU32>) {
        let download = NonZeroU32::new(self.download_limit.load(Ordering::SeqCst));
        let upload = NonZeroU32::new(self.upload_limit.load(Ordering::SeqCst));
        (download, upload)
    }
}

#[cfg(feature = "embedded-torrent")]
/// Handle to an in-place share or stored-torrent seed worker.
pub struct TorrentShareHandle {
    shared: Arc<ShareShared>,
    share_name: String,
    source: PathBuf,
    output_folder: PathBuf,
    info_hash: String,
    magnet: String,
    torrent_bytes: Vec<u8>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[cfg(feature = "embedded-torrent")]
impl TorrentShareHandle {
    /// Snapshot the latest share progress and upload telemetry.
    #[must_use]
    pub fn progress(&self) -> ShareProgress {
        self.shared.snapshot()
    }

    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.share_name
    }

    /// Original shared path (or the seeded output folder for stored torrents).
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Output folder used by the engine for relative paths.
    #[must_use]
    pub fn output_folder(&self) -> &Path {
        &self.output_folder
    }

    /// Lowercase hex v1 infohash.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Magnet link copied by the UI.
    #[must_use]
    pub fn magnet(&self) -> &str {
        &self.magnet
    }

    /// Bencoded `.torrent` bytes for this share.
    #[must_use]
    pub fn torrent_bytes(&self) -> Vec<u8> {
        self.torrent_bytes.clone()
    }

    /// Bound listen address once the session has started.
    ///
    /// # Panics
    ///
    /// Panics only if the internal listen-address lock was poisoned.
    #[must_use]
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        *self
            .shared
            .listen_addr
            .lock()
            .expect("share listen address lock poisoned")
    }

    /// Pause seeding.
    ///
    /// # Panics
    ///
    /// Panics only if the internal progress lock was poisoned.
    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::SeqCst);
        let mut progress = self
            .shared
            .progress
            .lock()
            .expect("share progress lock poisoned");
        if progress.state == ShareState::Seeding {
            progress.state = ShareState::Paused;
            progress.upload_bps = 0;
        }
    }

    /// Resume paused seeding.
    pub fn resume(&self) {
        self.shared.paused.store(false, Ordering::SeqCst);
    }

    /// Update live rate limits; `None` or zero means unlimited.
    pub fn set_limits(&self, download_limit_bps: Option<u32>, upload_limit_bps: Option<u32>) {
        self.shared.download_limit.store(
            download_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
        self.shared.upload_limit.store(
            upload_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
    }

    /// Stop seeding, preserve source files, and join the worker.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.join_worker();
    }

    fn join_worker(&self) {
        let worker = self
            .worker
            .lock()
            .expect("share worker lock poisoned")
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

#[cfg(feature = "embedded-torrent")]
impl Drop for TorrentShareHandle {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.join_worker();
    }
}

#[cfg(feature = "embedded-torrent")]
struct ShareWorkerParams {
    name: String,
    source: PathBuf,
    info_hash: String,
    magnet: String,
    output_folder: PathBuf,
    expected_files: Vec<(PathBuf, u64)>,
    total_bytes: u64,
    torrent_bytes: Vec<u8>,
    discovery: TorrentDiscoveryConfig,
    vpn_iface: Option<String>,
    vpn_policy: VpnPolicy,
    initial_peers: Vec<SocketAddr>,
}

#[cfg(feature = "embedded-torrent")]
fn delta_bps(delta_bytes: u64, elapsed: Duration) -> u64 {
    if delta_bytes == 0 {
        return 0;
    }
    let nanos = elapsed.as_nanos().max(1);
    let bps = u128::from(delta_bytes).saturating_mul(1_000_000_000) / nanos;
    u64::try_from(bps).unwrap_or(u64::MAX)
}

#[cfg(feature = "embedded-torrent")]
fn start_share_worker(
    params: ShareWorkerParams,
    shared: Arc<ShareShared>,
) -> Result<TorrentShareHandle, ShareError> {
    crate::embedded::ensure_vpn(params.vpn_iface.as_deref(), params.vpn_policy)
        .map_err(|error| ShareError::Engine(format!("VPN gate failed: {error}")))?;
    let worker_name = format!(
        "playr-torrent-share-{}",
        params
            .info_hash
            .get(..8)
            .unwrap_or(params.info_hash.as_str())
    );
    let output_folder = params.output_folder.clone();
    let handle = TorrentShareHandle {
        shared,
        share_name: params.name.clone(),
        source: params.source.clone(),
        output_folder: params.output_folder.clone(),
        info_hash: params.info_hash.clone(),
        magnet: params.magnet.clone(),
        torrent_bytes: params.torrent_bytes.clone(),
        worker: Mutex::new(None),
    };
    let worker_shared = Arc::clone(&handle.shared);
    let worker = std::thread::Builder::new()
        .name(worker_name)
        .spawn(move || run_share_worker(&worker_shared, &params))
        .map_err(|source| ShareError::Inspect {
            path: output_folder,
            source,
        })?;
    *handle.worker.lock().expect("share worker lock poisoned") = Some(worker);
    Ok(handle)
}

#[cfg(feature = "embedded-torrent")]
/// Start seeding an already-planned source in place.
///
/// # Errors
///
/// Returns a [`ShareError`] for VPN refusal, invalid source layout, or worker
/// startup failures. Engine failures surface through [`TorrentShareHandle::progress`].
pub fn start_share(
    plan: &SharePlan,
    options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    verify_source_files(
        &plan.source,
        plan.single_file,
        &plan
            .files
            .iter()
            .map(|file| (file.source_path.clone(), file.length))
            .collect::<Vec<_>>(),
    )?;
    let expected_files = plan
        .files
        .iter()
        .map(|file| (file.source_path.clone(), file.length))
        .collect();
    let shared = Arc::new(ShareShared::new(plan.total_length, options));
    let params = ShareWorkerParams {
        name: plan.name.clone(),
        source: plan.source.clone(),
        info_hash: plan.info_hash.clone(),
        magnet: plan.magnet.clone(),
        output_folder: plan.output_folder.clone(),
        expected_files,
        total_bytes: plan.total_length,
        torrent_bytes: plan.torrent_bytes.clone(),
        discovery: options.discovery.clone(),
        vpn_iface: options.vpn_iface.map(ToOwned::to_owned),
        vpn_policy: options.vpn_policy,
        initial_peers: options
            .initial_peers
            .map_or_else(Vec::new, <[SocketAddr]>::to_vec),
    };
    start_share_worker(params, shared)
}

#[cfg(feature = "embedded-torrent")]
/// Seed an existing folder from stored `.torrent` bytes (completed downloads).
///
/// # Errors
///
/// Returns a [`ShareError`] for invalid torrent bytes, a missing/non-directory
/// output folder, VPN refusal, or worker startup failures.
pub fn start_torrent_seed(
    torrent_bytes: &[u8],
    output_folder: &Path,
    options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    let summary = inspect_seedable_torrent(torrent_bytes, output_folder)?;
    let expected_files = summary
        .files
        .iter()
        .map(|file| {
            let mut path = output_folder.to_path_buf();
            for component in file.relative_path.split('/') {
                path.push(component);
            }
            (path, file.length)
        })
        .collect::<Vec<_>>();
    let magnet = format_magnet(&summary.name, &summary.info_hash, &[]);
    let shared = Arc::new(ShareShared::new(summary.total_length, options));
    let params = ShareWorkerParams {
        name: summary.name.clone(),
        source: output_folder.to_path_buf(),
        info_hash: summary.info_hash.clone(),
        magnet: magnet.clone(),
        output_folder: output_folder.to_path_buf(),
        expected_files,
        total_bytes: summary.total_length,
        torrent_bytes: torrent_bytes.to_vec(),
        discovery: options.discovery.clone(),
        vpn_iface: options.vpn_iface.map(ToOwned::to_owned),
        vpn_policy: options.vpn_policy,
        initial_peers: options
            .initial_peers
            .map_or_else(Vec::new, <[SocketAddr]>::to_vec),
    };
    start_share_worker(params, shared)
}

#[cfg(feature = "embedded-torrent")]
struct ShareRateTracker {
    time: Instant,
    uploaded: u64,
}

#[cfg(feature = "embedded-torrent")]
impl ShareRateTracker {
    fn new() -> Self {
        Self {
            time: Instant::now(),
            uploaded: 0,
        }
    }

    fn reset_time(&mut self) {
        self.time = Instant::now();
    }

    fn sample(&mut self, uploaded: u64, paused: bool) -> u64 {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.time);
        let rate = if paused {
            0
        } else {
            let delta = uploaded.saturating_sub(self.uploaded);
            delta_bps(delta, elapsed)
        };
        if elapsed >= Duration::from_millis(100) {
            self.time = now;
            self.uploaded = uploaded;
        }
        rate
    }
}

#[cfg(feature = "embedded-torrent")]
fn apply_session_limits(
    session: &Arc<librqbit::Session>,
    limits: (Option<NonZeroU32>, Option<NonZeroU32>),
) {
    session.ratelimits.set_download_bps(limits.0);
    session.ratelimits.set_upload_bps(limits.1);
}

#[cfg(feature = "embedded-torrent")]
fn fail_and_cleanup(
    shared: &ShareShared,
    runtime: tokio::runtime::Runtime,
    handle: tokio::runtime::Handle,
    session: Arc<librqbit::Session>,
    torrent: Option<Arc<librqbit::ManagedTorrent>>,
    session_dir: &Path,
    detail: impl AsRef<str>,
) {
    let detail = detail.as_ref();
    tracing::debug!(detail, "share worker failed");
    shared.fail(detail);
    crate::embedded::stop_torrent_session(&handle, &session);
    drop(torrent);
    drop(session);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
}

#[cfg(feature = "embedded-torrent")]
#[expect(
    clippy::too_many_lines,
    reason = "share worker owns the single session lifecycle: verify, announce, pause/resume, limits, cleanup"
)]
fn run_share_worker(shared: &ShareShared, params: &ShareWorkerParams) {
    use librqbit::{AddTorrent, AddTorrentOptions};

    let (runtime, handle, session_dir) =
        match crate::embedded::create_download_runtime(&params.info_hash) {
            Ok(resources) => resources,
            Err(error) => {
                shared.fail(error.to_string());
                return;
            }
        };
    for (path, expected_len) in &params.expected_files {
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                fail_before_session(
                    shared,
                    runtime,
                    handle,
                    &session_dir,
                    format!("could not inspect source {}: {error}", path.display()),
                );
                return;
            }
        };
        if metadata.file_type().is_symlink() {
            fail_before_session(
                shared,
                runtime,
                handle,
                &session_dir,
                format!("refusing to seed symbolic link {}", path.display()),
            );
            return;
        }
        if !metadata.is_file() || metadata.len() != *expected_len {
            fail_before_session(
                shared,
                runtime,
                handle,
                &session_dir,
                format!("source file changed before seeding: {}", path.display()),
            );
            return;
        }
    }
    let session = match handle.block_on(crate::embedded::create_download_session(
        &session_dir,
        &params.discovery,
        &params.magnet,
    )) {
        Ok(session) => session,
        Err(error) => {
            fail_before_session(shared, runtime, handle, &session_dir, error.to_string());
            return;
        }
    };
    if let Some(addr) = session.listen_addr() {
        *shared
            .listen_addr
            .lock()
            .expect("share listen address lock poisoned") = Some(addr);
    }
    apply_session_limits(&session, shared.limits());
    let initial_peers =
        crate::embedded::filter_initial_peers(params.discovery.mode(), &params.initial_peers);
    let options = AddTorrentOptions {
        paused: true,
        overwrite: true,
        output_folder: Some(params.output_folder.to_string_lossy().into_owned()),
        initial_peers: (!initial_peers.is_empty()).then_some(initial_peers),
        ..Default::default()
    };
    let added = handle.block_on(session.add_torrent(
        AddTorrent::from_bytes(params.torrent_bytes.clone()),
        Some(options),
    ));
    let torrent = match added {
        Ok(response) => {
            let Some(torrent) = response.into_handle() else {
                fail_and_cleanup(
                    shared,
                    runtime,
                    handle,
                    session,
                    None,
                    &session_dir,
                    "torrent engine did not return a managed torrent",
                );
                return;
            };
            torrent
        }
        Err(error) => {
            fail_and_cleanup(
                shared,
                runtime,
                handle,
                session,
                None,
                &session_dir,
                format!("could not add share torrent: {error:#}"),
            );
            return;
        }
    };
    loop {
        if shared.is_stopped() {
            stop_share_worker(
                shared,
                runtime,
                handle,
                session,
                Some(torrent),
                &session_dir,
            );
            return;
        }
        let stats = torrent.stats();
        match stats.state {
            librqbit::TorrentStatsState::Initializing { .. } => {
                let total = if stats.total_bytes == 0 {
                    params.total_bytes
                } else {
                    stats.total_bytes
                };
                shared.set_checking(stats.progress_bytes, total);
                std::thread::sleep(Duration::from_millis(25));
            }
            librqbit::TorrentStatsState::Error => {
                let detail = stats
                    .error
                    .unwrap_or_else(|| "torrent engine reported an error".to_string());
                fail_and_cleanup(
                    shared,
                    runtime,
                    handle,
                    session,
                    Some(torrent),
                    &session_dir,
                    format!("verification failed: {detail}"),
                );
                return;
            }
            librqbit::TorrentStatsState::Paused | librqbit::TorrentStatsState::Live => break,
        }
    }
    let stats = torrent.stats();
    let total = stats.total_bytes.max(params.total_bytes);
    let verified = stats.progress_bytes;
    if total == 0 || verified < total || !stats.finished {
        fail_and_cleanup(
            shared,
            runtime,
            handle,
            session,
            Some(torrent),
            &session_dir,
            format!(
                "source contents did not verify ({verified} of {total} bytes); refusing to announce"
            ),
        );
        return;
    }
    shared.set_verified_total(total);
    let mut applied_pause = shared.pause_requested();
    if !applied_pause
        && let Err(error) = handle.block_on(session.unpause(&torrent))
        && !matches!(torrent.stats().state, librqbit::TorrentStatsState::Live)
    {
        fail_and_cleanup(
            shared,
            runtime,
            handle,
            session,
            Some(torrent),
            &session_dir,
            format!("could not start seeding: {error:#}"),
        );
        return;
    }
    let mut applied_limits = shared.limits();
    let mut rates = ShareRateTracker::new();
    loop {
        if shared.is_stopped() {
            break;
        }
        let want_pause = shared.pause_requested();
        if want_pause != applied_pause {
            let transition = if want_pause {
                handle.block_on(session.pause(&torrent))
            } else {
                handle.block_on(session.unpause(&torrent))
            };
            match transition {
                Ok(()) => {
                    applied_pause = want_pause;
                    rates.reset_time();
                }
                Err(error) => {
                    let already_ok = if want_pause {
                        matches!(torrent.stats().state, librqbit::TorrentStatsState::Paused)
                    } else {
                        matches!(torrent.stats().state, librqbit::TorrentStatsState::Live)
                    };
                    if !already_ok {
                        fail_and_cleanup(
                            shared,
                            runtime,
                            handle,
                            session,
                            Some(torrent),
                            &session_dir,
                            format!("could not change seeding pause state: {error:#}"),
                        );
                        return;
                    }
                    applied_pause = want_pause;
                    rates.reset_time();
                }
            }
        }
        let limits = shared.limits();
        if limits != applied_limits {
            apply_session_limits(&session, limits);
            applied_limits = limits;
        }
        let stats = torrent.stats();
        if matches!(stats.state, librqbit::TorrentStatsState::Error) {
            let detail = stats
                .error
                .unwrap_or_else(|| "torrent engine reported an error".to_string());
            fail_and_cleanup(
                shared,
                runtime,
                handle,
                session,
                Some(torrent),
                &session_dir,
                format!("seeding failed: {detail}"),
            );
            return;
        }
        let upload_bps = rates.sample(stats.uploaded_bytes, applied_pause);
        let peers = if applied_pause {
            None
        } else {
            stats
                .live
                .as_ref()
                .map(|live| usize::try_from(live.snapshot.peer_stats.live).unwrap_or(usize::MAX))
        };
        shared.set_progress(ShareProgress {
            state: if applied_pause {
                ShareState::Paused
            } else {
                ShareState::Seeding
            },
            total_bytes: total,
            verified_bytes: total,
            uploaded_bytes: stats.uploaded_bytes,
            upload_bps,
            peers,
            error: None,
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    stop_share_worker(
        shared,
        runtime,
        handle,
        session,
        Some(torrent),
        &session_dir,
    );
}

#[cfg(feature = "embedded-torrent")]
fn fail_before_session(
    shared: &ShareShared,
    runtime: tokio::runtime::Runtime,
    handle: tokio::runtime::Handle,
    session_dir: &Path,
    detail: impl AsRef<str>,
) {
    let detail = detail.as_ref();
    tracing::debug!(detail, "share worker failed before session start");
    shared.fail(detail);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
}

#[cfg(feature = "embedded-torrent")]
fn stop_share_worker(
    shared: &ShareShared,
    runtime: tokio::runtime::Runtime,
    handle: tokio::runtime::Handle,
    session: Arc<librqbit::Session>,
    torrent: Option<Arc<librqbit::ManagedTorrent>>,
    session_dir: &Path,
) {
    crate::embedded::stop_torrent_session(&handle, &session);
    drop(torrent);
    drop(session);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
    shared.mark_stopped();
}

#[cfg(not(feature = "embedded-torrent"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Observable state of an in-place share or seed.
pub enum ShareState {
    /// Pieces are being verified before any announce.
    Checking,
    /// Verified and actively seeding.
    Seeding,
    /// Seeding is paused by the caller.
    Paused,
    /// Sharing failed.
    Failed,
    /// Sharing stopped cleanly.
    Stopped,
}

#[cfg(not(feature = "embedded-torrent"))]
#[derive(Debug, Clone, PartialEq, Eq)]
/// Snapshot of share/seed progress and upload telemetry.
pub struct ShareProgress {
    /// Current share lifecycle state.
    pub state: ShareState,
    /// Total content bytes.
    pub total_bytes: u64,
    /// Bytes verified against piece hashes.
    pub verified_bytes: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Connected peers, when the engine reports them.
    pub peers: Option<usize>,
    /// Failure detail when the state is [`ShareState::Failed`].
    pub error: Option<String>,
}

#[cfg(not(feature = "embedded-torrent"))]
/// Options for starting an in-place share or stored-torrent seed.
#[derive(Debug, Clone)]
pub struct ShareStartOptions<'a> {
    /// Discovery and persistent network-state configuration.
    pub discovery: crate::embedded::TorrentDiscoveryConfig,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy.
    pub vpn_policy: crate::embedded::VpnPolicy,
    /// Initial peers for explicit local transfers (ignored without the engine).
    pub initial_peers: Option<&'a [std::net::SocketAddr]>,
    /// Download rate limit in bytes per second.
    pub download_limit_bps: Option<u32>,
    /// Upload rate limit in bytes per second.
    pub upload_limit_bps: Option<u32>,
}

#[cfg(not(feature = "embedded-torrent"))]
/// Handle stub for builds without the embedded torrent engine.
#[derive(Debug)]
pub struct TorrentShareHandle {
    share_name: String,
    source: PathBuf,
    output_folder: PathBuf,
    info_hash: String,
    magnet: String,
    torrent_bytes: Vec<u8>,
}

#[cfg(not(feature = "embedded-torrent"))]
impl TorrentShareHandle {
    /// Snapshot the latest share progress and upload telemetry.
    #[must_use]
    pub fn progress(&self) -> ShareProgress {
        ShareProgress {
            state: ShareState::Failed,
            total_bytes: 0,
            verified_bytes: 0,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: Some("embedded torrent engine is unavailable".to_string()),
        }
    }

    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.share_name
    }

    /// Original shared path.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Output folder used by the engine for relative paths.
    #[must_use]
    pub fn output_folder(&self) -> &Path {
        &self.output_folder
    }

    /// Lowercase hex v1 infohash.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Magnet link copied by the UI.
    #[must_use]
    pub fn magnet(&self) -> &str {
        &self.magnet
    }

    /// Bencoded `.torrent` bytes for this share.
    #[must_use]
    pub fn torrent_bytes(&self) -> Vec<u8> {
        self.torrent_bytes.clone()
    }

    /// Bound listen address once the session has started.
    #[must_use]
    pub const fn listen_addr(&self) -> Option<std::net::SocketAddr> {
        None
    }

    /// Pause seeding.
    pub const fn pause(&self) {}

    /// Resume paused seeding.
    pub const fn resume(&self) {}

    /// Update live rate limits; `None` or zero means unlimited.
    pub const fn set_limits(
        &self,
        _download_limit_bps: Option<u32>,
        _upload_limit_bps: Option<u32>,
    ) {
    }

    /// Stop seeding, preserve source files, and join the worker.
    pub const fn stop(&self) {}
}

#[cfg(not(feature = "embedded-torrent"))]
/// Start seeding an already-planned source in place.
///
/// # Errors
///
/// Always returns [`ShareError::EngineDisabled`] in builds without the engine.
pub fn start_share(
    _plan: &SharePlan,
    _options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    Err(ShareError::EngineDisabled)
}

#[cfg(not(feature = "embedded-torrent"))]
/// Seed an existing folder from stored `.torrent` bytes.
///
/// # Errors
///
/// Always returns [`ShareError::EngineDisabled`] in builds without the engine.
pub fn start_torrent_seed(
    _torrent_bytes: &[u8],
    _output_folder: &Path,
    _options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    Err(ShareError::EngineDisabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, bytes).expect("write fixture");
        path
    }

    fn listing(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            let Ok(entries) = fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path).expect("metadata");
                if metadata.is_dir() {
                    stack.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }

    #[test]
    fn plan_hashes_single_file_deterministically_without_writing_source() {
        let root = tempfile::tempdir().expect("root");
        let source_dir = root.path().join("source");
        fs::create_dir_all(&source_dir).expect("source dir");
        let source = write(&source_dir, "Movie.mkv", b"abcdefghij");
        let before = listing(&source_dir);
        let options = ShareOptions {
            piece_length: Some(4),
            trackers: vec![
                "http://tracker.example/announce".to_string(),
                "http://tracker.example/announce".to_string(),
            ],
        };
        let plan = build_share_plan(&source, &options).expect("plan");
        let second = build_share_plan(&source, &options).expect("second plan");
        assert_eq!(plan, second, "plan is deterministic");
        assert_eq!(
            listing(&source_dir),
            before,
            "no files written in source dir"
        );
        assert_eq!(plan.name(), "Movie.mkv");
        assert_eq!(plan.total_length(), 10);
        assert_eq!(plan.piece_length(), 4);
        assert_eq!(plan.files().len(), 1);
        assert_eq!(plan.files()[0].relative_path(), Path::new("Movie.mkv"));
        assert_eq!(plan.pieces().len(), 3);
        assert_eq!(plan.pieces()[0], sha1_raw(b"abcd"));
        assert_eq!(plan.pieces()[1], sha1_raw(b"efgh"));
        assert_eq!(plan.pieces()[2], sha1_raw(b"ij"));
        assert_eq!(plan.trackers().len(), 1);
        assert_eq!(plan.info_hash().len(), 40);
        assert_eq!(
            format_magnet(
                "Movie Name & More.mkv",
                "0123456789abcdef0123456789abcdef01234567",
                &[
                    "udp://tracker.example:1337/announce".to_string(),
                    "https://tracker.example/announce".to_string(),
                ],
            ),
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie%20Name%20%26%20More.mkv&tr=udp%3A%2F%2Ftracker.example%3A1337%2Fannounce&tr=https%3A%2F%2Ftracker.example%2Fannounce"
        );
        assert!(
            plan.magnet()
                .starts_with(&format!("magnet:?xt=urn:btih:{}", plan.info_hash()))
        );
        assert!(plan.magnet().contains("dn=Movie.mkv"));
        assert!(
            plan.magnet()
                .contains("tr=http%3A%2F%2Ftracker.example%2Fannounce")
        );

        let summary = validate_torrent_bytes(plan.torrent_bytes()).expect("validate");
        assert_eq!(summary.info_hash(), plan.info_hash());
        assert_eq!(summary.name(), "Movie.mkv");
        assert_eq!(summary.total_length(), 10);
        assert_eq!(summary.piece_count(), 3);
        assert_eq!(summary.files().len(), 1);
        assert_eq!(summary.files()[0].relative_path(), "Movie.mkv");
        plan.verify().expect("verify");
    }

    #[test]
    fn exact_multiple_does_not_add_trailing_empty_piece() {
        let root = tempfile::tempdir().expect("root");
        let source = write(root.path(), "exact.bin", b"abcdefgh");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(4),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        assert_eq!(plan.pieces().len(), 2, "exact multiple yields N pieces");
        let summary = validate_torrent_bytes(plan.torrent_bytes()).expect("validate");
        assert_eq!(summary.piece_count(), 2);
        let bad_info = encode_info(
            "exact.bin",
            4,
            8,
            true,
            &[],
            &[
                sha1_raw(b"abcd").as_slice(),
                sha1_raw(b"efgh").as_slice(),
                sha1_raw(b"").as_slice(),
            ]
            .concat(),
        )
        .expect("info");
        let bad = encode_torrent(&bad_info, &[]);
        assert!(matches!(
            validate_torrent_bytes(&bad),
            Err(TorrentError::TrailingEmptyPiece { .. })
        ));
    }

    #[test]
    fn folder_plan_sorts_files_and_verifies_content_changes() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Show");
        fs::create_dir_all(folder.join("Season 1")).expect("dirs");
        let first = write(&folder, "Season 1/b.mkv", b"bbbb");
        let second = write(&folder, "a.srt", b"aa");
        let empty = write(&folder, "empty.txt", b"");
        let before = listing(&folder);
        let plan = build_share_plan(
            &folder,
            &ShareOptions {
                piece_length: Some(4),
                trackers: Vec::new(),
            },
        )
        .expect("folder plan");
        assert_eq!(plan.name(), "Show");
        assert_eq!(plan.output_folder(), folder.as_path());
        assert_eq!(listing(&folder), before);
        let relative: Vec<String> = plan
            .files()
            .iter()
            .map(|file| file.relative_path().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            relative,
            vec![
                "Season 1/b.mkv".to_string(),
                "a.srt".to_string(),
                "empty.txt".to_string()
            ]
        );
        assert_eq!(plan.total_length(), 6);
        assert_eq!(plan.pieces().len(), 2);
        assert_eq!(plan.pieces()[0], sha1_raw(b"bbbb"));
        assert_eq!(plan.pieces()[1], sha1_raw(b"aa"));
        assert_eq!(empty, folder.join("empty.txt"));
        assert_eq!(first, folder.join("Season 1/b.mkv"));
        assert_eq!(second, folder.join("a.srt"));
        plan.verify().expect("verify");
        fs::write(&first, b"cccc").expect("tamper");
        assert!(matches!(plan.verify(), Err(ShareError::ContentChanged(_))));
    }

    #[test]
    fn plan_rejects_symlinks_special_files_empty_and_bad_piece_lengths() {
        let root = tempfile::tempdir().expect("root");
        let real = write(root.path(), "real.bin", b"data");
        #[cfg(unix)]
        {
            let link = root.path().join("link.bin");
            std::os::unix::fs::symlink(&real, &link).expect("symlink");
            assert!(matches!(
                build_share_plan(&link, &ShareOptions::default()),
                Err(ShareError::Symlink { .. })
            ));
            let folder = root.path().join("folder");
            fs::create_dir_all(&folder).expect("folder");
            write(&folder, "ok.bin", b"ok");
            let link_in_folder = folder.join("link.bin");
            std::os::unix::fs::symlink(&real, &link_in_folder).expect("nested symlink");
            assert!(matches!(
                build_share_plan(&folder, &ShareOptions::default()),
                Err(ShareError::Symlink { .. })
            ));
            let fifo = root.path().join("pipe");
            let status = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .expect("run mkfifo");
            assert!(status.success(), "mkfifo must succeed");
            assert!(matches!(
                build_share_plan(&fifo, &ShareOptions::default()),
                Err(ShareError::NotRegular { .. })
            ));
        }
        let empty_dir = root.path().join("empty-dir");
        fs::create_dir_all(&empty_dir).expect("empty dir");
        assert!(matches!(
            build_share_plan(&empty_dir, &ShareOptions::default()),
            Err(ShareError::EmptySource)
        ));
        let empty_file = write(root.path(), "empty.bin", b"");
        assert!(matches!(
            build_share_plan(&empty_file, &ShareOptions::default()),
            Err(ShareError::EmptySource)
        ));
        assert!(matches!(
            build_share_plan(
                &real,
                &ShareOptions {
                    piece_length: Some(0),
                    trackers: Vec::new()
                }
            ),
            Err(ShareError::InvalidPieceLength(0))
        ));
        assert!(matches!(
            build_share_plan(&root.path().join("missing"), &ShareOptions::default()),
            Err(ShareError::Missing { .. })
        ));
    }

    #[test]
    fn validate_rejects_trailing_piece_count_mismatch_and_unsafe_paths() {
        let info = encode_info(
            "x.bin",
            4,
            8,
            true,
            &[],
            &[sha1_raw(b"abcd").as_slice(), sha1_raw(b"efgh").as_slice()].concat(),
        )
        .expect("info");
        let valid = encode_torrent(&info, &[]);
        assert_eq!(
            validate_torrent_bytes(&valid).expect("valid").piece_count(),
            2
        );
        let short = encode_torrent(
            &encode_info("x.bin", 4, 8, true, &[], &sha1_raw(b"abcd")).expect("info"),
            &[],
        );
        assert!(matches!(
            validate_torrent_bytes(&short),
            Err(TorrentError::PieceCountMismatch { .. })
        ));
        assert!(matches!(
            validate_torrent_bytes(b"not bencode"),
            Err(TorrentError::Malformed(_))
        ));

        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("bad-name");
        fs::create_dir_all(&folder).expect("dir");
        let file = write(&folder, "ok.bin", b"data");
        let plan = build_share_plan(
            &file,
            &ShareOptions {
                piece_length: Some(2),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let _ = root;
        assert!(validate_torrent_bytes(plan.torrent_bytes()).is_ok());
        let mut out = Vec::new();
        out.push(b'd');
        out.extend_from_slice(b"5:files");
        out.push(b'l');
        out.push(b'd');
        out.extend_from_slice(b"6:length");
        bencode_uint(&mut out, 4);
        out.extend_from_slice(b"4:path");
        out.push(b'l');
        bencode_bytes(&mut out, b"..");
        out.push(b'e');
        out.push(b'e');
        out.push(b'e');
        out.extend_from_slice(b"4:name");
        bencode_str(&mut out, "bad");
        out.extend_from_slice(b"12:piece length");
        bencode_uint(&mut out, 4);
        out.extend_from_slice(b"6:pieces");
        bencode_bytes(&mut out, &sha1_raw(b"data"));
        out.push(b'e');
        let unsigned = encode_torrent(&out, &[]);
        assert!(matches!(
            validate_torrent_bytes(&unsigned),
            Err(TorrentError::InvalidField { .. })
        ));
    }

    #[cfg(feature = "embedded-torrent")]
    #[test]
    fn librqbit_9_trailing_empty_piece_is_detected_by_validator() {
        let root = tempfile::tempdir().expect("root");
        let source = write(root.path(), "exact.bin", b"abcdefgh");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let created = runtime
            .block_on(async {
                let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
                librqbit::create_torrent(
                    &source,
                    librqbit::CreateTorrentOptions {
                        piece_length: Some(4),
                        ..Default::default()
                    },
                    &spawner,
                )
                .await
            })
            .expect("librqbit create_torrent");
        let bytes = created.as_bytes().expect("torrent bytes");
        assert!(
            matches!(
                validate_torrent_bytes(&bytes),
                Err(TorrentError::TrailingEmptyPiece {
                    expected: 2,
                    actual: 3
                })
            ),
            "librqbit 9.0.1 appends an empty trailing piece for exact-multiple content"
        );
    }

    #[cfg(not(unix))]
    #[test]
    fn export_succeeds_where_parent_directory_sync_is_unavailable() {
        let root = tempfile::tempdir().expect("root");
        let source = write(root.path(), "clip.bin", b"abcdefgh");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(4),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let destination = root.path().join("exported.torrent");
        export_torrent_bytes(&destination, plan.torrent_bytes()).expect("export on non-unix");
        assert_eq!(
            validate_torrent_bytes(&fs::read(&destination).expect("read"))
                .expect("reload")
                .info_hash(),
            plan.info_hash()
        );
    }

    #[test]
    fn export_writes_new_file_atomically_and_refuses_overwrite_and_untrusted_paths() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("share");
        fs::create_dir_all(&folder).expect("dir");
        let source = write(&folder, "clip.bin", b"abcdefgh");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(4),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let destination = root.path().join("exported.torrent");
        export_torrent_bytes(&destination, plan.torrent_bytes()).expect("export");
        assert_eq!(
            fs::read(&destination).expect("read exported"),
            plan.torrent_bytes()
        );
        assert_eq!(
            validate_torrent_bytes(&fs::read(&destination).expect("read"))
                .expect("reload")
                .info_hash(),
            plan.info_hash()
        );
        fs::write(&destination, b"existing content").expect("existing file");
        assert!(matches!(
            export_torrent_bytes(&destination, plan.torrent_bytes()),
            Err(ExportError::AlreadyExists(_))
        ));
        assert_eq!(fs::read(&destination).expect("read"), b"existing content");
        assert!(matches!(
            export_torrent_bytes(Path::new("relative.torrent"), plan.torrent_bytes()),
            Err(ExportError::NotAbsolute(_))
        ));
        assert!(matches!(
            export_torrent_bytes(Path::new("/tmp/../escape.torrent"), plan.torrent_bytes()),
            Err(ExportError::UnsafePath(_))
        ));
        assert!(matches!(
            export_torrent_bytes(&root.path().join("missing/x.torrent"), plan.torrent_bytes()),
            Err(ExportError::ParentMissing(_))
        ));
        #[cfg(unix)]
        {
            let target_dir = root.path().join("outside-dir");
            fs::create_dir_all(&target_dir).expect("target dir");
            let linked_dir = root.path().join("linked-dir");
            std::os::unix::fs::symlink(&target_dir, &linked_dir).expect("symlink dir");
            assert!(matches!(
                export_torrent_bytes(&linked_dir.join("x.torrent"), plan.torrent_bytes()),
                Err(ExportError::ParentSymlink(_))
            ));
        }
        assert!(matches!(
            export_torrent_bytes(&root.path().join("bad.torrent"), b"not a torrent"),
            Err(ExportError::InvalidTorrent(_))
        ));
        let leftovers: Vec<_> = fs::read_dir(root.path())
            .expect("read root")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "no temp files left behind");
    }

    #[test]
    fn seeding_policy_defaults_safe_and_maps_decisions() {
        assert_eq!(SeedingPolicy::default(), SeedingPolicy::Ask);
        assert_eq!(SeedingPolicy::Ask.decision(), SeedingDecision::Prompt);
        assert_eq!(SeedingPolicy::Seed.decision(), SeedingDecision::Seed);
        assert_eq!(SeedingPolicy::Stop.decision(), SeedingDecision::Stop);
        assert_eq!(SeedingPolicy::parse("ask"), Some(SeedingPolicy::Ask));
        assert_eq!(SeedingPolicy::parse("SEED"), Some(SeedingPolicy::Seed));
        assert_eq!(SeedingPolicy::parse(" stop "), Some(SeedingPolicy::Stop));
        assert_eq!(SeedingPolicy::parse("yes"), None);
        assert_eq!(SeedingPolicy::Seed.as_str(), "seed");
    }

    #[test]
    fn rate_limit_helpers_step_from_unlimited_to_max() {
        assert_eq!(sanitize_rate_limit_bps(0), 0);
        assert_eq!(sanitize_rate_limit_bps(1), RATE_LIMIT_STEP_BPS);
        assert_eq!(
            sanitize_rate_limit_bps(RATE_LIMIT_STEP_BPS),
            RATE_LIMIT_STEP_BPS
        );
        assert_eq!(
            sanitize_rate_limit_bps(MAX_RATE_LIMIT_BPS + RATE_LIMIT_STEP_BPS),
            MAX_RATE_LIMIT_BPS
        );
        assert_eq!(rate_limit_step(0), 0);
        assert_eq!(rate_limit_step(MAX_RATE_LIMIT_BPS), RATE_LIMIT_STEPS);
        assert_eq!(
            rate_limit_from_step(RATE_LIMIT_STEPS + 1),
            MAX_RATE_LIMIT_BPS
        );
        assert_eq!(adjust_rate_limit_bps(0, true), RATE_LIMIT_STEP_BPS);
        assert_eq!(adjust_rate_limit_bps(RATE_LIMIT_STEP_BPS, false), 0);
        assert_eq!(
            adjust_rate_limit_bps(MAX_RATE_LIMIT_BPS, true),
            MAX_RATE_LIMIT_BPS
        );
        assert_eq!(
            adjust_rate_limit_bps(MAX_RATE_LIMIT_BPS, false),
            MAX_RATE_LIMIT_BPS - RATE_LIMIT_STEP_BPS
        );
    }

    #[test]
    fn default_piece_length_is_deterministic_and_within_bounds() {
        assert_eq!(choose_default_piece_length(1), MIN_DEFAULT_PIECE_LENGTH);
        assert_eq!(
            choose_default_piece_length(64 * 1024 * 1024),
            MIN_DEFAULT_PIECE_LENGTH * 4
        );
        assert_eq!(
            choose_default_piece_length(u64::MAX),
            MAX_DEFAULT_PIECE_LENGTH
        );
    }
}
