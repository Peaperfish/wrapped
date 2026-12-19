//! Manual software update checks against the official GitHub Releases API.
//!
//! * Runs only when the user presses "Check for Updates" in Settings → General.
//! * Sends a single read-only GET request to the official Peaperfish/wrapped
//!   latest-release endpoint with no tracking data, cookies, or telemetry.
//! * Respects known GitHub rate-limit reset timestamps during the current
//!   dashboard session so repeated checks before the reset do not send extra
//!   requests.
//! * Compares versions using SemVer 2.0.0 precedence (`semver::Version::cmp_precedence`).
//! * Never downloads or installs binaries; "View Releases" and "View Release"
//!   open validated official GitHub release pages in the user's default browser.

use std::cmp::Ordering;
use std::error::Error as StdError;
use std::io::ErrorKind;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{ACCEPT, HeaderMap, HeaderValue, RETRY_AFTER, USER_AGENT};
use semver::Version;
use serde::Deserialize;

use crate::types::UpdateCheckResult;

/// Official GitHub Releases API endpoint for Wrapped.
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Peaperfish/wrapped/releases/latest";

/// Official GitHub Releases page opened by the always-available "View Releases" action.
pub const LATEST_RELEASES_PAGE_URL: &str = "https://github.com/Peaperfish/wrapped/releases/latest";

const GITHUB_HOST: &str = "github.com";
const GITHUB_OWNER: &str = "Peaperfish";
const GITHUB_REPO: &str = "wrapped";
const GITHUB_API_VERSION_HEADER: &str = "X-GitHub-Api-Version";
const GITHUB_API_VERSION: &str = "2022-11-28";
const RATE_LIMIT_REMAINING_HEADER: &str = "x-ratelimit-remaining";
const RATE_LIMIT_RESET_HEADER: &str = "x-ratelimit-reset";

/// Overall request timeout for a manual update check.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Hard upper bound on the GitHub API response body (1 MiB).
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Subset of response headers used to detect and describe GitHub rate limits.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResponseHeaders {
    pub rate_limit_remaining: Option<String>,
    pub rate_limit_reset: Option<String>,
    pub retry_after: Option<String>,
}

impl ResponseHeaders {
    fn from_reqwest(headers: &HeaderMap) -> Self {
        let get = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Self {
            rate_limit_remaining: get(RATE_LIMIT_REMAINING_HEADER),
            rate_limit_reset: get(RATE_LIMIT_RESET_HEADER),
            retry_after: headers
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        }
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Deserialize)]
struct GitHubErrorBody {
    #[serde(default)]
    message: Option<String>,
}

/// Parse a semantic version string, allowing a single optional leading `v` or `V`
/// (e.g. `"0.1.0"`, `"v0.2.0"`, `"v0.2.0-rc.1"`).
pub fn parse_semver(raw: &str) -> Result<Version, String> {
    let trimmed = raw.trim();
    let normalized = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(normalized).map_err(|e| format!("invalid semantic version {raw:?}: {e}"))
}

/// Compare two semantic version strings by SemVer 2.0.0 precedence
/// (build metadata is ignored per SemVer 2.0.0 §10).
pub fn compare_versions(current: &str, latest: &str) -> Result<Ordering, String> {
    let current = parse_semver(current)?;
    let latest = parse_semver(latest)?;
    Ok(current.cmp_precedence(&latest))
}

/// Verify that `raw` points to an official `Peaperfish/wrapped` GitHub Releases page.
/// Returns the normalized HTTPS URL string on success.
pub fn validate_release_url(raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || raw.contains("/..")
    {
        return Err("Release URL is invalid.".to_string());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "Release URL is not valid.".to_string())?;
    if url.scheme() != "https" {
        return Err("Release URL must use HTTPS.".to_string());
    }
    if url.host_str() != Some(GITHUB_HOST) || url.port().is_some() {
        return Err("Release URL must point to github.com.".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Release URL must not contain credentials.".to_string());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("Release URL must not contain query parameters or fragments.".to_string());
    }
    let segments: Vec<&str> = url
        .path_segments()
        .map(Iterator::collect)
        .unwrap_or_default();
    if segments.len() < 3
        || !segments[0].eq_ignore_ascii_case(GITHUB_OWNER)
        || !segments[1].eq_ignore_ascii_case(GITHUB_REPO)
        || segments[2] != "releases"
        || segments.iter().any(|s| *s == "." || *s == "..")
    {
        return Err(
            "Release URL must point to the official Peaperfish/wrapped GitHub Releases page."
                .to_string(),
        );
    }
    Ok(url.to_string())
}

fn parse_rate_limit_reset_ms(headers: &ResponseHeaders, now_ms: i64) -> Option<i64> {
    if let Some(retry_after) = headers.retry_after.as_deref() {
        let trimmed = retry_after.trim();
        if let Ok(secs) = trimmed.parse::<i64>()
            && secs >= 0
        {
            return secs.checked_mul(1000).and_then(|ms| now_ms.checked_add(ms));
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(trimmed) {
            let ms = dt.timestamp_millis();
            if ms > 0 {
                return Some(ms);
            }
        }
    }
    if let Some(reset) = headers.rate_limit_reset.as_deref()
        && let Ok(epoch_secs) = reset.trim().parse::<i64>()
        && epoch_secs > 0
    {
        return epoch_secs.checked_mul(1000);
    }
    None
}

fn body_mentions_rate_limit(body: &[u8]) -> bool {
    serde_json::from_slice::<GitHubErrorBody>(body)
        .ok()
        .and_then(|err| err.message)
        .is_some_and(|msg| msg.to_ascii_lowercase().contains("rate limit"))
}

fn is_rate_limited(status: u16, headers: &ResponseHeaders, body: &[u8]) -> bool {
    if status == 429 {
        return true;
    }
    if status == 403 {
        return headers.rate_limit_remaining.as_deref().map(str::trim) == Some("0")
            || headers.retry_after.is_some()
            || body_mentions_rate_limit(body);
    }
    false
}

/// Pure interpretation of a GitHub Releases API HTTP response.
pub fn handle_release_response(
    current_version: &str,
    status: u16,
    headers: &ResponseHeaders,
    body: &[u8],
    now_ms: i64,
) -> UpdateCheckResult {
    if body.len() > MAX_RESPONSE_BYTES {
        return UpdateCheckResult::Error {
            message: "GitHub returned an unexpectedly large response.".to_string(),
        };
    }

    if is_rate_limited(status, headers, body) {
        return UpdateCheckResult::RateLimited {
            reset_at_ms: parse_rate_limit_reset_ms(headers, now_ms),
        };
    }

    if status == 404 {
        return UpdateCheckResult::Error {
            message: "No published GitHub releases were found for Wrapped.".to_string(),
        };
    }

    if status != 200 {
        return UpdateCheckResult::Error {
            message: format!("GitHub returned HTTP {status} while checking for updates."),
        };
    }

    let release: GitHubRelease = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(_) => {
            return UpdateCheckResult::Error {
                message: "Could not read the GitHub release response.".to_string(),
            };
        }
    };

    if release.draft || release.prerelease {
        return UpdateCheckResult::Error {
            message: "GitHub did not return a published stable release.".to_string(),
        };
    }

    let current = match parse_semver(current_version) {
        Ok(v) => v,
        Err(_) => {
            return UpdateCheckResult::Error {
                message: format!(
                    "Installed version ({current_version}) is not a valid semantic version."
                ),
            };
        }
    };

    let latest = match parse_semver(&release.tag_name) {
        Ok(v) => v,
        Err(_) => {
            return UpdateCheckResult::Error {
                message: format!(
                    "Latest release tag ({}) is not a valid semantic version.",
                    release.tag_name
                ),
            };
        }
    };

    let release_url = match validate_release_url(&release.html_url) {
        Ok(u) => u,
        Err(message) => return UpdateCheckResult::Error { message },
    };

    let release_name = release
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let published_at = release
        .published_at
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match current.cmp_precedence(&latest) {
        Ordering::Less => UpdateCheckResult::UpdateAvailable {
            current_version: current.to_string(),
            latest_version: latest.to_string(),
            release_url,
            release_name,
            published_at,
        },
        Ordering::Equal | Ordering::Greater => UpdateCheckResult::UpToDate {
            current_version: current.to_string(),
            latest_version: latest.to_string(),
        },
    }
}

fn now_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn classify_reqwest_error(err: &reqwest::Error) -> UpdateCheckResult {
    if err.is_timeout() {
        return UpdateCheckResult::Timeout;
    }
    if err.is_connect() {
        return UpdateCheckResult::Offline;
    }
    let mut source: Option<&(dyn StdError + 'static)> = err.source();
    while let Some(cur) = source {
        if let Some(io) = cur.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                ErrorKind::TimedOut => UpdateCheckResult::Timeout,
                ErrorKind::NotConnected
                | ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::AddrNotAvailable
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown => UpdateCheckResult::Offline,
                _ => UpdateCheckResult::Error {
                    message: "Could not complete the update check.".to_string(),
                },
            };
        }
        source = cur.source();
    }
    UpdateCheckResult::Error {
        message: "Could not complete the update check.".to_string(),
    }
}

/// Build the minimal HTTP client for a manual update check.
fn build_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        .build()
        .map_err(|e| format!("Could not initialize the HTTP client: {e}"))
}

/// Session-scoped state for manual update checks within one dashboard run.
///
/// Tracks a known GitHub rate-limit reset timestamp so repeated manual checks
/// before the reset do not send additional HTTP requests. Never persisted across
/// sessions and never triggers automatic polling.
#[derive(Debug, Default)]
pub struct UpdateSession {
    rate_limit_reset_at_ms: Mutex<Option<i64>>,
}

impl UpdateSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the active rate-limit reset timestamp (UTC ms) if it is still in
    /// the future, clearing any expired timestamp.
    pub fn active_rate_limit_reset(&self, now_ms: i64) -> Option<i64> {
        let mut guard = self
            .rate_limit_reset_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match *guard {
            Some(reset) if now_ms < reset => Some(reset),
            Some(_) => {
                *guard = None;
                None
            }
            None => None,
        }
    }

    /// Record the outcome of an update check at `now_ms`.
    pub fn record_result(&self, result: &UpdateCheckResult, now_ms: i64) {
        let mut guard = self
            .rate_limit_reset_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match result {
            UpdateCheckResult::RateLimited {
                reset_at_ms: Some(reset),
            } if *reset > now_ms => {
                *guard = Some(*reset);
            }
            UpdateCheckResult::UpToDate { .. } | UpdateCheckResult::UpdateAvailable { .. } => {
                *guard = None;
            }
            _ => {
                if guard.is_some_and(|reset| now_ms >= reset) {
                    *guard = None;
                }
            }
        }
    }

    /// Query the official GitHub Releases API once unless a known rate-limit
    /// reset timestamp from this session has not yet elapsed.
    pub async fn check_for_updates(&self, current_version: &str) -> UpdateCheckResult {
        if let Some(reset_at_ms) = self.active_rate_limit_reset(now_utc_ms()) {
            return UpdateCheckResult::RateLimited {
                reset_at_ms: Some(reset_at_ms),
            };
        }
        let result = check_for_updates(current_version).await;
        self.record_result(&result, now_utc_ms());
        result
    }

    /// Execute an update check against `url` using `client` with session-level
    /// rate-limit enforcement against a supplied clock (`now_ms`).
    pub async fn check_with_client_at(
        &self,
        client: &reqwest::Client,
        url: &str,
        current_version: &str,
        now_ms: i64,
    ) -> UpdateCheckResult {
        if let Some(reset_at_ms) = self.active_rate_limit_reset(now_ms) {
            return UpdateCheckResult::RateLimited {
                reset_at_ms: Some(reset_at_ms),
            };
        }
        let result =
            check_for_updates_with_client_at(client, url, current_version, || now_ms).await;
        self.record_result(&result, now_ms);
        result
    }
}

/// Query the official `Peaperfish/wrapped` GitHub Releases API once.
pub async fn check_for_updates(current_version: &str) -> UpdateCheckResult {
    let client = match build_client(REQUEST_TIMEOUT) {
        Ok(c) => c,
        Err(message) => return UpdateCheckResult::Error { message },
    };
    check_for_updates_with_client(&client, LATEST_RELEASE_API_URL, current_version).await
}

/// Execute the update check against `url` using `client` (allows offline tests
/// against a local mock HTTP server).
pub async fn check_for_updates_with_client(
    client: &reqwest::Client,
    url: &str,
    current_version: &str,
) -> UpdateCheckResult {
    check_for_updates_with_client_at(client, url, current_version, now_utc_ms).await
}

async fn check_for_updates_with_client_at(
    client: &reqwest::Client,
    url: &str,
    current_version: &str,
    now_ms: impl Fn() -> i64,
) -> UpdateCheckResult {
    let user_agent = format!("Wrapped/{current_version}");
    let ua_header = match HeaderValue::from_str(&user_agent) {
        Ok(v) => v,
        Err(_) => HeaderValue::from_static("Wrapped"),
    };

    let response = match client
        .get(url)
        .header(USER_AGENT, ua_header)
        .header(ACCEPT, "application/vnd.github+json")
        .header(GITHUB_API_VERSION_HEADER, GITHUB_API_VERSION)
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => return classify_reqwest_error(&err),
    };

    let status = response.status().as_u16();
    let headers = ResponseHeaders::from_reqwest(response.headers());
    let mut body = Vec::new();
    let mut response = response;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                    return UpdateCheckResult::Error {
                        message: "GitHub returned an unexpectedly large response.".to_string(),
                    };
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(err) => return classify_reqwest_error(&err),
        }
    }

    handle_release_response(current_version, status, &headers, &body, now_ms())
}

/// Open a validated official `Peaperfish/wrapped` GitHub release page in the
/// user's default browser.
pub fn open_release_url(raw_url: &str) -> Result<(), String> {
    let url = validate_release_url(raw_url)?;
    let status = if cfg!(target_os = "macos") {
        wrapped_core::background_command("/usr/bin/open")
            .arg(&url)
            .status()
    } else if cfg!(windows) {
        wrapped_core::background_command("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .status()
    } else {
        wrapped_core::background_command("xdg-open")
            .arg(&url)
            .status()
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!(
            "Could not open the release page (exit status {}).",
            s.code()
                .map_or_else(|| "unknown".to_string(), |c| c.to_string())
        )),
        Err(e) => Err(format!("Could not open the release page: {e}")),
    }
}
