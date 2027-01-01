use std::path::{Path, PathBuf};

#[cfg(test)]
use plan::{
    InfoSpec, bencode_bytes, bencode_str, bencode_uint, choose_default_piece_length, encode_info,
    encode_torrent, sha1_raw,
};

mod handle;
mod plan;
mod validation;
#[cfg(feature = "embedded-torrent")]
mod worker;

pub use handle::{
    ShareProgress, ShareStartOptions, ShareState, TorrentShareHandle, start_share,
    start_torrent_seed,
};
pub use plan::{build_share_plan, format_magnet, share_trackers_for_mode};
pub use validation::{export_torrent_bytes, inspect_seedable_torrent, validate_torrent_bytes};

use plan::{hash_files, verify_source_files};

const PIECE_LENGTH_STEP: u64 = 1024;
const MIN_DEFAULT_PIECE_LENGTH: u32 = 16 * 1024;
const MAX_DEFAULT_PIECE_LENGTH: u32 = 4 * 1024 * 1024;
const MAX_SHARE_PIECE_LENGTH: u32 = 16 * 1024 * 1024;
const READ_BUFFER_BYTES: usize = 64 * 1024;
const BENCODE_MAX_DEPTH: usize = 24;
const SHA1_BYTES: usize = 20;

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

#[cfg(test)]
mod tests {
    use std::fs;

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
        let bad_info = encode_info(&InfoSpec {
            name: "exact.bin",
            piece_length: 4,
            total_length: 8,
            single_file: true,
            files: &[],
            pieces: &[
                sha1_raw(b"abcd").as_slice(),
                sha1_raw(b"efgh").as_slice(),
                sha1_raw(b"").as_slice(),
            ]
            .concat(),
        })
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
            .map(|file| {
                file.relative_path()
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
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
        let info = encode_info(&InfoSpec {
            name: "x.bin",
            piece_length: 4,
            total_length: 8,
            single_file: true,
            files: &[],
            pieces: &[sha1_raw(b"abcd").as_slice(), sha1_raw(b"efgh").as_slice()].concat(),
        })
        .expect("info");
        let valid = encode_torrent(&info, &[]);
        assert_eq!(
            validate_torrent_bytes(&valid).expect("valid").piece_count(),
            2
        );
        let short = encode_torrent(
            &encode_info(&InfoSpec {
                name: "x.bin",
                piece_length: 4,
                total_length: 8,
                single_file: true,
                files: &[],
                pieces: &sha1_raw(b"abcd")[..],
            })
            .expect("info"),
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
            export_torrent_bytes(
                &root.path().join("..").join("escape.torrent"),
                plan.torrent_bytes()
            ),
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
