//! Provider tests against a local mock HTTP server.
//!
//! Nothing here contacts Pocket Casts, a publisher, a watch or the network outside `127.0.0.1`.
//! The fixtures use obvious fake ids, titles and credentials.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::demo;
use super::download::download_cap;
use super::pocketcasts::{PocketCastsClient, PocketCastsError};
use super::store::ProviderStore;
use super::{POCKET_CASTS_ID, ProviderError, Providers, TempDownload, episode_file_name};
use crate::error::CommandError;
use crate::state::AppState;

#[derive(Clone)]
struct Route {
    method: &'static str,
    path: String,
    status: u16,
    body: Vec<u8>,
    delay: Duration,
    /// When false the mock omits `Content-Length`, like a chunked publisher response.
    content_length: bool,
    /// Extra response headers, e.g. `Location` for a redirect or `Content-Encoding: gzip`.
    headers: Vec<(&'static str, String)>,
    /// When set, the route answers only a request carrying this `Content-Type`.
    content_type: Option<&'static str>,
}

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    authorization: Option<String>,
    content_type: Option<String>,
    body: String,
}

struct MockServer {
    base: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

async fn mock_server(routes: Vec<Route>) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let address = listener.local_addr().expect("address");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let routes = Arc::new(routes);
    let log = Arc::clone(&requests);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let Some(request) = read_request(&mut socket).await else {
                    return;
                };
                log.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(request.clone());
                let route = routes.iter().find(|route| {
                    route.method == request.method
                        && route.path == request.path
                        && route.content_type.is_none_or(|content_type| {
                            request.content_type.as_deref() == Some(content_type)
                        })
                });
                let (status, body, delay, content_length, headers) = route.map_or(
                    (404, b"{}".to_vec(), Duration::ZERO, true, Vec::new()),
                    |route| {
                        (
                            route.status,
                            route.body.clone(),
                            route.delay,
                            route.content_length,
                            route.headers.clone(),
                        )
                    },
                );
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let extra: String = headers
                    .iter()
                    .map(|(name, value)| format!("{name}: {value}\r\n"))
                    .collect();
                let head = if content_length {
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}Connection: close\r\n\r\n"
                    )
                };
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    MockServer {
        base: format!("http://{address}"),
        requests,
    }
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> Option<Recorded> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    let header_end = loop {
        let read = socket.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
            break position + 4;
        }
        if buffer.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut authorization = None;
    let mut content_type = None;
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            if name == "authorization" {
                authorization = Some(value.trim().to_owned());
            }
            if name == "content-type" {
                content_type = Some(value.trim().to_owned());
            }
            if name == "content-length" {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    while buffer.len() < header_end + content_length {
        let read = socket.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body = String::from_utf8_lossy(&buffer[header_end..]).into_owned();
    Some(Recorded {
        method,
        path,
        authorization,
        content_type,
        body,
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn json_route(method: &'static str, path: &str, body: &str) -> Route {
    Route {
        method,
        path: path.to_owned(),
        status: 200,
        body: body.as_bytes().to_vec(),
        delay: Duration::ZERO,
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }
}

fn status_route(method: &'static str, path: &str, status: u16) -> Route {
    Route {
        method,
        path: path.to_owned(),
        status,
        body: b"{}".to_vec(),
        delay: Duration::ZERO,
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }
}

fn providers(server: &MockServer, directory: &std::path::Path) -> Providers {
    Providers::with_client(
        ProviderStore::new(directory.join("pocketcasts.json")),
        PocketCastsClient::new(server.base.clone(), server.base.clone()),
    )
}

fn requests(server: &MockServer) -> Vec<Recorded> {
    server
        .requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

#[tokio::test]
async fn sign_in_stores_only_the_token() {
    let server = mock_server(vec![json_route(
        "POST",
        "/user/login",
        r#"{"token":"token-example","uuid":"user-example"}"#,
    )])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");

    let status = providers
        .sign_in("demo@example.test", "password-example")
        .await
        .expect("sign in");
    assert!(status.signed_in);
    assert!(status.consent_accepted);
    assert_eq!(status.provider, POCKET_CASTS_ID);
    assert_eq!(
        providers.store().token().expect("token").as_deref(),
        Some("token-example")
    );

    let text = std::fs::read_to_string(directory.path().join("pocketcasts.json")).expect("file");
    assert!(text.contains("token-example"));
    assert!(!text.contains("demo@example.test"));
    assert!(!text.contains("password-example"));

    let requests = requests(&server);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, "/user/login");
    assert!(
        requests[0].authorization.is_none(),
        "sign-in itself carries no bearer token"
    );
    assert!(requests[0].body.contains("\"scope\":\"webplayer\""));
}

#[tokio::test]
async fn a_rejected_login_is_a_clear_error_and_stores_nothing() {
    let server = mock_server(vec![status_route("POST", "/user/login", 401)]).await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");

    let error = providers
        .sign_in("demo@example.test", "wrong-example")
        .await
        .expect_err("rejected");
    assert!(matches!(error, ProviderError::Rejected));
    assert_eq!(providers.store().token().expect("token"), None);
}

#[tokio::test]
async fn a_malformed_login_response_is_a_readable_error_without_a_body() {
    let server = mock_server(vec![json_route("POST", "/user/login", "not json")]).await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");

    let error = providers
        .sign_in("demo@example.test", "password-example")
        .await
        .expect_err("malformed");
    assert!(matches!(error, ProviderError::Api(PocketCastsError::Json)));
    assert_eq!(
        error.to_string(),
        "Pocket Casts returned a response this app could not read."
    );
    assert_eq!(providers.store().token().expect("token"), None);
}

#[tokio::test]
async fn a_401_on_a_list_clears_the_token_and_asks_for_a_new_sign_in() {
    let server = mock_server(vec![status_route("POST", "/user/podcast/list", 401)]).await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers
        .store()
        .set_token("stale-token-example")
        .expect("token");

    let error = providers.subscriptions().await.expect_err("expired");
    assert!(matches!(error, ProviderError::Expired));
    assert_eq!(
        error.to_string(),
        "Sign in to Pocket Casts again.",
        "the command error the UI sees "
    );
    assert_eq!(providers.store().token().expect("token"), None);
    assert!(
        providers.store().consent().expect("consent"),
        "an expired token does not revoke the network notice"
    );
}

#[tokio::test]
async fn listing_parses_tolerant_podcasts_and_episodes() {
    let server = mock_server(vec![
        json_route(
            "POST",
            "/user/podcast/list",
            r#"{"podcasts":[{"uuid":"show-1","title":"Example Show","author":"Example Studio"},{"uuid":"show-2","title":"No author"}]}"#,
        ),
        json_route(
            "POST",
            "/user/new_releases",
            r#"{"episodes":[{"uuid":"ep-1","title":"One","url":"https://publisher.example/one.mp3","podcastTitle":"Example Show","duration":60}]}"#,
        ),
        json_route(
            "POST",
            "/up_next/list",
            r#"{"episodes":{"ep-2":{"title":"Two","url":"https://publisher.example/two.m4a"},"ep-3":{"uuid":"ep-3","title":"Three","url":"https://publisher.example/three.mp3","fileType":"audio/mpeg","fileSize":123,"podcast":{"uuid":"show-1","title":"Example Show"}}}}"#,
        ),
        json_route(
            "GET",
            "/podcast/full/show-1",
            r#"{"podcast":{"uuid":"show-1","title":"Example Show","episodes":[{"uuid":"ep-4","title":"Four","url":"https://publisher.example/four.flac","file_type":"audio/flac","file_size":456,"published":"2026-11-20T10:00:00Z"}]}}"#,
        ),
    ])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let podcasts = providers.subscriptions().await.expect("podcasts");
    assert_eq!(podcasts.len(), 2);
    assert_eq!(podcasts[0].artist, "Example Studio");
    assert_eq!(podcasts[1].artist, "");
    assert!(
        requests(&server)
            .iter()
            .any(|request| request.path == "/user/podcast/list"
                && request.authorization.as_deref() == Some("Bearer token-example")),
        "the list request carries the saved bearer token"
    );

    let releases = providers.new_releases().await.expect("releases");
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].size_bytes, None, "missing size is tolerated");
    assert_eq!(releases[0].format.as_deref(), Some("mp3"));

    let up_next = providers.up_next().await.expect("up next");
    assert_eq!(up_next.len(), 2);
    assert!(up_next.iter().any(|item| item.id == "ep-2"));
    let three = up_next.iter().find(|item| item.id == "ep-3").expect("ep-3");
    assert_eq!(three.artist, "Example Show");
    assert_eq!(three.size_bytes, Some(123));

    let episodes = providers
        .podcast_episodes("show-1")
        .await
        .expect("episodes");
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].artist, "Example Show");
    assert_eq!(episodes[0].format.as_deref(), Some("flac"));
    assert_eq!(episodes[0].size_bytes, Some(456));
}

#[tokio::test]
async fn up_next_and_new_releases_agree_on_the_cover_for_the_same_episode() {
    let show = "11111111-1111-4111-8111-111111111111";
    let expected = format!("https://static.pocketcasts.com/discover/images/280/{show}.jpg");
    // New releases names the show in podcastUuid; the Up Next queue entry uses the bare podcast
    // UUID string seen in UpNextSyncResponse. The same episode must resolve to the same cover.
    // The third row omits the show id and must keep the tab-icon fallback without guessing.
    let server = mock_server(vec![
        json_route(
            "POST",
            "/user/new_releases",
            r#"{"episodes":[
                {"uuid":"ep-1","title":"The same episode","url":"https://publisher.example/ep-1.mp3","podcastUuid":"11111111-1111-4111-8111-111111111111","podcastTitle":"Example Show","duration":60},
                {"uuid":"ep-2","title":"Another episode","url":"https://publisher.example/ep-2.mp3","podcastUuid":"11111111-1111-4111-8111-111111111111","podcastTitle":"Example Show"}
            ]}"#,
        ),
        json_route(
            "POST",
            "/up_next/list",
            r#"{"episodes":[
                {"uuid":"ep-1","title":"The same episode","url":"https://publisher.example/ep-1.mp3","podcast":"11111111-1111-4111-8111-111111111111","published":"2026-11-20T10:00:00Z"},
                {"uuid":"ep-3","title":"No show id","url":"https://publisher.example/ep-3.mp3"},
                {"uuid":"ep-2","title":"Another episode","url":"https://publisher.example/ep-2.mp3","podcast":"11111111-1111-4111-8111-111111111111"}
            ]}"#,
        ),
    ])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let releases = providers.new_releases().await.expect("releases");
    let queue = providers.up_next().await.expect("up next");
    assert_eq!(
        queue
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ep-1", "ep-3", "ep-2"],
        "the response order is the queue order"
    );
    assert_eq!(queue[0].id, releases[0].id);
    assert_eq!(queue[0].title, releases[0].title);
    assert_eq!(queue[0].url, releases[0].url);
    assert_eq!(queue[0].image_url.as_deref(), Some(expected.as_str()));
    assert_eq!(queue[0].image_url, releases[0].image_url);
    assert_eq!(queue[0].podcast_id.as_deref(), Some(show));
    assert_eq!(queue[1].image_url, None, "a missing show id is not guessed");
    assert_eq!(queue[1].podcast_id, None);
    assert_eq!(queue[2].image_url.as_deref(), Some(expected.as_str()));

    let requests = requests(&server);
    assert_eq!(
        requests.len(),
        2,
        "artwork comes from the two listings, with no enrichment request"
    );
    assert!(requests.iter().all(|request| {
        request.path == "/user/new_releases" || request.path == "/up_next/list"
    }));
}

#[tokio::test]
async fn no_request_is_made_before_the_notice_is_accepted() {
    let server = mock_server(vec![json_route(
        "POST",
        "/user/login",
        r#"{"token":"token-example"}"#,
    )])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());

    assert!(matches!(
        providers
            .sign_in("demo@example.test", "password-example")
            .await,
        Err(ProviderError::ConsentRequired)
    ));
    assert!(matches!(
        providers.new_releases().await,
        Err(ProviderError::ConsentRequired)
    ));
    assert!(requests(&server).is_empty());

    providers.accept_notice().expect("consent");
    assert!(providers.status().expect("status").consent_accepted);
}

#[tokio::test]
async fn an_oversize_provider_response_stops_before_it_fills_memory() {
    let server = mock_server(vec![Route {
        method: "POST",
        path: "/user/new_releases".to_owned(),
        status: 200,
        // One byte over the cap, with no Content-Length: the streaming counter must stop it.
        body: vec![b'{'; super::pocketcasts::MAX_RESPONSE_BYTES + 1],
        delay: Duration::ZERO,
        content_length: false,
        headers: Vec::new(),
        content_type: Some("application/json"),
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let error = providers.new_releases().await.expect_err("oversize");
    assert!(
        matches!(error, ProviderError::Api(PocketCastsError::TooLarge)),
        "{error}"
    );
}

#[tokio::test]
async fn a_provider_download_refuses_a_non_http_url_before_any_request() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/episode.mp3".to_owned(),
        status: 200,
        body: vec![b'a'; 16],
        delay: Duration::ZERO,
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    let path = directory.path().join("episode.mp3");

    for url in [
        "file:///tmp/episode.mp3".to_owned(),
        "not a url".to_owned(),
        format!(
            "ftp://{}/episode.mp3",
            server.base.trim_start_matches("http://")
        ),
    ] {
        let error = providers
            .download_episode(&url, &path, 4_096, |_, _| {})
            .await
            .expect_err("refused");
        assert!(
            matches!(
                error,
                ProviderError::Download(super::download::DownloadError::UnsupportedUrl)
            ),
            "{error}"
        );
    }
    assert!(
        requests(&server).is_empty(),
        "a refused URL must never reach the network"
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn a_provider_download_accepts_any_http_host() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/episode.mp3".to_owned(),
        status: 200,
        body: vec![b'a'; 16],
        delay: Duration::ZERO,
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    let path = directory.path().join("episode.mp3");

    let url = format!("{}/episode.mp3", server.base);
    let received = providers
        .download_episode(&url, &path, 4_096, |_, _| {})
        .await
        .expect("an HTTP host is downloaded");
    assert_eq!(received, 16);
    assert_eq!(requests(&server).len(), 1);
}

#[tokio::test]
async fn a_download_stops_at_the_cap_and_the_guard_deletes_the_file() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/episode.mp3".to_owned(),
        status: 200,
        body: vec![b'a'; 2_000],
        delay: Duration::ZERO,
        // No Content-Length: the cap has to stop the stream mid-write.
        content_length: false,
        headers: Vec::new(),
        content_type: None,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("episode.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let error = super::download::download_episode(
            &format!("{}/episode.mp3", server.base),
            guard.path(),
            1_000,
            |_, _| {},
        )
        .await
        .expect_err("cap");
        assert!(matches!(
            error,
            super::download::DownloadError::TooLarge { .. }
        ));
        assert!(error.to_string().contains("larger than"));
    }
    assert!(!path.exists(), "the temporary file is removed on failure");

    // A successful download is written, then removed when the guard drops.
    let path = directory.path().join("episode-ok.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let received = super::download::download_episode(
            &format!("{}/episode.mp3", server.base),
            guard.path(),
            4_096,
            |_, _| {},
        )
        .await
        .expect("download");
        assert_eq!(received, 2_000);
        assert!(path.exists());
    }
    assert!(!path.exists());
}

#[tokio::test]
async fn an_empty_download_is_a_failure_and_removes_the_file() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/empty.mp3".to_owned(),
        status: 200,
        body: Vec::new(),
        delay: Duration::ZERO,
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("empty.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let error = super::download::download_episode(
            &format!("{}/empty.mp3", server.base),
            guard.path(),
            4_096,
            |_, _| {},
        )
        .await
        .expect_err("empty");
        assert!(error.to_string().contains("empty file"));
    }
    assert!(!path.exists());
}

#[tokio::test]
async fn demo_lists_never_contact_a_server() {
    let server = mock_server(vec![]).await;
    let directory = tempfile::tempdir().expect("temp dir");
    let _providers = providers(&server, directory.path());

    let status = demo::status();
    assert!(status.demo && status.signed_in && status.consent_accepted);
    assert!(!demo::up_next().is_empty());
    assert!(!demo::new_releases().is_empty());
    assert!(!demo::subscriptions().is_empty());
    assert!(demo::find_episode("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1").is_some());
    assert_eq!(demo::audio_payload().len() as u64, demo::DEMO_AUDIO_BYTES);
    assert!(requests(&server).is_empty());
}

#[tokio::test]
async fn the_upload_lease_covers_the_download_window() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/slow.mp3".to_owned(),
        status: 200,
        body: vec![b'a'; 64],
        delay: Duration::from_millis(150),
        content_length: true,
        headers: Vec::new(),
        content_type: None,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let state = Arc::new(AppState::demo().expect("state"));
    let lease = state
        .begin_upload()
        .expect("a provider upload claims the slot");
    assert!(
        matches!(state.begin_sync(), Err(CommandError::UploadAlreadyRunning)),
        "a sync cannot start while the provider download holds the slot"
    );

    let path = directory.path().join("slow.mp3");
    {
        let guard = TempDownload::new(path);
        super::download::download_episode(
            &format!("{}/slow.mp3", server.base),
            guard.path(),
            4_096,
            |_, _| {},
        )
        .await
        .expect("download");
    }
    drop(lease);
    assert!(
        state.begin_sync().is_ok(),
        "the finished download released the slot"
    );
    state.finish_sync();
}

#[test]
fn the_download_cap_uses_the_watch_space_then_the_hard_ceiling() {
    assert_eq!(download_cap(Some(2)), 2 * 1024 * 1024);
    assert_eq!(
        download_cap(Some(10_000)),
        super::MAX_PROVIDER_DOWNLOAD_BYTES
    );
    assert_eq!(download_cap(None), super::MAX_PROVIDER_DOWNLOAD_BYTES);
}

#[test]
fn a_provider_file_name_is_watch_safe() {
    assert_eq!(
        episode_file_name("The Synthetic Signal", "A one-second silence", "wav"),
        "The Synthetic Signal - A one second silence.wav"
    );
    assert!(episode_file_name("Über", "Café", "mp3").is_ascii());
}

/* ------------------------------------------------------- playlist requests */

/// Gzip with stored (uncompressed) deflate blocks, so the test needs no compressor dependency.
fn gzip_stored(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xff];
    let mut chunks = bytes.chunks(0xffff).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(u8::from(last));
        let length = u16::try_from(chunk.len()).expect("stored block length");
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(bytes).to_le_bytes());
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn pb_varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while value >= 0x80 {
        out.push(u8::try_from(value & 0x7f).expect("byte") | 0x80);
        value >>= 7;
    }
    out.push(u8::try_from(value).expect("byte"));
    out
}

fn pb_field(field: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = pb_varint((field << 3) | 2);
    out.extend(pb_varint(u64::try_from(bytes.len()).expect("length")));
    out.extend_from_slice(bytes);
    out
}

fn pb_string(field: u64, value: &str) -> Vec<u8> {
    pb_field(field, value.as_bytes())
}

fn pb_bool(value: bool) -> Vec<u8> {
    let mut out = pb_varint(1 << 3);
    out.extend(pb_varint(u64::from(value)));
    out
}

fn protobuf_playlist() -> Vec<u8> {
    let mut episode = pb_string(1, "episode-1");
    episode.extend(pb_string(2, "show-1"));
    episode.extend(pb_field(5, &pb_string(1, "Playlist title")));
    episode.extend(pb_field(
        6,
        &pb_string(1, "https://publisher.example/one.mp3"),
    ));
    let mut playlist = pb_string(1, "manual-1");
    playlist.extend(pb_field(2, &pb_bool(false)));
    playlist.extend(pb_string(3, "Commute"));
    playlist.extend(pb_field(12, &pb_bool(true)));
    playlist.extend(pb_string(18, "show-1"));
    playlist.extend(pb_string(24, "episode-1"));
    playlist.extend(pb_field(25, &episode));
    pb_field(1, &playlist)
}

#[tokio::test]
async fn a_redirected_gzip_podcast_cache_body_parses() {
    let json = r#"{"podcast":{"uuid":"11111111-1111-4111-8111-111111111111","title":"Example Show","episodes":[{"uuid":"ep-1","title":"One","url":"https://publisher.example/one.mp3","file_type":"audio/mpeg","file_size":123,"published":"2026-11-20T10:00:00Z"}]}}"#;
    let server = mock_server(vec![
        Route {
            method: "GET",
            path: "/podcast/full/11111111-1111-4111-8111-111111111111".to_owned(),
            status: 302,
            body: Vec::new(),
            delay: Duration::ZERO,
            content_length: true,
            headers: vec![(
                "Location",
                "/cache/11111111-1111-4111-8111-111111111111.json".to_owned(),
            )],
            content_type: None,
        },
        Route {
            method: "GET",
            path: "/cache/11111111-1111-4111-8111-111111111111.json".to_owned(),
            status: 200,
            body: gzip_stored(json.as_bytes()),
            delay: Duration::ZERO,
            content_length: true,
            headers: vec![("Content-Encoding", "gzip".to_owned())],
            content_type: None,
        },
    ])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");

    let episodes = providers
        .podcast_episodes("11111111-1111-4111-8111-111111111111")
        .await
        .expect("gzip redirect");
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].title, "One");
    assert_eq!(episodes[0].size_bytes, Some(123));
    assert_eq!(
        episodes[0].podcast_id.as_deref(),
        Some("11111111-1111-4111-8111-111111111111")
    );
    let requests = requests(&server);
    assert_eq!(requests.len(), 2, "the redirect was followed once");
}

#[tokio::test]
async fn playlists_fall_back_to_protobuf_when_json_has_no_manual_episodes() {
    let mut json = json_route(
        "POST",
        "/user/playlist/list",
        r#"{"playlists":[{"uuid":"manual-1","title":"Commute","manual":true,"podcastUuids":"show-1"},{"uuid":"smart-1","title":"Smart","manual":false,"unplayed":true,"podcastUuids":"show-1"}]}"#,
    );
    json.content_type = Some("application/json");
    let server = mock_server(vec![
        json,
        Route {
            method: "POST",
            path: "/user/playlist/list".to_owned(),
            status: 200,
            body: protobuf_playlist(),
            delay: Duration::ZERO,
            content_length: true,
            headers: Vec::new(),
            content_type: Some("application/octet-stream"),
        },
    ])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let playlists = providers.playlists().await.expect("playlists");
    assert_eq!(
        playlists.len(),
        1,
        "the protobuf fallback replaced the JSON list"
    );
    assert_eq!(playlists[0].id, "manual-1");
    assert_eq!(playlists[0].kind, "manual");
    assert_eq!(playlists[0].episode_count, Some(1));
    assert!(!playlists[0].ignored_rules);

    let requests = requests(&server);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].content_type.as_deref(),
        Some("application/json")
    );
    assert_eq!(
        requests[1].content_type.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(
        requests[1].body.as_bytes(),
        super::pocketcasts::encode_playlist_list_request(
            super::pocketcasts::SYNC_API_VERSION,
            super::pocketcasts::SYNC_API_MODEL,
        )
        .as_slice()
    );
}

#[tokio::test]
async fn a_smart_playlist_uses_the_episode_state_and_public_feed() {
    let server = mock_server(vec![
        json_route(
            "POST",
            "/user/playlist/list",
            r#"{"playlists":[{"uuid":"smart-1","title":"Unplayed","manual":false,"unplayed":true,"podcastUuids":"11111111-1111-4111-8111-111111111111","sortType":0}]}"#,
        ),
        json_route(
            "POST",
            "/user/podcast/episodes",
            r#"{"episodes":[{"uuid":"ep-1","duration":600,"playingStatus":1},{"uuid":"ep-2","duration":300,"playingStatus":3},{"uuid":"ep-3","duration":200,"playingStatus":1,"isDeleted":true}]}"#,
        ),
        json_route(
            "GET",
            "/podcast/full/11111111-1111-4111-8111-111111111111",
            r#"{"podcast":{"uuid":"11111111-1111-4111-8111-111111111111","title":"Example Show","episodes":[{"uuid":"ep-1","title":"One","url":"https://publisher.example/one.mp3","file_type":"audio/mpeg","published":"2026-11-20T10:00:00Z"},{"uuid":"ep-2","title":"Two","url":"https://publisher.example/two.mp3","file_type":"audio/mpeg","published":"2026-11-21T10:00:00Z"},{"uuid":"ep-3","title":"Archived","url":"https://publisher.example/three.mp3","file_type":"audio/mpeg","published":"2026-11-22T10:00:00Z"}]}}"#,
        ),
    ])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let episodes = providers
        .playlist_episodes("smart-1")
        .await
        .expect("smart playlist");
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].id, "ep-1");
    assert_eq!(episodes[0].title, "One");
    assert_eq!(episodes[0].duration_seconds, Some(600));
}

#[tokio::test]
async fn archiving_posts_each_episode_with_its_podcast_and_can_be_undone() {
    let server = mock_server(vec![json_route(
        "POST",
        "/sync/update_episodes_archive",
        "{}",
    )])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let items = vec![
        super::ProviderArchiveItem {
            id: "ep-1".to_owned(),
            podcast_id: "show-1".to_owned(),
        },
        super::ProviderArchiveItem {
            id: "ep-2".to_owned(),
            podcast_id: "show-2".to_owned(),
        },
    ];
    providers
        .archive_episodes(&items, true)
        .await
        .expect("archive");
    providers
        .archive_episodes(&items[..1], false)
        .await
        .expect("undo");

    let requests = requests(&server);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some("Bearer token-example")
    );
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("json");
    assert_eq!(body["archive"], true);
    assert_eq!(
        body["episodes"],
        serde_json::json!([
            { "uuid": "ep-1", "podcast": "show-1" },
            { "uuid": "ep-2", "podcast": "show-2" }
        ])
    );
    let undo: serde_json::Value = serde_json::from_str(&requests[1].body).expect("json");
    assert_eq!(undo["archive"], false);
    assert_eq!(undo["episodes"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn an_empty_archive_selection_is_refused_without_a_request() {
    let server = mock_server(vec![]).await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    providers.accept_notice().expect("consent");
    providers.store().set_token("token-example").expect("token");

    let error = providers
        .archive_episodes(&[], true)
        .await
        .expect_err("empty");
    assert!(matches!(error, ProviderError::Invalid(_)));
    assert!(requests(&server).is_empty());
}

#[test]
fn demo_playlists_are_synthetic_and_have_episodes() {
    let playlists = demo::playlists();
    assert_eq!(playlists.len(), 2);
    assert_eq!(playlists[0].kind, "manual");
    assert_eq!(playlists[1].kind, "smart");
    for playlist in playlists {
        assert!(!demo::playlist_episodes(&playlist.id).is_empty());
    }
}
