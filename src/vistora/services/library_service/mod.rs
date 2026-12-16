//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

mod directories;
mod duplicate_types;
mod duplicates;
mod hashing;
pub mod index;
mod media_ref;
mod nfo;
mod recently_added;
mod scan;
mod search;
mod series;

pub use directories::{directories, directories_with};
pub use duplicate_types::{
    DuplicateClassification, DuplicateGroup, DuplicateHashState, DuplicateKindFamily,
    DuplicateMember, DuplicateSummary,
};
pub(crate) use duplicates::clean_title_for_lookup;
pub use duplicates::{duplicate_summary, group_duplicates, prune_stale_hashes};
pub use hashing::{
    duplicate_hash_targets, hash_candidate_files, FileHash, HashCache, HashJobOutcome,
    HashProgress, HashTarget,
};
pub use recently_added::recently_added;
pub use scan::{
    list_local, list_local_indexed_with_report, list_local_with, list_local_with_report,
    missing_local_file_reason, CancelToken, IndexedScanOutcome, ScanProgress, ScanReport,
};
pub use search::{
    classify, find_local, find_local_with, local_episode_tier, search_local_structured, TargetKind,
};
pub use series::{
    group_local_library, LocalEpisodeRef, LocalLibraryEntry, LocalSeasonGroup, LocalSeriesGroup,
};
