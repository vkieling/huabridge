//! Fetch window and per-area outcome types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Time window and record cap for one `fetch` run.
///
/// Port of `HuaweiFetchOptions` (`macos/Sources/HuaweiWatchData/HuaweiWatchData.swift`); the raw
/// output directory and the sample switches stay in the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchWindow {
    /// Inclusive start of the window.
    pub since: DateTime<Utc>,
    /// Exclusive end of the window.
    pub until: DateTime<Utc>,
    /// Maximum indexed records per area (the CLI's `--max-records`).
    pub max_records: usize,
}

impl FetchWindow {
    /// Builds a window, rejecting an empty or reversed range.
    pub fn new(
        since: DateTime<Utc>,
        until: DateTime<Utc>,
        max_records: usize,
    ) -> Result<Self, FetchWindowError> {
        if since >= until {
            return Err(FetchWindowError::EmptyRange);
        }
        if max_records == 0 {
            return Err(FetchWindowError::ZeroRecords);
        }
        Ok(Self {
            since,
            until,
            max_records,
        })
    }
}

/// Why a [`FetchWindow`] could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FetchWindowError {
    /// `since` is not before `until`.
    #[error("--since must be before --until")]
    EmptyRange,
    /// `max_records` must be positive.
    #[error("--max-records must be positive")]
    ZeroRecords,
}

/// Result of one area read. One failing area never stops the rest of a run.
///
/// Port of the per-area `error`/`skipped` entries in `HuaweiWatchDataFetcher`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchDataFetcher.swift`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "detail", rename_all = "camelCase")]
pub enum AreaOutcome<T> {
    /// The area was read successfully.
    Ok(T),
    /// The area is unsupported on this watch or was not requested; the string names the gate.
    Skipped(String),
    /// The area failed; the string is the redacted error message.
    Error(String),
}

impl<T> AreaOutcome<T> {
    /// True for a successful read.
    pub fn is_ok(&self) -> bool {
        matches!(self, AreaOutcome::Ok(_))
    }

    /// The successful value, if any.
    pub fn ok(self) -> Option<T> {
        match self {
            AreaOutcome::Ok(value) => Some(value),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0)
            .single()
            .expect("valid timestamp")
    }

    #[test]
    fn fetch_window_requires_an_ordered_positive_range() {
        assert!(FetchWindow::new(at(100), at(200), 10).is_ok());
        assert_eq!(
            FetchWindow::new(at(200), at(100), 10),
            Err(FetchWindowError::EmptyRange)
        );
        assert_eq!(
            FetchWindow::new(at(100), at(100), 10),
            Err(FetchWindowError::EmptyRange)
        );
        assert_eq!(
            FetchWindow::new(at(100), at(200), 0),
            Err(FetchWindowError::ZeroRecords)
        );
    }

    #[test]
    fn area_outcome_serializes_without_losing_its_state() {
        let value: AreaOutcome<u32> = AreaOutcome::Ok(7);
        assert!(value.is_ok());
        assert_eq!(value.clone().ok(), Some(7));
        let json = serde_json::to_string(&value).expect("serializes");
        assert_eq!(json, "{\"status\":\"ok\",\"detail\":7}");

        let skipped: AreaOutcome<u32> = AreaOutcome::Skipped("service 0x07".to_owned());
        assert!(!skipped.is_ok());
        let json = serde_json::to_string(&skipped).expect("serializes");
        assert!(json.contains("\"status\":\"skipped\""));
        assert_eq!(skipped.ok(), None);
    }
}
