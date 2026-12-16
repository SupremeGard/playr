//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

mod directories;
mod duplicate_types;
mod duplicates;
mod hashing;
pub(crate) mod index;
mod media_ref;
mod nfo;
mod recently_added;
mod scan;
mod search;
mod series;

pub(crate) use directories::directories_with;
pub(crate) use duplicate_types::{
    DuplicateGroup, DuplicateHashState, DuplicateKindFamily, DuplicateMember,
};
pub(crate) use duplicates::clean_title_for_lookup;
pub(crate) use duplicates::{duplicate_summary, group_duplicates, prune_stale_hashes};
#[cfg_attr(
    not(test),
    allow(
        unused_imports,
        reason = "FileHash is named by unit tests through this facade"
    )
)]
pub(crate) use hashing::{
    FileHash, HashCache, HashJobOutcome, HashProgress, HashTarget, duplicate_hash_targets,
    hash_candidate_files,
};
pub(crate) use recently_added::recently_added_top;
pub(crate) use scan::{
    CancelToken, IndexedScanOutcome, ScanProgress, ScanReport, list_local_indexed_with_report,
    missing_local_file_reason,
};
pub(crate) use search::{TargetKind, classify, find_local_with, search_local_structured};
pub(crate) use series::{LocalLibraryEntry, LocalSeriesGroup, group_local_library};
