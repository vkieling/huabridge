//! Download one publisher enclosure to a temporary file.
//!
//! The enclosure is a publisher-supplied HTTP(S) URL. Two limits apply while writing: the watch's
//! free space (the download cannot be larger than what the watch could store) and a hard ceiling so
//! an accidental infinite stream cannot fill this Mac's disk.
//!
//! Any `http` or `https` URL with a host is accepted, including one on this Mac or the local
//! network; the publisher's feed decides the address and the user already asked for that episode.
//! Redirects use reqwest's default policy, so a feed whose audio moved to a CDN still downloads.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use reqwest::Url;

use super::MAX_PROVIDER_DOWNLOAD_BYTES;

/// Why a download stopped.
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    /// The publisher answered a non-success status.
    #[error("The publisher answered HTTP {0} for this episode.")]
    Http(u16),
    /// The URL was not an HTTP(S) URL with a host.
    #[error("This episode's audio address is not an HTTP or HTTPS URL.")]
    UnsupportedUrl,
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
/// [`DownloadError::UnsupportedUrl`] for an unparsable URL, a non-HTTP(S) scheme or a missing host.
pub fn validate_download_url(url: &str) -> Result<Url, DownloadError> {
    let parsed = Url::parse(url).map_err(|_| DownloadError::UnsupportedUrl)?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(DownloadError::UnsupportedUrl);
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
/// [`DownloadError`] for an unsupported URL, an HTTP failure, a body over `cap`, an empty body, a
/// transport failure or a write failure.
pub async fn download_episode(
    url: &str,
    path: &Path,
    cap: u64,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<u64, DownloadError> {
    let url = validate_download_url(url)?;
    let client = reqwest::Client::builder()
        .build()
        .map_err(|_| DownloadError::Network)?;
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
        assert_eq!(download_cap(Some(5_000)), MAX_PROVIDER_DOWNLOAD_BYTES);
        assert_eq!(download_cap(Some(-1)), MAX_PROVIDER_DOWNLOAD_BYTES);
        assert_eq!(download_cap(None), MAX_PROVIDER_DOWNLOAD_BYTES);
    }

    #[test]
    fn only_http_and_https_urls_with_a_host_are_downloaded() {
        for url in [
            "https://publisher.example/episode.mp3",
            "http://publisher.example/episode.mp3",
            "http://127.0.0.1:8080/episode.mp3",
            "https://localhost/episode.mp3",
            "http://10.0.0.8/episode.mp3",
        ] {
            assert!(validate_download_url(url).is_ok(), "refused {url}");
        }
        for url in [
            "file:///tmp/episode.mp3",
            "ftp://publisher.example/episode.mp3",
            "not a url",
            "https://",
        ] {
            assert!(
                matches!(
                    validate_download_url(url),
                    Err(DownloadError::UnsupportedUrl)
                ),
                "accepted {url}"
            );
        }
    }
}
