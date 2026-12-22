use super::details_tmdb_media_type;
use crate::services::MediaKind;

#[test]
fn details_tmdb_media_type_maps_series_kinds_to_tv() {
    for kind in [MediaKind::Series, MediaKind::Season, MediaKind::Episode] {
        assert_eq!(details_tmdb_media_type(kind), "tv", "{kind:?}");
    }
    for kind in [
        MediaKind::Movie,
        MediaKind::LocalVideo,
        MediaKind::LocalAudio,
        MediaKind::ExternalRef,
        MediaKind::Generic,
    ] {
        assert_eq!(details_tmdb_media_type(kind), "movie", "{kind:?}");
    }
}
