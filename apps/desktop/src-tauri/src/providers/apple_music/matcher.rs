//! YouTube matching for the Apple Music source.
//!
//! Each Apple Music track becomes one metadata-only search:
//! `yt-dlp --ignore-config --no-exec --no-plugin-dirs --flat-playlist -J "ytsearch5:<artist> - <title>"`.
//! Nothing is downloaded here; the runner in `providers::youtube::runner` downloads the chosen id.
//!
//! The choice is scored from the normalised title and artist plus the duration. A result whose
//! durations are both known and within ten seconds, whose title is a close match and whose channel
//! names the artist (or is an artist "Topic" channel) is high confidence. Everything else that is
//! still the best candidate is low confidence, and the panel leaves it unchecked until the user
//! looks at it. The search output is never logged: only the candidate count is traced.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

use super::AppleMusicError;
use super::parser::ParsedTrack;
use super::types::AppleMusicConfidence;
use crate::providers::youtube::tools::YoutubeTools;
use crate::providers::youtube::url as youtube_url;

/// One metadata result from `yt-dlp`'s search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// YouTube video id, already validated.
    pub video_id: String,
    /// The candidate's title.
    pub title: String,
    /// The channel or uploader.
    pub channel: String,
    /// The duration `yt-dlp` reported, when it did.
    pub duration_seconds: Option<u32>,
}

/// A whole search phase fails only when `yt-dlp` itself cannot run; one track with no candidate is
/// simply [`pick_best`] returning `None`.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
/// A five-result flat document is tiny; this only guards against a pathological answer.
const SEARCH_STDOUT_CAP: usize = 4 * 1024 * 1024;
/// A candidate below this score is not offered at all.
const MIN_SCORE: f64 = 0.35;

/// Searches YouTube for one track and returns up to five candidates in `yt-dlp` order.
///
/// # Errors
///
/// [`AppleMusicError::ToolMissing`] when `yt-dlp` is unusable, and [`AppleMusicError::Failed`] for a
/// spawn failure, a timeout, a non-zero exit or an unreadable answer.
pub async fn search(
    tools: &YoutubeTools,
    cache_root: &Path,
    track: &ParsedTrack,
) -> Result<Vec<Candidate>, AppleMusicError> {
    let yt_dlp = tools.yt_dlp_path().ok_or_else(|| {
        AppleMusicError::ToolMissing(tools.yt_dlp.problem.clone().unwrap_or_else(|| {
            "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again."
                .to_owned()
        }))
    })?;
    std::fs::create_dir_all(cache_root).map_err(|_| {
        AppleMusicError::Failed(
            "The Apple Music working directory could not be created.".to_owned(),
        )
    })?;
    set_mode(cache_root, 0o700);

    let query = search_query(track);
    let mut command = Command::new(yt_dlp);
    command
        .args([
            "--ignore-config",
            "--no-exec",
            "--no-plugin-dirs",
            "--flat-playlist",
            "-J",
        ])
        .arg(&query)
        .current_dir(cache_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);

    let output = match tokio::time::timeout(SEARCH_TIMEOUT, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(_)) => {
            return Err(AppleMusicError::ToolMissing(
                "yt-dlp was found but could not be started. Reinstall it with `brew install yt-dlp`, then check again."
                    .to_owned(),
            ));
        }
        Err(_) => {
            return Err(AppleMusicError::Failed(
                "Searching YouTube for one track took too long.".to_owned(),
            ));
        }
    };
    if !output.status.success() {
        return Err(AppleMusicError::Failed(
            "yt-dlp could not search YouTube for this track.".to_owned(),
        ));
    }
    if output.stdout.len() > SEARCH_STDOUT_CAP {
        return Err(AppleMusicError::Failed(
            "yt-dlp returned more search data than this app accepts.".to_owned(),
        ));
    }
    parse_candidates(&output.stdout)
}

fn search_query(track: &ParsedTrack) -> String {
    let artist = track.artist.trim();
    if artist.is_empty() || artist.eq_ignore_ascii_case("unknown artist") {
        format!("ytsearch5:{}", track.title)
    } else {
        format!("ytsearch5:{artist} - {}", track.title)
    }
}

fn parse_candidates(bytes: &[u8]) -> Result<Vec<Candidate>, AppleMusicError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| {
        AppleMusicError::Failed("YouTube's search answer could not be read.".to_owned())
    })?;
    let object = value.as_object().ok_or_else(|| {
        AppleMusicError::Failed("YouTube's search answer could not be read.".to_owned())
    })?;
    let entries = object
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(video_id) = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| youtube_url::validate_video_id(id).is_ok())
        else {
            continue;
        };
        if !seen.insert(video_id.to_owned()) {
            continue;
        }
        let Some(title) = text_field(entry, "title") else {
            continue;
        };
        let channel = text_field(entry, "channel")
            .or_else(|| text_field(entry, "uploader"))
            .unwrap_or_else(|| "Unknown channel".to_owned());
        candidates.push(Candidate {
            video_id: video_id.to_owned(),
            title,
            channel,
            duration_seconds: entry
                .get("duration")
                .and_then(Value::as_u64)
                .filter(|seconds| *seconds > 0)
                .map(|seconds| u32::try_from(seconds).unwrap_or(u32::MAX)),
        });
    }
    Ok(candidates)
}

/// Picks the best candidate and its confidence, or `None` when the search found nothing usable.
#[must_use]
pub fn pick_best(
    track: &ParsedTrack,
    candidates: &[Candidate],
) -> Option<(Candidate, AppleMusicConfidence)> {
    candidates
        .iter()
        .map(|candidate| (candidate, score(track, candidate)))
        .filter(|(_, scored)| scored.total >= MIN_SCORE)
        .max_by(|(left_candidate, left), (right_candidate, right)| {
            left.total
                .total_cmp(&right.total)
                .then_with(|| left.official.cmp(&right.official))
                .then_with(|| {
                    let left_delta = left.duration_delta.unwrap_or(u32::MAX);
                    let right_delta = right.duration_delta.unwrap_or(u32::MAX);
                    right_delta.cmp(&left_delta)
                })
                .then_with(|| right_candidate.video_id.cmp(&left_candidate.video_id))
        })
        .map(|(candidate, scored)| (candidate.clone(), scored.confidence))
}

#[derive(Debug, Clone, Copy)]
struct Scored {
    total: f64,
    official: bool,
    duration_delta: Option<u32>,
    confidence: AppleMusicConfidence,
}

fn score(track: &ParsedTrack, candidate: &Candidate) -> Scored {
    let title_similarity = similarity(&track.title, &candidate.title);
    let artist_similarity = similarity(&track.artist, &candidate.channel)
        .max(similarity(&track.artist, &candidate.title) * 0.9);
    let (duration_fit, duration_delta) =
        duration_fit(track.duration_seconds, candidate.duration_seconds);
    let official = is_official_channel(&candidate.channel, &candidate.title);
    let bonus = if official { 0.08 } else { 0.0 };
    let total = 0.50 * title_similarity + 0.25 * artist_similarity + 0.20 * duration_fit + bonus;
    let high = title_similarity >= 0.80
        && (artist_similarity >= 0.50 || official)
        && matches!(
            (track.duration_seconds, candidate.duration_seconds),
            (Some(expected), Some(actual))
                if expected > 0 && actual > 0 && expected.abs_diff(actual) <= 10
        );
    Scored {
        total,
        official,
        duration_delta,
        confidence: if high {
            AppleMusicConfidence::High
        } else {
            AppleMusicConfidence::Low
        },
    }
}

/// `1.0` for an exact match, `0.85` for a containment and token overlap otherwise.
fn similarity(left: &str, right: &str) -> f64 {
    let left = super::parser::normalise(left);
    let right = super::parser::normalise(right);
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left == right {
        return 1.0;
    }
    if left.contains(&right) || right.contains(&left) {
        return 0.85;
    }
    let left_tokens: std::collections::HashSet<&str> = left.split_whitespace().collect();
    let right_tokens: std::collections::HashSet<&str> = right.split_whitespace().collect();
    let intersection = left_tokens.intersection(&right_tokens).count();
    let union = left_tokens.union(&right_tokens).count();
    if union == 0 {
        0.0
    } else {
        0.9 * (intersection as f64 / union as f64)
    }
}

/// `1.0` inside ten seconds, decaying after that; an unknown duration is neutral.
fn duration_fit(expected: Option<u32>, actual: Option<u32>) -> (f64, Option<u32>) {
    let (Some(expected), Some(actual)) = (expected, actual) else {
        return (0.5, None);
    };
    if expected == 0 || actual == 0 {
        return (0.5, None);
    }
    let delta = expected.abs_diff(actual);
    let fit = if delta <= 10 {
        1.0
    } else if delta <= 20 {
        0.6
    } else if delta <= 45 {
        0.3
    } else {
        0.0
    };
    (fit, Some(delta))
}

/// Artist "Topic" channels and official audio uploads get a small tie-breaking bonus.
fn is_official_channel(channel: &str, title: &str) -> bool {
    let channel = super::parser::normalise(channel);
    let title = super::parser::normalise(title);
    channel.contains("topic")
        || channel.contains("official")
        || channel.contains("vevo")
        || title.contains("official audio")
}

fn text_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

/// The cache path one search runs in; the caller keeps it under the app's Apple Music cache.
pub fn cache_directory(root: &Path, index: usize) -> PathBuf {
    root.join(format!("search-{index}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, artist: &str, duration: Option<u32>) -> ParsedTrack {
        ParsedTrack {
            catalog_id: None,
            title: title.to_owned(),
            artist: artist.to_owned(),
            duration_seconds: duration,
        }
    }

    fn candidate(id: &str, title: &str, channel: &str, duration: Option<u32>) -> Candidate {
        Candidate {
            video_id: id.to_owned(),
            title: title.to_owned(),
            channel: channel.to_owned(),
            duration_seconds: duration,
        }
    }

    #[test]
    fn an_exact_topic_result_within_ten_seconds_is_high_confidence() {
        let requested = track("Example Session One", "Demo Artist", Some(214));
        let candidates = vec![
            candidate(
                "demoCover1",
                "Example Session One (Cover)",
                "Cover Band",
                Some(214),
            ),
            candidate(
                "demoTopic01",
                "Example Session One",
                "Demo Artist - Topic",
                Some(214),
            ),
            candidate(
                "demoLive01",
                "Example Session One (Live)",
                "Demo Artist",
                Some(260),
            ),
        ];
        let (best, confidence) = pick_best(&requested, &candidates).expect("a match");
        assert_eq!(best.video_id, "demoTopic01");
        assert_eq!(confidence, AppleMusicConfidence::High);
    }

    #[test]
    fn a_weak_duration_or_channel_is_low_confidence_but_still_chosen() {
        let requested = track("Example Session Three", "Demo Artist", Some(245));
        let candidates = vec![candidate(
            "demoLive03",
            "Example Session Three (Live)",
            "Cover Channel",
            Some(232),
        )];
        let (best, confidence) = pick_best(&requested, &candidates).expect("a match");
        assert_eq!(best.video_id, "demoLive03");
        assert_eq!(confidence, AppleMusicConfidence::Low);
    }

    #[test]
    fn an_unrelated_result_is_not_offered() {
        let requested = track("Example Session Nine", "Demo Artist", Some(201));
        let candidates = vec![candidate(
            "demoOther09",
            "Completely Different Song",
            "Another Channel",
            Some(201),
        )];
        assert!(pick_best(&requested, &candidates).is_none());
    }

    #[test]
    fn similarity_and_duration_rules_are_stable() {
        assert_eq!(similarity("Café  Session-One!", "cafe session one"), 1.0);
        assert!(similarity("Example Session One", "Example Session One (Live)") > 0.8);
        assert_eq!(duration_fit(Some(200), Some(210)).0, 1.0);
        assert_eq!(duration_fit(Some(200), Some(230)).0, 0.3);
        assert_eq!(duration_fit(None, Some(200)).0, 0.5);
        assert!(is_official_channel("Demo Artist - Topic", "Example"));
        assert!(is_official_channel(
            "Demo Artist",
            "Example (Official Audio)"
        ));
    }
}
