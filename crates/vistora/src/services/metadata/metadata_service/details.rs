use std::time::Instant;

use super::super::super::ProfileContext;
use super::cache::{
    CacheKey, CacheRequest, DETAILS_TTL, api_key, details_cache, get_json, key_fingerprint,
    with_api_key,
};
use super::model::{TmdbTitle, api_base, normalize_media_type, parse_title};

#[must_use]
pub(crate) fn details(ctx: &ProfileContext, media_type: &str, id: i64) -> Option<TmdbTitle> {
    let kind = normalize_media_type(media_type)?;
    let key = api_key(ctx)?;
    let base = format!("{}/{kind}/{id}?append_to_response=credits", api_base());
    let url = with_api_key(&base, &key);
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
