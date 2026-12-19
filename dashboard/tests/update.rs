//! Focused tests for semantic version comparison, official release URL
//! validation, GitHub Releases API response handling, and HTTP transport
//! outcomes (timeout, offline, rate limit, update available) against a local
//! loopback socket.

use std::cmp::Ordering;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::json;
use wrapped_dashboard::types::UpdateCheckResult;
use wrapped_dashboard::update::{
    LATEST_RELEASES_PAGE_URL, REQUEST_TIMEOUT, ResponseHeaders, UpdateSession,
    check_for_updates_with_client, compare_versions, handle_release_response, parse_semver,
    validate_release_url,
};

const OFFICIAL_RELEASE_URL: &str = "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0";

fn test_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(timeout)
        .build()
        .expect("build test HTTP client")
}

#[test]
fn semver_parsing_accepts_optional_v_prefix_and_rejects_invalid_values() {
    assert_eq!(parse_semver("0.1.0").unwrap().to_string(), "0.1.0");
    assert_eq!(parse_semver("v0.2.0").unwrap().to_string(), "0.2.0");
    assert_eq!(
        parse_semver(" V1.2.3-rc.1 ").unwrap().to_string(),
        "1.2.3-rc.1"
    );

    for bad in ["", "   ", "vv0.2.0", "0.2", "v1", "latest", "0.1.0.0"] {
        assert!(parse_semver(bad).is_err(), "expected {bad:?} to fail");
    }
}

#[test]
fn semver_comparison_uses_precedence_not_lexicographic_order() {
    assert_eq!(compare_versions("0.1.0", "v0.1.1").unwrap(), Ordering::Less);
    assert_eq!(compare_versions("0.1.0", "v0.2.0").unwrap(), Ordering::Less);
    assert_eq!(
        compare_versions("0.2.0", "v0.10.0").unwrap(),
        Ordering::Less
    );
    assert_eq!(
        compare_versions("0.1.9", "v0.1.10").unwrap(),
        Ordering::Less
    );
    assert_eq!(compare_versions("0.9.9", "v1.0.0").unwrap(), Ordering::Less);

    assert_eq!(compare_versions("0.1.0", "0.1.0").unwrap(), Ordering::Equal);
    assert_eq!(
        compare_versions("0.1.0", "v0.1.0").unwrap(),
        Ordering::Equal
    );
    assert_eq!(
        compare_versions("0.2.0", "v0.1.9").unwrap(),
        Ordering::Greater
    );

    // Pre-releases sort before their matching stable release and compare numerically.
    assert_eq!(
        compare_versions("0.2.0-beta.1", "v0.2.0").unwrap(),
        Ordering::Less
    );
    assert_eq!(
        compare_versions("0.2.0-alpha.2", "v0.2.0-alpha.10").unwrap(),
        Ordering::Less
    );

    // Build metadata is ignored for SemVer 2.0.0 precedence.
    assert_eq!(
        compare_versions("0.1.0+abc1234", "v0.1.0+def5678").unwrap(),
        Ordering::Equal
    );
}

#[test]
fn release_url_validation_allows_only_official_github_releases_pages() {
    assert_eq!(
        LATEST_RELEASES_PAGE_URL,
        "https://github.com/Peaperfish/wrapped/releases/latest"
    );
    assert_eq!(
        validate_release_url(LATEST_RELEASES_PAGE_URL).unwrap(),
        LATEST_RELEASES_PAGE_URL
    );
    assert_eq!(
        validate_release_url(OFFICIAL_RELEASE_URL).unwrap(),
        OFFICIAL_RELEASE_URL
    );
    assert_eq!(
        validate_release_url("https://github.com/Peaperfish/wrapped/releases").unwrap(),
        "https://github.com/Peaperfish/wrapped/releases"
    );
    assert!(
        validate_release_url("https://github.com/peaperfish/wrapped/releases/tag/v0.2.0").is_ok()
    );

    let rejected = [
        "",
        "http://github.com/Peaperfish/wrapped/releases/latest",
        "http://github.com/Peaperfish/wrapped/releases/tag/v0.2.0",
        "https://github.com/other/wrapped/releases/tag/v0.2.0",
        "https://github.com/Peaperfish/other/releases/latest",
        "https://github.com/Peaperfish/other/releases/tag/v0.2.0",
        "https://github.com/Peaperfish/wrapped/issues/1",
        "https://github.com.evil.example/Peaperfish/wrapped/releases/tag/v0.2.0",
        "https://github.com:8443/Peaperfish/wrapped/releases/tag/v0.2.0",
        "https://user@github.com/Peaperfish/wrapped/releases/tag/v0.2.0",
        "https://github.com/Peaperfish/wrapped/releases/latest?ref=test",
        "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0?download=1",
        "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0#section",
        "https://github.com/Peaperfish/wrapped/releases/../../other/repo",
        "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0\n",
        "javascript:alert(1)",
    ];
    for url in rejected {
        assert!(
            validate_release_url(url).is_err(),
            "expected {url:?} to be rejected"
        );
    }
}

#[test]
fn response_handler_detects_update_available_and_up_to_date() {
    let body = serde_json::to_vec(&json!({
        "tag_name": "v0.2.0",
        "name": "Wrapped 0.2.0",
        "html_url": OFFICIAL_RELEASE_URL,
        "published_at": "2026-12-18T12:00:00Z",
        "draft": false,
        "prerelease": false
    }))
    .unwrap();

    assert_eq!(
        handle_release_response("0.1.0", 200, &ResponseHeaders::default(), &body, 0),
        UpdateCheckResult::UpdateAvailable {
            current_version: "0.1.0".to_string(),
            latest_version: "0.2.0".to_string(),
            release_url: OFFICIAL_RELEASE_URL.to_string(),
            release_name: Some("Wrapped 0.2.0".to_string()),
            published_at: Some("2026-12-18T12:00:00Z".to_string()),
        }
    );

    assert_eq!(
        handle_release_response("0.2.0", 200, &ResponseHeaders::default(), &body, 0),
        UpdateCheckResult::UpToDate {
            current_version: "0.2.0".to_string(),
            latest_version: "0.2.0".to_string(),
        }
    );

    assert_eq!(
        handle_release_response("0.3.0", 200, &ResponseHeaders::default(), &body, 0),
        UpdateCheckResult::UpToDate {
            current_version: "0.3.0".to_string(),
            latest_version: "0.2.0".to_string(),
        }
    );
}

#[test]
fn response_handler_detects_github_rate_limits() {
    let headers = ResponseHeaders {
        rate_limit_remaining: Some("0".to_string()),
        rate_limit_reset: Some("1800000000".to_string()),
        retry_after: None,
    };
    assert_eq!(
        handle_release_response("0.1.0", 403, &headers, b"{}", 1_700_000_000_000),
        UpdateCheckResult::RateLimited {
            reset_at_ms: Some(1_800_000_000_000),
        }
    );

    let secondary_body = serde_json::to_vec(&json!({
        "message": "You have exceeded a secondary rate limit."
    }))
    .unwrap();
    let retry_headers = ResponseHeaders {
        rate_limit_remaining: Some("59".to_string()),
        rate_limit_reset: None,
        retry_after: Some("120".to_string()),
    };
    assert_eq!(
        handle_release_response("0.1.0", 403, &retry_headers, &secondary_body, 1_000_000),
        UpdateCheckResult::RateLimited {
            reset_at_ms: Some(1_120_000),
        }
    );

    assert_eq!(
        handle_release_response("0.1.0", 429, &ResponseHeaders::default(), b"", 1_000_000),
        UpdateCheckResult::RateLimited { reset_at_ms: None }
    );

    // HTTP-date Retry-After header (RFC 7231 / RFC 2822).
    let http_date_headers = ResponseHeaders {
        rate_limit_remaining: None,
        rate_limit_reset: None,
        retry_after: Some("Sat, 19 Dec 2026 10:30:00 GMT".to_string()),
    };
    assert_eq!(
        handle_release_response("0.1.0", 429, &http_date_headers, b"{}", 1_700_000_000_000),
        UpdateCheckResult::RateLimited {
            reset_at_ms: Some(1_797_676_200_000),
        }
    );
}

#[test]
fn response_handler_rejects_malformed_untrusted_or_error_responses() {
    // Non-rate-limit 403, 404, 500
    assert!(matches!(
        handle_release_response("0.1.0", 403, &ResponseHeaders::default(), b"{}", 0),
        UpdateCheckResult::Error { .. }
    ));
    assert!(matches!(
        handle_release_response("0.1.0", 404, &ResponseHeaders::default(), b"{}", 0),
        UpdateCheckResult::Error { .. }
    ));
    assert!(matches!(
        handle_release_response("0.1.0", 500, &ResponseHeaders::default(), b"", 0),
        UpdateCheckResult::Error { .. }
    ));

    // Malformed JSON
    assert!(matches!(
        handle_release_response("0.1.0", 200, &ResponseHeaders::default(), b"not json", 0),
        UpdateCheckResult::Error { .. }
    ));

    // Draft / prerelease / bad tag / untrusted URL
    for payload in [
        json!({ "tag_name": "v0.2.0", "html_url": OFFICIAL_RELEASE_URL, "draft": true }),
        json!({ "tag_name": "v0.2.0", "html_url": OFFICIAL_RELEASE_URL, "prerelease": true }),
        json!({ "tag_name": "release-2", "html_url": OFFICIAL_RELEASE_URL }),
        json!({ "tag_name": "v0.2.0", "html_url": "https://example.com/releases/v0.2.0" }),
    ] {
        let bytes = serde_json::to_vec(&payload).unwrap();
        assert!(
            matches!(
                handle_release_response("0.1.0", 200, &ResponseHeaders::default(), &bytes, 0),
                UpdateCheckResult::Error { .. }
            ),
            "expected error for payload {payload}"
        );
    }

    // Oversized body
    let huge = vec![b' '; 1024 * 1024 + 1];
    assert!(matches!(
        handle_release_response("0.1.0", 200, &ResponseHeaders::default(), &huge, 0),
        UpdateCheckResult::Error { .. }
    ));
}

#[test]
fn http_transport_sends_minimal_headers_and_parses_update_available() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = serde_json::to_string(&json!({
        "tag_name": "v0.2.0",
        "name": "Wrapped 0.2.0",
        "html_url": OFFICIAL_RELEASE_URL,
        "published_at": "2026-12-18T12:00:00Z"
    }))
    .unwrap();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        stream.write_all(response.as_bytes()).unwrap();
        req
    });

    let client = test_client(REQUEST_TIMEOUT);
    let url = format!("http://{addr}/repos/Peaperfish/wrapped/releases/latest");
    let result =
        tauri::async_runtime::block_on(check_for_updates_with_client(&client, &url, "0.1.0"));
    let raw_req = server.join().unwrap().to_ascii_lowercase();

    assert!(raw_req.starts_with("get /repos/peaperfish/wrapped/releases/latest http/1.1\r\n"));
    assert!(raw_req.contains("user-agent: wrapped/0.1.0\r\n"));
    assert!(raw_req.contains("accept: application/vnd.github+json\r\n"));
    assert!(raw_req.contains("x-github-api-version: 2022-11-28\r\n"));
    assert_eq!(
        result,
        UpdateCheckResult::UpdateAvailable {
            current_version: "0.1.0".to_string(),
            latest_version: "0.2.0".to_string(),
            release_url: OFFICIAL_RELEASE_URL.to_string(),
            release_name: Some("Wrapped 0.2.0".to_string()),
            published_at: Some("2026-12-18T12:00:00Z".to_string()),
        }
    );
}

#[test]
fn http_transport_classifies_timeout_offline_and_rate_limit() {
    // Timeout: accept the TCP connection and hold it open until the client times out.
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
        });
        let client = test_client(Duration::from_millis(120));
        let url = format!("http://{addr}/releases/latest");
        let result =
            tauri::async_runtime::block_on(check_for_updates_with_client(&client, &url, "0.1.0"));
        let _ = done_tx.send(());
        server.join().unwrap();
        assert_eq!(result, UpdateCheckResult::Timeout);
    }

    // Offline / unreachable: connect to a closed loopback port.
    // Windows retries refused loopback SYNs for ~2 s before surfacing
    // WSAECONNREFUSED, so use the production timeout (10 s) rather than a
    // 2 s timeout that races with Windows's retry window.
    {
        let addr = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };
        let client = test_client(REQUEST_TIMEOUT);
        let url = format!("http://{addr}/releases/latest");
        let result =
            tauri::async_runtime::block_on(check_for_updates_with_client(&client, &url, "0.1.0"));
        assert_eq!(result, UpdateCheckResult::Offline);
    }

    // Rate limit over HTTP (429 + Retry-After).
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let reply = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 45\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let client = test_client(REQUEST_TIMEOUT);
        let url = format!("http://{addr}/releases/latest");
        let result =
            tauri::async_runtime::block_on(check_for_updates_with_client(&client, &url, "0.1.0"));
        assert!(matches!(
            result,
            UpdateCheckResult::RateLimited {
                reset_at_ms: Some(_)
            }
        ));
        server.join().unwrap();
    }
}

#[test]
fn session_blocks_repeated_requests_before_rate_limit_reset_and_allows_after() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = Arc::clone(&hits);

    let ok_body = serde_json::to_string(&json!({
        "tag_name": "v0.2.0",
        "name": "Wrapped 0.2.0",
        "html_url": OFFICIAL_RELEASE_URL,
        "published_at": "2026-12-18T12:00:00Z"
    }))
    .unwrap();

    let server = thread::spawn(move || {
        // Expect exactly 2 HTTP requests: the initial 403 rate limit and the retry at/after reset.
        for i in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            server_hits.fetch_add(1, AtomicOrdering::SeqCst);
            let reply = if i == 0 {
                "HTTP/1.1 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: 1700000060\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string()
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
                    ok_body.len()
                )
            };
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });

    let session = UpdateSession::new();
    let client = test_client(REQUEST_TIMEOUT);
    let url = format!("http://{addr}/repos/Peaperfish/wrapped/releases/latest");
    let t0 = 1_700_000_000_000;
    let reset_ms = 1_700_000_060_000;

    // 1. First request hits server and records the known reset timestamp.
    let first =
        tauri::async_runtime::block_on(session.check_with_client_at(&client, &url, "0.1.0", t0));
    assert_eq!(
        first,
        UpdateCheckResult::RateLimited {
            reset_at_ms: Some(reset_ms)
        }
    );
    assert_eq!(hits.load(AtomicOrdering::SeqCst), 1);
    assert_eq!(session.active_rate_limit_reset(t0 + 1_000), Some(reset_ms));

    // 2. Repeated request before reset returns RateLimited without hitting the server.
    let second = tauri::async_runtime::block_on(session.check_with_client_at(
        &client,
        &url,
        "0.1.0",
        reset_ms - 1,
    ));
    assert_eq!(
        second,
        UpdateCheckResult::RateLimited {
            reset_at_ms: Some(reset_ms)
        }
    );
    assert_eq!(hits.load(AtomicOrdering::SeqCst), 1);

    // 3. Request at/after reset hits the server, succeeds, and clears the cooldown.
    let third = tauri::async_runtime::block_on(
        session.check_with_client_at(&client, &url, "0.1.0", reset_ms),
    );
    assert_eq!(
        third,
        UpdateCheckResult::UpdateAvailable {
            current_version: "0.1.0".to_string(),
            latest_version: "0.2.0".to_string(),
            release_url: OFFICIAL_RELEASE_URL.to_string(),
            release_name: Some("Wrapped 0.2.0".to_string()),
            published_at: Some("2026-12-18T12:00:00Z".to_string()),
        }
    );
    assert_eq!(hits.load(AtomicOrdering::SeqCst), 2);
    assert_eq!(session.active_rate_limit_reset(reset_ms), None);

    server.join().unwrap();
}

#[test]
fn session_does_not_block_on_unknown_or_past_reset_or_other_failures() {
    let session = UpdateSession::new();
    let now = 1_700_000_000_000;

    session.record_result(&UpdateCheckResult::RateLimited { reset_at_ms: None }, now);
    assert_eq!(session.active_rate_limit_reset(now), None);

    session.record_result(
        &UpdateCheckResult::RateLimited {
            reset_at_ms: Some(now),
        },
        now,
    );
    assert_eq!(session.active_rate_limit_reset(now), None);

    session.record_result(
        &UpdateCheckResult::RateLimited {
            reset_at_ms: Some(now - 5_000),
        },
        now,
    );
    assert_eq!(session.active_rate_limit_reset(now), None);

    for non_success in [
        UpdateCheckResult::Timeout,
        UpdateCheckResult::Offline,
        UpdateCheckResult::Error {
            message: "GitHub returned HTTP 500 while checking for updates.".to_string(),
        },
    ] {
        assert!(!matches!(non_success, UpdateCheckResult::UpToDate { .. }));
        session.record_result(&non_success, now);
        assert_eq!(session.active_rate_limit_reset(now), None);
    }
}
