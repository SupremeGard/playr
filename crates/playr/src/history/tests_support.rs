use super::HistoryEntry;

pub(super) fn movie(title: &str, played_at: u64) -> HistoryEntry {
    HistoryEntry::movie(title, played_at)
}

pub(super) fn episode(title: &str, season: u32, episode: u32, played_at: u64) -> HistoryEntry {
    HistoryEntry::episode(title, Some(season), Some(episode), played_at)
}
