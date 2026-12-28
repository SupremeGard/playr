use std::fs::OpenOptions;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use thiserror::Error;

use super::player_subtitle;
use super::subtitle_service;

pub(crate) const OPENSUBTITLES_URL_ENV: &str = "PLAYR_VISTORA_OPENSUBTITLES_URL";
pub(crate) const OPENSUBTITLES_KEY_ENV: &str = "PLAYR_VISTORA_OPENSUBTITLES_KEY";
pub(crate) const DEFAULT_OPENSUBTITLES_BASE_URL: &str = "https://api.opensubtitles.com";

const USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";
const HASH_CHUNK_BYTES: u64 = 64 * 1024;
const HASH_CHUNK_LEN: usize = 64 * 1024;
const MIN_HASH_FILE_BYTES: u64 = HASH_CHUNK_BYTES * 2;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_SEARCH_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SEARCH_RESULTS: usize = 50;
const MAX_QUERY_CHARS: usize = 200;
const MAX_FILE_NAME_CHARS: usize = 180;
const MAX_STEM_CHARS: usize = 96;
const COLLISION_ATTEMPTS: u32 = 1000;

pub(crate) const MAX_SUBTITLE_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub(crate) enum SubtitleSearchError {
    #[error(
        "Add an OpenSubtitles API key in Settings or set {OPENSUBTITLES_KEY_ENV} to search online."
    )]
    MissingApiKey,
    #[error("OpenSubtitles rejected the API key (HTTP 401). Check the key in Settings.")]
    Unauthorized,
    #[error("OpenSubtitles refused access (HTTP 403). Check the API key in Settings.")]
    Forbidden,
    #[error("OpenSubtitles request timed out. Check your connection and try again.")]
    Timeout,
    #[error("OpenSubtitles returned an unexpected response.")]
    MalformedResponse(&'static str),
    #[error("OpenSubtitles request failed (HTTP {0}).")]
    Http(u16),
    #[error("Couldn’t reach OpenSubtitles: {0}")]
    Network(String),
    #[error("No subtitles found.")]
    NoResults,
    #[error("Enter a title to search.")]
    EmptyQuery,
    #[error("Search title is too long (max {MAX_QUERY_CHARS} characters).")]
    QueryTooLong,
    #[error("Unknown subtitle language “{0}”.")]
    InvalidLanguage(String),
    #[error("File is too small for OpenSubtitles hash (needs at least 128 KiB).")]
    HashFileTooSmall,
    #[error("Couldn’t read the video file for hashing: {0}")]
    HashIo(String),
    #[error("Subtitle file is larger than the {0}-byte limit.")]
    FileTooLarge(u64),
    #[error("OpenSubtitles returned an empty subtitle file.")]
    EmptyFile,
    #[error("Couldn’t save the subtitle: {0}")]
    Io(String),
    #[error("Request cancelled.")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubtitleSearchRequest {
    pub(crate) query: String,
    pub(crate) language: Option<String>,
    pub(crate) movie_hash: Option<String>,
}

impl SubtitleSearchRequest {
    pub(crate) fn new(
        query: &str,
        language: Option<&str>,
        movie_hash: Option<&str>,
    ) -> Result<Self, SubtitleSearchError> {
        let query = query.trim();
        if query.is_empty() {
            return Err(SubtitleSearchError::EmptyQuery);
        }
        if query.chars().count() > MAX_QUERY_CHARS {
            return Err(SubtitleSearchError::QueryTooLong);
        }
        let language = language
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|raw| {
                subtitle_service::language_search_code(raw)
                    .ok_or_else(|| SubtitleSearchError::InvalidLanguage(raw.to_string()))
            })
            .transpose()?;
        let movie_hash = movie_hash.and_then(normalize_movie_hash);
        Ok(Self {
            query: query.to_string(),
            language,
            movie_hash,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubtitleSearchResult {
    pub(crate) file_id: u64,
    pub(crate) file_name: String,
    pub(crate) language: String,
    pub(crate) format: String,
    pub(crate) download_count: u64,
    pub(crate) hearing_impaired: bool,
    pub(crate) from_trusted: bool,
    pub(crate) exact_match: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DownloadedSubtitle {
    pub(crate) path: PathBuf,
    pub(crate) file_name: String,
}

#[derive(Debug, Clone)]
pub(crate) struct SubtitleSearchClient {
    base_url: String,
    api_key: String,
    agent: ureq::Agent,
}

impl SubtitleSearchClient {
    pub(crate) fn from_settings(
        configured_key: Option<&str>,
        base_override: Option<&str>,
    ) -> Result<Self, SubtitleSearchError> {
        let api_key = resolve_api_key(configured_key).ok_or(SubtitleSearchError::MissingApiKey)?;
        let base_url = resolve_base_url(base_override);
        Ok(Self::with_parts(&base_url, &api_key, DEFAULT_TIMEOUT))
    }

    pub(crate) fn with_parts(base_url: &str, api_key: &str, timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .build();
        Self {
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            api_key: api_key.trim().to_string(),
            agent: ureq::Agent::new_with_config(config),
        }
    }

    pub(crate) fn search(
        &self,
        request: &SubtitleSearchRequest,
        cancel: &AtomicBool,
    ) -> Result<Vec<SubtitleSearchResult>, SubtitleSearchError> {
        check_cancel(cancel)?;
        if self.api_key.is_empty() {
            return Err(SubtitleSearchError::MissingApiKey);
        }
        let url = build_search_url(&self.base_url, request);
        let mut response = self
            .agent
            .get(&url)
            .header("User-Agent", USER_AGENT)
            .header("Api-Key", &self.api_key)
            .header("Accept", "application/json")
            .call()
            .map_err(|error| map_ureq_error(error, SubtitleSearchError::Cancelled))?;
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_SEARCH_RESPONSE_BYTES)
            .lossy_utf8(true)
            .read_to_string()
            .map_err(|error| {
                map_ureq_error(
                    error,
                    SubtitleSearchError::MalformedResponse("search response is too large"),
                )
            })?;
        check_cancel(cancel)?;
        parse_search_response(&body)
    }

    pub(crate) fn download(
        &self,
        result: &SubtitleSearchResult,
        cancel: &AtomicBool,
    ) -> Result<DownloadedSubtitle, SubtitleSearchError> {
        self.download_to_directory(result, &std::env::temp_dir(), cancel)
    }

    fn download_to_directory(
        &self,
        result: &SubtitleSearchResult,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> Result<DownloadedSubtitle, SubtitleSearchError> {
        check_cancel(cancel)?;
        if self.api_key.is_empty() {
            return Err(SubtitleSearchError::MissingApiKey);
        }
        let ticket = self.request_download_link(result.file_id, cancel)?;
        check_cancel(cancel)?;
        let bytes = self.fetch_subtitle_bytes(&ticket.link, cancel)?;
        check_cancel(cancel)?;
        let suggested_name = ticket
            .file_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&result.file_name);
        let path = write_downloaded_subtitle(directory, suggested_name, &bytes)?;
        let file_name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        Ok(DownloadedSubtitle { path, file_name })
    }

    fn request_download_link(
        &self,
        file_id: u64,
        cancel: &AtomicBool,
    ) -> Result<SubtitleDownloadTicket, SubtitleSearchError> {
        check_cancel(cancel)?;
        let url = format!("{}/api/v1/download", self.base_url);
        let body = serde_json::json!({ "file_id": file_id }).to_string();
        let mut response = self
            .agent
            .post(&url)
            .header("User-Agent", USER_AGENT)
            .header("Api-Key", &self.api_key)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|error| map_ureq_error(error, SubtitleSearchError::Cancelled))?;
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_SEARCH_RESPONSE_BYTES)
            .lossy_utf8(true)
            .read_to_string()
            .map_err(|error| {
                map_ureq_error(
                    error,
                    SubtitleSearchError::MalformedResponse("download response is too large"),
                )
            })?;
        check_cancel(cancel)?;
        parse_download_response(&self.base_url, &text)
    }

    fn fetch_subtitle_bytes(
        &self,
        link: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, SubtitleSearchError> {
        check_cancel(cancel)?;
        let mut response = self
            .agent
            .get(link)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "*/*")
            .call()
            .map_err(|error| map_ureq_error(error, SubtitleSearchError::Cancelled))?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_SUBTITLE_FILE_BYTES)
            .read_to_vec()
            .map_err(|error| {
                map_ureq_error(
                    error,
                    SubtitleSearchError::FileTooLarge(MAX_SUBTITLE_FILE_BYTES),
                )
            })?;
        check_cancel(cancel)?;
        if bytes.is_empty() {
            return Err(SubtitleSearchError::EmptyFile);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SubtitleDownloadTicket {
    link: String,
    file_name: Option<String>,
}

pub(crate) fn resolve_api_key_with(configured: Option<&str>, env: Option<&str>) -> Option<String> {
    let clean = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToOwned::to_owned)
    };
    clean(env).or_else(|| clean(configured))
}

#[must_use]
pub(crate) fn resolve_api_key(configured: Option<&str>) -> Option<String> {
    resolve_api_key_with(
        configured,
        std::env::var(OPENSUBTITLES_KEY_ENV).ok().as_deref(),
    )
}

#[must_use]
pub(crate) fn resolve_base_url_with(override_base: Option<&str>, env: Option<&str>) -> String {
    let candidate = [override_base, env]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty());
    candidate.map_or_else(
        || DEFAULT_OPENSUBTITLES_BASE_URL.to_string(),
        |value| value.trim_end_matches('/').to_string(),
    )
}

#[must_use]
pub(crate) fn resolve_base_url(override_base: Option<&str>) -> String {
    resolve_base_url_with(
        override_base,
        std::env::var(OPENSUBTITLES_URL_ENV).ok().as_deref(),
    )
}

#[must_use]
pub(crate) fn build_search_url(base_url: &str, request: &SubtitleSearchRequest) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let mut url = format!(
        "{base}/api/v1/subtitles?query={}",
        playr::backend::search::percent_encode(&request.query, false)
    );
    if let Some(language) = request.language.as_deref() {
        url.push_str("&languages=");
        url.push_str(&playr::backend::search::percent_encode(language, false));
    }
    if let Some(movie_hash) = request.movie_hash.as_deref() {
        url.push_str("&moviehash=");
        url.push_str(&playr::backend::search::percent_encode(movie_hash, false));
    }
    url
}

fn normalize_movie_hash(raw: &str) -> Option<String> {
    let value = raw.trim();
    (value.len() == 16 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), SubtitleSearchError> {
    if cancel.load(Ordering::Relaxed) {
        Err(SubtitleSearchError::Cancelled)
    } else {
        Ok(())
    }
}

fn map_ureq_error(
    error: ureq::Error,
    body_limit_error: SubtitleSearchError,
) -> SubtitleSearchError {
    match error {
        ureq::Error::StatusCode(401) => SubtitleSearchError::Unauthorized,
        ureq::Error::StatusCode(403) => SubtitleSearchError::Forbidden,
        ureq::Error::StatusCode(code) => SubtitleSearchError::Http(code),
        ureq::Error::Timeout(_) => SubtitleSearchError::Timeout,
        ureq::Error::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            SubtitleSearchError::Timeout
        }
        ureq::Error::BodyExceedsLimit(_) => body_limit_error,
        ureq::Error::HostNotFound => SubtitleSearchError::Network("host not found".to_string()),
        ureq::Error::ConnectionFailed => {
            SubtitleSearchError::Network("connection failed".to_string())
        }
        other => SubtitleSearchError::Network(other.to_string()),
    }
}

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn parse_bool(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}

fn clean_display_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn format_from_file_name(file_name: &str) -> String {
    file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.trim())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 8
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .map_or_else(|| "SUB".to_string(), str::to_ascii_uppercase)
}

pub(crate) fn parse_search_response(
    body: &str,
) -> Result<Vec<SubtitleSearchResult>, SubtitleSearchError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| SubtitleSearchError::MalformedResponse("search response is not valid JSON"))?;
    let entries = value.get("data").and_then(Value::as_array).ok_or(
        SubtitleSearchError::MalformedResponse("search response is missing a data array"),
    )?;
    if entries.is_empty() {
        return Err(SubtitleSearchError::NoResults);
    }
    let mut results = Vec::new();
    for entry in entries {
        let Some(attributes) = entry.get("attributes").and_then(Value::as_object) else {
            continue;
        };
        let Some(file) = attributes
            .get("files")
            .and_then(Value::as_array)
            .and_then(|files| files.first())
        else {
            continue;
        };
        let Some(file_id) = parse_u64(file.get("file_id")) else {
            continue;
        };
        let Some(file_name) = file
            .get("file_name")
            .and_then(Value::as_str)
            .map(|name| clean_display_text(name, MAX_FILE_NAME_CHARS))
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let language = attributes
            .get("language")
            .and_then(Value::as_str)
            .map(|language| clean_display_text(language, 16).to_ascii_lowercase())
            .filter(|language| !language.is_empty())
            .unwrap_or_else(|| "und".to_string());
        results.push(SubtitleSearchResult {
            file_id,
            format: format_from_file_name(&file_name),
            file_name,
            language,
            download_count: parse_u64(attributes.get("download_count")).unwrap_or(0),
            hearing_impaired: parse_bool(attributes.get("hearing_impaired")),
            from_trusted: parse_bool(attributes.get("from_trusted")),
            exact_match: parse_bool(attributes.get("moviehash_match")),
        });
        if results.len() >= MAX_SEARCH_RESULTS {
            break;
        }
    }
    if results.is_empty() {
        return Err(SubtitleSearchError::MalformedResponse(
            "search response has no usable subtitle entries",
        ));
    }
    Ok(results)
}

fn resolve_download_link(base_url: &str, raw_link: &str) -> Result<String, SubtitleSearchError> {
    let link = raw_link.trim();
    for scheme in ["https://", "http://"] {
        if let Some(rest) = link.strip_prefix(scheme)
            && !rest.is_empty()
            && !rest.starts_with('/')
        {
            return Ok(link.to_string());
        }
    }
    if let Some(path) = link.strip_prefix('/') {
        let base = base_url.trim().trim_end_matches('/');
        let origin = base
            .split_once("://")
            .map(|(scheme, rest)| {
                let authority = rest.split('/').next().unwrap_or_default();
                format!("{scheme}://{authority}")
            })
            .filter(|origin| !origin.ends_with("://"));
        if let Some(origin) = origin {
            return Ok(format!("{origin}/{path}"));
        }
    }
    Err(SubtitleSearchError::MalformedResponse(
        "download response has an invalid link",
    ))
}

fn parse_download_response(
    base_url: &str,
    body: &str,
) -> Result<SubtitleDownloadTicket, SubtitleSearchError> {
    let value: Value = serde_json::from_str(body).map_err(|_| {
        SubtitleSearchError::MalformedResponse("download response is not valid JSON")
    })?;
    let link = value
        .get("link")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|link| !link.is_empty())
        .ok_or(SubtitleSearchError::MalformedResponse(
            "download response is missing a link",
        ))?;
    let link = resolve_download_link(base_url, link)?;
    let file_name = value
        .get("file_name")
        .and_then(Value::as_str)
        .map(|name| clean_display_text(name, MAX_FILE_NAME_CHARS))
        .filter(|name| !name.is_empty());
    Ok(SubtitleDownloadTicket { link, file_name })
}

#[must_use]
pub(crate) fn opensubtitles_hash_chunks(
    size: u64,
    first_chunk: &[u8],
    last_chunk: &[u8],
) -> String {
    let mut hash = size;
    for chunk in [first_chunk, last_chunk] {
        for word in chunk.as_chunks::<8>().0 {
            hash = hash.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    format!("{hash:016x}")
}

fn read_hash_error(path: &Path, error: &std::io::Error) -> SubtitleSearchError {
    SubtitleSearchError::HashIo(format!("{}: {error}", path.display()))
}

pub(crate) fn opensubtitles_hash_file(path: &Path) -> Result<String, SubtitleSearchError> {
    let mut file = std::fs::File::open(path).map_err(|error| read_hash_error(path, &error))?;
    let size = file
        .metadata()
        .map_err(|error| read_hash_error(path, &error))?
        .len();
    if size < MIN_HASH_FILE_BYTES {
        return Err(SubtitleSearchError::HashFileTooSmall);
    }
    let mut first = vec![0_u8; HASH_CHUNK_LEN];
    let mut last = vec![0_u8; HASH_CHUNK_LEN];
    file.read_exact(&mut first)
        .map_err(|error| read_hash_error(path, &error))?;
    file.seek(SeekFrom::Start(size - HASH_CHUNK_BYTES))
        .map_err(|error| read_hash_error(path, &error))?;
    file.read_exact(&mut last)
        .map_err(|error| read_hash_error(path, &error))?;
    Ok(opensubtitles_hash_chunks(size, &first, &last))
}

#[must_use]
pub(crate) fn local_media_hash(play_target: Option<&str>) -> Option<String> {
    let target = play_target?.trim();
    if target.is_empty() {
        return None;
    }
    let path = Path::new(target);
    if !path.is_file() {
        return None;
    }
    opensubtitles_hash_file(path).ok()
}

fn is_reserved_windows_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[must_use]
pub(crate) fn safe_subtitle_file_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut cleaned = String::with_capacity(base.len().min(MAX_FILE_NAME_CHARS));
    for ch in base.chars().take(MAX_FILE_NAME_CHARS) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' ') {
            cleaned.push(ch);
        } else if !ch.is_control() {
            cleaned.push('_');
        }
    }
    let cleaned = cleaned.trim_matches([' ', '.']);
    let cleaned = cleaned.replace("..", "_");
    let cleaned = cleaned.trim_matches([' ', '.']);
    if cleaned.is_empty() {
        return "subtitle.srt".to_string();
    }
    let (mut stem, extension) = match cleaned.rsplit_once('.') {
        Some((stem, extension))
            if !stem.is_empty() && player_subtitle::subtitle_extension_supported(extension) =>
        {
            (stem.to_string(), extension.to_ascii_lowercase())
        }
        _ => (cleaned.to_string(), "srt".to_string()),
    };
    stem = stem
        .chars()
        .take(MAX_STEM_CHARS)
        .collect::<String>()
        .trim_matches([' ', '.'])
        .to_string();
    if stem.is_empty() {
        stem = "subtitle".to_string();
    }
    if is_reserved_windows_stem(&stem) {
        stem = format!("subtitle-{stem}");
    }
    format!("{stem}.{extension}")
}

fn split_name_extension(name: &str) -> (&str, &str) {
    name.rsplit_once('.').unwrap_or((name, "srt"))
}

pub(crate) fn write_downloaded_subtitle(
    directory: &Path,
    suggested_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, SubtitleSearchError> {
    if bytes.is_empty() {
        return Err(SubtitleSearchError::EmptyFile);
    }
    if bytes.len() as u64 > MAX_SUBTITLE_FILE_BYTES {
        return Err(SubtitleSearchError::FileTooLarge(MAX_SUBTITLE_FILE_BYTES));
    }
    let safe_name = safe_subtitle_file_name(suggested_name);
    let (stem, extension) = split_name_extension(&safe_name);
    for attempt in 0..COLLISION_ATTEMPTS {
        let file_name = if attempt == 0 {
            safe_name.clone()
        } else {
            format!("{stem}-{attempt}.{extension}")
        };
        let path = directory.join(file_name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = match options.open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(SubtitleSearchError::Io(error.to_string())),
        };
        if let Err(error) = file.write_all(bytes) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(SubtitleSearchError::Io(error.to_string()));
        }
        return Ok(path);
    }
    Err(SubtitleSearchError::Io(
        "could not choose a unique subtitle filename".to_string(),
    ))
}

#[cfg(test)]
mod tests;
