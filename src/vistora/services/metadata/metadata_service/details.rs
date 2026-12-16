use std::time::Instant;

use super::super::super::ProfileContext;
use super::cache::{
    CacheKey, CacheRequest, DETAILS_TTL, api_key, details_cache, get_json, key_fingerprint,
    with_api_key,
};
use super::model::{API_BASE, TmdbTitle, normalize_media_type, parse_title};

/// Full details for one title (`media_type` as in [`super::search`], `id` is the
/// TMDB id). Genre ids come from the details payload's `genres[].id`, and
/// cast names from its `credits.cast[]` (requested via
/// `append_to_response=credits`).
///
/// Blocking network work — call from a background executor. Cached for
/// `DETAILS_TTL`; a failed refetch serves the stale cached details when
/// one exists. Returns `None` when no API key is configured, the media
/// type is unusable, the payload has no usable (non-adult) title, or the
/// request fails with nothing cached.
#[must_use]
pub(crate) fn details(ctx: &ProfileContext, media_type: &str, id: i64) -> Option<TmdbTitle> {
    let kind = normalize_media_type(media_type)?;
    let key = api_key(ctx)?;
    // The `?` here means `with_api_key` appends with `&`, keeping exactly
    // one `?` separator in the final URL.
    let base = format!("{API_BASE}/{kind}/{id}?append_to_response=credits");
    let url = with_api_key(&base, &key);
    // Only a successfully parsed (post-adult-filter) title is cached; a
    // fetch failure — or an unparseable/adult payload — is a loader
    // `None`, so any stale entry is served instead of propagating.
    details_cache().get(
        CacheRequest {
            key: CacheKey::Details {
                media_type: kind,
                id,
            },
            now: Instant::now(),
            ttl: DETAILS_TTL,
            fingerprint: key_fingerprint(&key),
        },
        || get_json(&url).and_then(|value| parse_title(&value, kind)),
    )
}

// ---------------------------------------------------------------------------
// Wikipedia artwork fallback (no API key required)
// ---------------------------------------------------------------------------
