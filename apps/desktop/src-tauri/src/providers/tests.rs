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
}

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    authorization: Option<String>,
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
                let route = routes
                    .iter()
                    .find(|route| route.method == request.method && route.path == request.path);
                let (status, body, delay, content_length) =
                    route.map_or((404, b"{}".to_vec(), Duration::ZERO, true), |route| {
                        (
                            route.status,
                            route.body.clone(),
                            route.delay,
                            route.content_length,
                        )
                    });
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let head = if content_length {
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n"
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
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            if name == "authorization" {
                authorization = Some(value.trim().to_owned());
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
async fn a_download_stops_at_the_cap_and_the_guard_deletes_the_file() {
    let server = mock_server(vec![Route {
        method: "GET",
        path: "/episode.mp3".to_owned(),
        status: 200,
        body: vec![b'a'; 2_000],
        delay: Duration::ZERO,
        // No Content-Length: the cap has to stop the stream mid-write.
        content_length: false,
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    let path = directory.path().join("episode.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let error = providers
            .download_episode(
                &format!("{}/episode.mp3", server.base),
                guard.path(),
                1_000,
                |_, _| {},
            )
            .await
            .expect_err("cap");
        assert!(matches!(error, ProviderError::Download(_)));
        assert!(error.to_string().contains("larger than"));
    }
    assert!(!path.exists(), "the temporary file is removed on failure");

    // A successful download is written, then removed when the guard drops.
    let path = directory.path().join("episode-ok.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let received = providers
            .download_episode(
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
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
    let path = directory.path().join("empty.mp3");
    {
        let guard = TempDownload::new(path.clone());
        let error = providers
            .download_episode(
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
    }])
    .await;
    let directory = tempfile::tempdir().expect("temp dir");
    let providers = providers(&server, directory.path());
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
        providers
            .download_episode(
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
