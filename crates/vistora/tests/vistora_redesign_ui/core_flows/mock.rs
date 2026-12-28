pub(super) use crate::mock_http::MockServer;

pub(super) fn tmdb_page(page: u32, total_pages: u32, results: &[String]) -> String {
    format!(
        r#"{{"page":{page},"total_pages":{total_pages},"results":[{}]}}"#,
        results.join(",")
    )
}

pub(super) fn tmdb_movie(
    id: i64,
    title: &str,
    year: i64,
    rating: f64,
    genre_ids: &[i64],
) -> String {
    let genres = genre_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"id":{id},"adult":false,"title":"{title}","release_date":"{year}-01-01","overview":"Fixture synopsis.","poster_path":null,"vote_average":{rating},"genre_ids":[{genres}]}}"#
    )
}

pub(super) fn tmdb_tv(id: i64, name: &str, year: i64, rating: f64, genre_ids: &[i64]) -> String {
    let genres = genre_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"id":{id},"adult":false,"name":"{name}","first_air_date":"{year}-01-01","overview":"Fixture synopsis.","poster_path":null,"vote_average":{rating},"genre_ids":[{genres}]}}"#
    )
}

pub(super) fn knaben_page(titles: &[&str]) -> String {
    let rows: Vec<serde_json::Value> = titles
        .iter()
        .enumerate()
        .map(|(index, title)| {
            let hash = format!("{:040X}", index + 1);
            serde_json::json!({
                "title": title,
                "hash": hash,
                "magnetUrl": format!("magnet:?xt=urn:btih:{hash}&dn={title}"),
                "seeders": 42,
                "tracker": "1337x"
            })
        })
        .collect();
    serde_json::json!({ "hits": rows }).to_string()
}
