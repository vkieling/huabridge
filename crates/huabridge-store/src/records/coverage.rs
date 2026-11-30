//! Continuous source coverage and per-source read status.

use serde::{Deserialize, Serialize};

use super::*;

/// Continuous window coverage of one durable data source.
///
/// The desktop's incremental sync narrows a source only when this interval starts at or before the
/// run's requested `since`, so an unknown, first, wider or partial read keeps the full window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCoverage {
    /// Start of the continuous interval that ends at [`Self::covered_to`].
    pub continuous_from: i64,
    /// End of the last successfully stored window in that interval.
    pub covered_to: i64,
}

/// Durable source key for the per-minute activity stream.
pub const SOURCE_ACTIVITY: &str = "activity";
/// Durable source key for the basic sleep stream (`07/0D`).
pub const SOURCE_SLEEP_BASIC: &str = "sleep-basic";
/// Durable source key for the Files sleep document (dictionary or legacy fallback).
pub const SOURCE_FILES_SLEEP: &str = "files-sleep";
/// Durable source key for the Files stress document.
pub const SOURCE_STRESS: &str = "stress";
/// Durable source key for the Files workout-trajectory listing.
pub const SOURCE_TRAJECTORIES: &str = "trajectories";

/// What the last read of one data source produced.
///
/// This is a read outcome, not a data value: `Empty` means the watch answered successfully and had
/// nothing for the window, `Stale` means it held records but none covered that window, while
/// `Unsupported`, `Unrecognized` and `Failed` all mean no usable answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceState {
    /// Records were parsed and stored.
    Ok,
    /// The watch answered successfully and had no records in the window.
    Empty,
    /// The payload held records, but none of them covered the requested window.
    Stale,
    /// The watch does not advertise this source.
    Unsupported,
    /// The file or document format is not one this app decodes.
    Unrecognized,
    /// The transfer or parse failed, or the read was interrupted.
    Failed,
    /// The source was not attempted in the latest run.
    NotSynced,
}

impl SourceState {
    /// The on-disk string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Empty => "empty",
            Self::Stale => "stale",
            Self::Unsupported => "unsupported",
            Self::Unrecognized => "unrecognized",
            Self::Failed => "failed",
            Self::NotSynced => "not-synced",
        }
    }

    /// Parses an on-disk state, or returns `None` for an unknown value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ok" => Some(Self::Ok),
            "empty" => Some(Self::Empty),
            "stale" => Some(Self::Stale),
            "unsupported" => Some(Self::Unsupported),
            "unrecognized" => Some(Self::Unrecognized),
            "failed" => Some(Self::Failed),
            "not-synced" => Some(Self::NotSynced),
            _ => None,
        }
    }

    /// True when the attempt proved the requested window was read.
    #[must_use]
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Ok | Self::Empty)
    }
}

/// One source's stored read status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatusRecord {
    /// What the latest attempt produced.
    pub state: SourceState,
    /// Redacted reason or explanation for the latest attempt.
    pub detail: Option<String>,
    /// Origin of the latest attempt's payload (`07/0D`, `TruSleep dictionary`, …).
    pub origin: Option<String>,
    /// Start of the window the latest attempt requested.
    pub window_since: Option<i64>,
    /// End of the window the latest attempt requested.
    pub window_until: Option<i64>,
    /// When the latest attempt finished.
    pub attempted_at: i64,
    /// When a read last proved the source over a window.
    pub last_success_at: Option<i64>,
    /// Origin of that successful read.
    pub last_success_origin: Option<String>,
    /// Start of the window that successful read requested.
    pub last_success_window_since: Option<i64>,
    /// End of the window that successful read requested.
    pub last_success_window_until: Option<i64>,
}

/// The raw row behind [`SourceStatusRecord`], before the state string is parsed.
struct StoredSourceStatus {
    state: String,
    detail: Option<String>,
    origin: Option<String>,
    window_since: Option<i64>,
    window_until: Option<i64>,
    attempted_at: i64,
    last_success_at: Option<i64>,
    last_success_origin: Option<String>,
    last_success_window_since: Option<i64>,
    last_success_window_until: Option<i64>,
}

/// One attempt to store for a data source.
///
/// `last_success_at` is not a field: [`Database::record_source_status`] updates it only for
/// [`SourceState::Ok`] and [`SourceState::Empty`], so a later failure keeps the earlier proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatusUpdate {
    /// What this attempt produced.
    pub state: SourceState,
    /// Redacted reason or explanation.
    pub detail: Option<String>,
    /// Origin of this attempt's payload.
    pub origin: Option<String>,
    /// Start of the requested window.
    pub window_since: Option<i64>,
    /// End of the requested window.
    pub window_until: Option<i64>,
    /// When the attempt finished.
    pub attempted_at: i64,
}

impl Database {
    /// The stored continuous window coverage of one data source, if any.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn coverage(
        &self,
        device_address: &str,
        source: &str,
    ) -> Result<Option<SourceCoverage>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT continuous_from, covered_to FROM source_coverage
                 WHERE device_address = ?1 AND source = ?2",
                params![device_address, source],
                |row| {
                    Ok(SourceCoverage {
                        continuous_from: row.get(0)?,
                        covered_to: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Records that `source` was successfully stored over `[since, until]`.
    ///
    /// The interval is merged with the stored one only when it touches or overlaps it. A read that
    /// starts after the stored `covered_to` is a gap, so the continuous interval restarts there; a
    /// disconnected older read is not folded into the recent tail (the tail is what a narrowed
    /// sync relies on). Keeping only one continuous interval per source is intentional: the desktop
    /// narrows only against the interval that ends at the newest stored data.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn record_coverage(
        &self,
        device_address: &str,
        source: &str,
        since: i64,
        until: i64,
        updated_at: i64,
    ) -> Result<(), RecordError> {
        let existing = self.coverage(device_address, source)?;
        let (continuous_from, covered_to) = match existing {
            None => (since, until),
            Some(existing) if until < existing.continuous_from => {
                // A disconnected older read: keep the recent tail, which is the interval a
                // narrower sync can rely on. The older part is read again if it is ever requested.
                (existing.continuous_from, existing.covered_to)
            }
            Some(existing) if since > existing.covered_to => {
                // A forward gap: continuity restarts at the new read.
                (since, until.max(existing.covered_to))
            }
            Some(existing) => (
                existing.continuous_from.min(since),
                existing.covered_to.max(until),
            ),
        };
        self.connection().execute(
            "INSERT INTO source_coverage
                 (device_address, source, continuous_from, covered_to, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(device_address, source) DO UPDATE SET
                 continuous_from = excluded.continuous_from,
                 covered_to = excluded.covered_to,
                 updated_at = excluded.updated_at",
            params![
                device_address,
                source,
                continuous_from,
                covered_to,
                updated_at
            ],
        )?;
        Ok(())
    }

    /// The stored read status of one source, if it has ever been attempted.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::InvalidInput`] for an unknown stored state.
    pub fn source_status(
        &self,
        device_address: &str,
        source: &str,
    ) -> Result<Option<SourceStatusRecord>, RecordError> {
        let row: Option<StoredSourceStatus> = self
            .connection()
            .query_row(
                "SELECT state, detail, origin, window_since, window_until, attempted_at,
                        last_success_at, last_success_origin, last_success_window_since,
                        last_success_window_until
                 FROM source_status
                 WHERE device_address = ?1 AND source = ?2",
                params![device_address, source],
                |row| {
                    Ok(StoredSourceStatus {
                        state: row.get(0)?,
                        detail: row.get(1)?,
                        origin: row.get(2)?,
                        window_since: row.get(3)?,
                        window_until: row.get(4)?,
                        attempted_at: row.get(5)?,
                        last_success_at: row.get(6)?,
                        last_success_origin: row.get(7)?,
                        last_success_window_since: row.get(8)?,
                        last_success_window_until: row.get(9)?,
                    })
                },
            )
            .optional()?;
        let Some(row) = row else {
            return Ok(None);
        };
        let state = SourceState::parse(&row.state).ok_or_else(|| {
            RecordError::InvalidInput(format!("unknown stored source state {}", row.state))
        })?;
        Ok(Some(SourceStatusRecord {
            state,
            detail: row.detail,
            origin: row.origin,
            window_since: row.window_since,
            window_until: row.window_until,
            attempted_at: row.attempted_at,
            last_success_at: row.last_success_at,
            last_success_origin: row.last_success_origin,
            last_success_window_since: row.last_success_window_since,
            last_success_window_until: row.last_success_window_until,
        }))
    }

    /// Records one attempt for a source and keeps its last successful read.
    ///
    /// Only [`SourceState::Ok`] and [`SourceState::Empty`] replace the success fields. A later
    /// `Unsupported`, `Unrecognized`, `Failed` or `NotSynced` attempt keeps the earlier success, so
    /// the screens can say "the last read failed, the previous one was at …" without claiming the
    /// failed attempt covered anything. This is independent of [`Self::record_coverage`].
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn record_source_status(
        &self,
        device_address: &str,
        source: &str,
        update: &SourceStatusUpdate,
    ) -> Result<(), RecordError> {
        let existing = self.source_status(device_address, source)?;
        let success = if update.state.is_success() {
            Some((&update.origin, update.window_since, update.window_until))
        } else {
            None
        };
        let (
            last_success_at,
            last_success_origin,
            last_success_window_since,
            last_success_window_until,
        ) = match (success, existing.as_ref()) {
            (Some((origin, since, until)), _) => {
                (Some(update.attempted_at), origin.clone(), since, until)
            }
            (None, Some(existing)) => (
                existing.last_success_at,
                existing.last_success_origin.clone(),
                existing.last_success_window_since,
                existing.last_success_window_until,
            ),
            (None, None) => (None, None, None, None),
        };
        self.connection().execute(
            "INSERT INTO source_status
                 (device_address, source, state, detail, origin, window_since, window_until,
                  attempted_at, last_success_at, last_success_origin, last_success_window_since,
                  last_success_window_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(device_address, source) DO UPDATE SET
                 state = excluded.state,
                 detail = excluded.detail,
                 origin = excluded.origin,
                 window_since = excluded.window_since,
                 window_until = excluded.window_until,
                 attempted_at = excluded.attempted_at,
                 last_success_at = excluded.last_success_at,
                 last_success_origin = excluded.last_success_origin,
                 last_success_window_since = excluded.last_success_window_since,
                 last_success_window_until = excluded.last_success_window_until",
            params![
                device_address,
                source,
                update.state.as_str(),
                update.detail,
                update.origin,
                update.window_since,
                update.window_until,
                update.attempted_at,
                last_success_at,
                last_success_origin,
                last_success_window_since,
                last_success_window_until,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::test_support::*;

    #[test]
    fn coverage_merges_only_continuous_windows() {
        let (_directory, database) = database();
        let coverage = |source| {
            database
                .coverage(DEVICE, source)
                .expect("coverage")
                .expect("row")
        };
        database
            .record_coverage(DEVICE, "activity", 1_000, 2_000, 1)
            .expect("first");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 1_000,
                covered_to: 2_000
            }
        );

        // A later run that touches the stored tail extends it and keeps the early start.
        database
            .record_coverage(DEVICE, "activity", 1_500, 2_500, 2)
            .expect("forward");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 1_000,
                covered_to: 2_500
            }
        );

        // A backfill that touches the stored start extends it backwards.
        database
            .record_coverage(DEVICE, "activity", 500, 1_200, 3)
            .expect("backfill");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 500,
                covered_to: 2_500
            }
        );

        // A forward gap restarts continuity; the tail is what narrowing trusts.
        database
            .record_coverage(DEVICE, "activity", 3_000, 3_500, 4)
            .expect("gap");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 3_000,
                covered_to: 3_500
            }
        );

        // A disconnected older read does not displace the recent tail.
        database
            .record_coverage(DEVICE, "activity", 100, 450, 5)
            .expect("old");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 3_000,
                covered_to: 3_500
            }
        );

        // Sources never share a row.
        assert!(
            database
                .coverage(DEVICE, "sleep-basic")
                .expect("missing")
                .is_none()
        );
    }

    #[test]
    fn source_status_keeps_the_last_success_across_later_failures_and_empty_reads() {
        let (_directory, database) = database();
        assert!(
            database
                .source_status(DEVICE, SOURCE_STRESS)
                .expect("missing")
                .is_none(),
            "a source never attempted has no row"
        );

        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Ok,
                    detail: None,
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(1_000),
                    window_until: Some(2_000),
                    attempted_at: 2_100,
                },
            )
            .expect("first success");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Ok);
        assert_eq!(stored.last_success_at, Some(2_100));
        assert_eq!(
            stored.last_success_origin.as_deref(),
            Some("rrisqi_data.bin")
        );
        assert_eq!(stored.last_success_window_since, Some(1_000));

        // A failed attempt replaces the current state but never the last successful read.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Failed,
                    detail: Some("the transfer was interrupted".to_owned()),
                    origin: None,
                    window_since: Some(3_000),
                    window_until: Some(4_000),
                    attempted_at: 4_100,
                },
            )
            .expect("failure");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Failed);
        assert_eq!(stored.window_since, Some(3_000));
        assert_eq!(stored.last_success_at, Some(2_100));
        assert_eq!(
            stored.last_success_origin.as_deref(),
            Some("rrisqi_data.bin")
        );

        // A successful but empty read is still a success and moves the proof forward.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Empty,
                    detail: Some("no stress intervals in the window".to_owned()),
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(5_000),
                    window_until: Some(6_000),
                    attempted_at: 6_100,
                },
            )
            .expect("empty success");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Empty);
        assert_eq!(stored.last_success_at, Some(6_100));
        assert_eq!(stored.last_success_window_since, Some(5_000));
        assert_eq!(stored.last_success_window_until, Some(6_000));

        // A stale payload is not a successful read of the requested window and must keep the
        // earlier proven window.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Stale,
                    detail: Some("only older records".to_owned()),
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(7_000),
                    window_until: Some(8_000),
                    attempted_at: 8_100,
                },
            )
            .expect("stale");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Stale);
        assert_eq!(stored.last_success_at, Some(6_100));
        assert_eq!(stored.last_success_window_since, Some(5_000));
        assert_eq!(stored.last_success_window_until, Some(6_000));

        // Sources and watches are independent, exactly as coverage is.
        assert!(
            database
                .source_status(DEVICE, SOURCE_FILES_SLEEP)
                .expect("missing")
                .is_none()
        );
        assert!(
            database
                .source_status(OTHER_DEVICE, SOURCE_STRESS)
                .expect("missing")
                .is_none()
        );
    }
}
