//! Download one publisher enclosure to a temporary file.
//!
//! The enclosure is a public HTTPS URL from the publisher's feed. Two limits apply while writing:
//! the watch's free space (the download cannot be larger than what the watch could store) and a
//! hard ceiling so an accidental infinite stream cannot fill this Mac's disk.
//!
//! The request itself is restricted twice. The initial URL must be `https://` and must not name a
//! loopback, private or link-local host literal. Every redirect is checked by the same rule before
//! it is followed, so a public publisher cannot bounce the app onto this Mac or the local network.
//! The check is resolve-free: a DNS name that resolves to a private address is not detected, which
//! is the deliberate trade-off (resolving here would let the app leak the request to a resolver
//! that the URL's owner controls).

use std::fs;
use std::net::IpAddr;
use std::path::Path;

use reqwest::Url;

use super::MAX_PROVIDER_DOWNLOAD_BYTES;

/// Why a download stopped.
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    /// The publisher answered a non-success status.
    #[error("The publisher answered HTTP {0} for this episode.")]
    Http(u16),
    /// The URL was not HTTPS.
    #[error("This episode's audio address is not an HTTPS URL.")]
    UnsupportedUrl,
    /// The URL named a loopback, private or link-local host.
    #[error(
        "This episode's audio address points at a local or private network address, which this app will not download."
    )]
    BlockedHost,
    /// The file is larger than the watch's free space or the hard ceiling.
    #[error(
        "This episode is larger than the {limit} MB this app will download for one watch upload."
    )]
    TooLarge {
        /// The smaller of the watch's free space and the hard ceiling, in bytes.
        limit: u64,
    },
    /// The body was empty.
    #[error("The publisher returned an empty file for this episode.")]
    Empty,
    /// The request failed before any body arrived.
    #[error("The episode audio could not be downloaded; check this Mac's network connection.")]
    Network,
    /// Writing the temporary file failed.
    #[error("The downloaded episode could not be saved on this Mac.")]
    Io,
}

/// Validates an episode URL before any request is made.
///
/// # Errors
///
/// [`DownloadError::UnsupportedUrl`] for a non-HTTPS or unparsable URL, and
/// [`DownloadError::BlockedHost`] for a loopback, private or link-local host literal.
pub fn validate_download_url(url: &str) -> Result<Url, DownloadError> {
    let parsed = Url::parse(url).map_err(|_| DownloadError::UnsupportedUrl)?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(DownloadError::UnsupportedUrl);
    }
    if parsed.host_str().is_some_and(host_is_forbidden) {
        return Err(DownloadError::BlockedHost);
    }
    Ok(parsed)
}

/// Downloads `url` into `path`, calling `on_progress(received, total)` after every chunk.
///
/// `total` is the `Content-Length` when the publisher sent one. The returned value is the byte
/// count written. On any error the caller's [`std::fs::remove_file`] is still its responsibility;
/// the command wraps the path in a guard that does so.
///
/// # Errors
///
/// [`DownloadError`] for an unsupported or blocked URL, a redirect to a blocked target, an HTTP
/// failure, a body over `cap`, an empty body, a transport failure or a write failure.
pub async fn download_episode(
    url: &str,
    path: &Path,
    cap: u64,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<u64, DownloadError> {
    let url = validate_download_url(url)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !redirect_target_allowed(attempt.url()) {
                // Stopping surfaces the 3xx response as `DownloadError::Http`; following it would
                // reach a host the initial check exists to keep off the wire.
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| DownloadError::Network)?;
    stream_body(&client, url, path, cap, on_progress).await
}

/// The unvalidated streaming body, used by the offline tests against a loopback mock server.
#[cfg(test)]
pub(crate) async fn download_for_test(
    url: &str,
    path: &Path,
    cap: u64,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<u64, DownloadError> {
    let client = reqwest::Client::builder()
        .build()
        .map_err(|_| DownloadError::Network)?;
    let url = Url::parse(url).map_err(|_| DownloadError::UnsupportedUrl)?;
    stream_body(&client, url, path, cap, on_progress).await
}

async fn stream_body(
    client: &reqwest::Client,
    url: Url,
    path: &Path,
    cap: u64,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<u64, DownloadError> {
    let cap = cap.min(MAX_PROVIDER_DOWNLOAD_BYTES);
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| DownloadError::Network)?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        return Err(DownloadError::Http(status));
    }
    let total = response.content_length().filter(|length| *length > 0);
    if let Some(total) = total
        && total > cap
    {
        return Err(DownloadError::TooLarge { limit: cap });
    }

    let mut file = fs::File::create(path).map_err(|_| DownloadError::Io)?;
    use std::io::Write as _;
    let mut received = 0_u64;
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => return Err(DownloadError::Network),
        };
        received = received.saturating_add(chunk.len() as u64);
        if received > cap {
            return Err(DownloadError::TooLarge { limit: cap });
        }
        file.write_all(&chunk).map_err(|_| DownloadError::Io)?;
        on_progress(received, total);
    }
    file.flush().map_err(|_| DownloadError::Io)?;
    drop(file);
    if received == 0 {
        return Err(DownloadError::Empty);
    }
    Ok(received)
}

/// Whether a redirect target may be followed: HTTPS on a public host literal.
fn redirect_target_allowed(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|host| !host_is_forbidden(host))
}

/// Whether a URL host literal is loopback, private, link-local or otherwise non-public.
///
/// No DNS resolution happens here. `localhost` names are refused outright; an IP literal is
/// classified by [`std::net::IpAddr`]. A public name that resolves to a private address is not
/// caught, which is the documented resolve-free limit.
pub(crate) fn host_is_forbidden(host: &str) -> bool {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    let lower = trimmed.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return true;
    }
    match lower.parse::<IpAddr>() {
        Ok(ip) => ip_is_forbidden(ip),
        Err(_) => false,
    }
}

fn ip_is_forbidden(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ipv4) => {
            let octets = ipv4.octets();
            ipv4.is_private()
                || ipv4.is_loopback()
                || ipv4.is_link_local()
                || ipv4.is_unspecified()
                || ipv4.is_broadcast()
                || octets[0] == 0
                || octets[0] >= 224
                // Carrier-grade NAT, RFC 6598.
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(ipv6) => {
            if let Some(mapped) = ipv6.to_ipv4_mapped() {
                return ip_is_forbidden(IpAddr::V4(mapped));
            }
            ipv6.is_loopback()
                || ipv6.is_unspecified()
                || ipv6.is_unique_local()
                || ipv6.is_unicast_link_local()
        }
    }
}

/// The smaller of the watch's reported free space and the hard ceiling.
///
/// The `25/04` tag `02` value is megabytes (`docs/data/music-upload.md`), so it is scaled to bytes.
/// A watch that did not report free space falls back to the hard ceiling; an unread music area is
/// refused before this point by the shared format check.
#[must_use]
pub fn download_cap(available_space_mb: Option<i64>) -> u64 {
    available_space_mb
        .and_then(|megabytes| u64::try_from(megabytes).ok())
        .map(|megabytes| megabytes.saturating_mul(1024).saturating_mul(1024))
        .map_or(MAX_PROVIDER_DOWNLOAD_BYTES, |free| {
            free.min(MAX_PROVIDER_DOWNLOAD_BYTES)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_is_the_smaller_of_the_watch_and_the_ceiling() {
        assert_eq!(download_cap(Some(0)), 0);
        assert_eq!(download_cap(Some(1)), 1024 * 1024);
        assert_eq!(download_cap(Some(4_096)), MAX_PROVIDER_DOWNLOAD_BYTES);
        assert_eq!(download_cap(Some(-1)), MAX_PROVIDER_DOWNLOAD_BYTES);
        assert_eq!(download_cap(None), MAX_PROVIDER_DOWNLOAD_BYTES);
    }

    #[test]
    fn only_https_public_urls_are_downloaded() {
        assert!(validate_download_url("https://publisher.example/episode.mp3").is_ok());
        assert!(matches!(
            validate_download_url("http://publisher.example/episode.mp3"),
            Err(DownloadError::UnsupportedUrl)
        ));
        assert!(matches!(
            validate_download_url("file:///tmp/episode.mp3"),
            Err(DownloadError::UnsupportedUrl)
        ));
        assert!(matches!(
            validate_download_url("not a url"),
            Err(DownloadError::UnsupportedUrl)
        ));
    }

    #[test]
    fn loopback_private_and_link_local_hosts_are_refused() {
        for url in [
            "https://localhost/episode.mp3",
            "https://studio.localhost/episode.mp3",
            "https://127.0.0.1/episode.mp3",
            "https://127.10.20.30/episode.mp3",
            "https://10.0.0.8/episode.mp3",
            "https://172.16.4.2/episode.mp3",
            "https://192.168.1.10/episode.mp3",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/episode.mp3",
            "https://0.0.0.0/episode.mp3",
            "https://[::1]/episode.mp3",
            "https://[fe80::1]/episode.mp3",
            "https://[fd00::1]/episode.mp3",
            "https://[::ffff:127.0.0.1]/episode.mp3",
        ] {
            assert!(
                matches!(validate_download_url(url), Err(DownloadError::BlockedHost)),
                "accepted {url}"
            );
        }
        for host in ["publisher.example", "8.8.8.8", "2001:4860:4860::8888"] {
            assert!(!host_is_forbidden(host), "refused {host}");
        }
    }

    #[test]
    fn redirects_may_only_target_https_public_hosts() {
        let follow = |url: &str| redirect_target_allowed(&Url::parse(url).expect("a URL"));
        assert!(follow("https://cdn.example/episode.mp3"));
        assert!(!follow("http://cdn.example/episode.mp3"));
        assert!(!follow("https://127.0.0.1/episode.mp3"));
        assert!(!follow("https://169.254.169.254/latest/meta-data"));
    }
}
