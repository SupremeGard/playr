use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MediaKind {
    Movie,
    Series,
    Season,
    Episode,
    LocalVideo,
    LocalAudio,
    #[default]
    Generic,
    ExternalRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KindBucket {
    Movie,
    Series,
    Audio,
    Unknown,
}

impl MediaKind {
    const fn bucket(self) -> KindBucket {
        match self {
            Self::Movie | Self::LocalVideo | Self::ExternalRef => KindBucket::Movie,
            Self::Series | Self::Season | Self::Episode => KindBucket::Series,
            Self::LocalAudio => KindBucket::Audio,
            Self::Generic => KindBucket::Unknown,
        }
    }

    #[must_use]
    pub const fn shares_bucket(self, other: Self) -> bool {
        matches!(
            (self.bucket(), other.bucket()),
            (KindBucket::Movie, KindBucket::Movie)
                | (KindBucket::Series, KindBucket::Series)
                | (KindBucket::Audio, KindBucket::Audio)
                | (KindBucket::Unknown, KindBucket::Unknown)
        )
    }

    #[must_use]
    pub fn from_legacy_label(label: &str) -> Option<MediaKind> {
        match label {
            "movie" => Some(Self::Movie),
            "series" => Some(Self::Series),
            "episode" => Some(Self::Episode),
            "audio" => Some(Self::LocalAudio),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ExternalIds {
    pub tmdb: Option<String>,
    pub archive: Option<String>,
    pub tvmaze: Option<String>,
    pub infohash: Option<String>,
}

#[must_use]
pub(crate) const fn kind_label_for(kind: MediaKind) -> &'static str {
    match kind.bucket() {
        KindBucket::Movie => "movie",
        KindBucket::Series => "series",
        KindBucket::Audio => "audio",
        KindBucket::Unknown => "",
    }
}

#[must_use]
pub(crate) fn state_dir_at(state_home: Option<&Path>, profile: Option<&str>) -> PathBuf {
    playr::backend::history::history_path_for_profile(state_home.map(Path::to_path_buf), profile)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

#[must_use]
pub(crate) fn profile_scoped_path(
    state_home: Option<&Path>,
    file_name: &str,
    profile: Option<&str>,
) -> PathBuf {
    state_dir_at(state_home, profile).join(file_name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileContext {
    slug: Option<String>,
    state_root: Option<PathBuf>,
}

impl ProfileContext {
    #[must_use]
    pub(crate) fn capture_state_root_from_env() -> Option<PathBuf> {
        #[cfg(test)]
        {
            if let Some(state_home) = super::state_home_override() {
                return Some(state_home);
            }
        }
        playr::backend::history::resolve_state_home()
    }

    #[must_use]
    #[cfg(test)]
    pub fn from_validated_slug(slug: Option<String>) -> Self {
        Self {
            slug,
            state_root: Self::capture_state_root_from_env(),
        }
    }

    #[must_use]
    pub const fn with_state_root(slug: Option<String>, state_root: Option<PathBuf>) -> Self {
        Self { slug, state_root }
    }

    #[must_use]
    pub fn slug(&self) -> Option<&str> {
        self.slug.as_deref()
    }

    #[must_use]
    pub fn state_root(&self) -> Option<&Path> {
        self.state_root.as_deref()
    }

    #[must_use]
    pub fn state_dir(&self) -> PathBuf {
        state_dir_at(self.state_root(), self.slug())
    }

    #[must_use]
    pub fn path(&self, file_name: &str) -> PathBuf {
        profile_scoped_path(self.state_root(), file_name, self.slug())
    }

    #[must_use]
    pub fn history_path(&self) -> PathBuf {
        playr::backend::history::history_path_for_profile(self.state_root.clone(), self.slug())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MediaRef {
    pub id: String,
    pub title: String,
    pub year: Option<i64>,
    pub kind: MediaKind,
    pub external_ids: ExternalIds,
    pub source_label: String,
    pub quality: Option<u32>,
    pub seeds: i64,
    pub episode_label: Option<String>,
    pub play_target: Option<String>,
    pub poster_path: Option<PathBuf>,
    pub backdrop_path: Option<PathBuf>,
    pub overview: String,
    pub rating: Option<f64>,
    pub genres: Vec<String>,
    pub cast: Vec<String>,
    pub director: Vec<String>,
    pub runtime_secs: Option<u64>,
    pub subtitle_sidecars: Vec<PathBuf>,
    pub added_at: Option<SystemTime>,
    pub progress: Option<f32>,
    pub resume_position_secs: Option<u64>,
    pub torrent_file_index: Option<u32>,
    pub available: bool,
}

impl Default for MediaRef {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            year: None,
            kind: MediaKind::default(),
            external_ids: ExternalIds::default(),
            source_label: String::new(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            director: Vec::new(),
            runtime_secs: None,
            subtitle_sidecars: Vec::new(),
            added_at: None,
            progress: None,
            resume_position_secs: None,
            torrent_file_index: None,
            available: true,
        }
    }
}

impl MediaRef {
    #[must_use]
    pub fn from_tmdb(
        title: &super::metadata_service::TmdbTitle,
        poster_path: Option<PathBuf>,
        backdrop_path: Option<PathBuf>,
    ) -> Self {
        let kind = if title.media_type == "tv" {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
        Self {
            id: format!("tmdb-{}-{}", title.media_type, title.id),
            title: title.title.clone(),
            year: title.year,
            kind,
            external_ids: ExternalIds {
                tmdb: Some(title.id.to_string()),
                ..ExternalIds::default()
            },
            source_label: "Catalog".to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: None,
            poster_path,
            backdrop_path,
            overview: title.overview.clone(),
            rating: if title.rating > 0.0 {
                Some(title.rating)
            } else {
                None
            },
            genres: title
                .genre_ids
                .iter()
                .filter_map(|id| super::metadata_service::genre_name(*id, &title.media_type))
                .map(ToString::to_string)
                .collect(),
            cast: title.cast.clone(),
            director: Vec::new(),
            runtime_secs: None,
            subtitle_sidecars: Vec::new(),
            added_at: None,
            progress: None,
            resume_position_secs: None,
            torrent_file_index: None,
            available: true,
        }
    }
}

#[cfg(test)]
mod tests;
