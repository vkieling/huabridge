//! Per-source read status and coverage recording for a finished area.

use super::*;

/// Records the coverage a successfully persisted area proves.
///
/// Call it only after the area's data reached the store; a read that was not stored must not narrow
/// the next run.
pub(super) fn record_area_coverage(
    database: &Database,
    address: &str,
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    updated_at: i64,
) -> CommandResult<()> {
    for source in covered_sources(area, outcome, window) {
        database.record_coverage(
            address,
            source,
            window.since.timestamp(),
            window.until.timestamp(),
            updated_at,
        )?;
    }
    Ok(())
}

/// Records the durable read status of the sleep and stress sources in one area outcome.
///
/// This is deliberately separate from [`record_area_coverage`]: coverage says what the next sync may
/// skip, while this says what the last attempt produced. An `Ok` area can still have a failed or
/// unreadable sub-source, and a failed area must keep an earlier success. Call it only after the
/// area reached the store.
pub(super) fn record_area_source_status(
    database: &Database,
    address: &str,
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> CommandResult<()> {
    for (source, update) in source_status_updates(area, outcome, window, attempted_at) {
        database.record_source_status(address, source, &update)?;
    }
    Ok(())
}

/// The status updates one area outcome proves.
///
/// Basic sleep has one source; Files has the detailed-sleep and stress sources. Every other area
/// leaves both absent, so a run that excludes Files does not overwrite its last status.
pub(super) fn source_status_updates(
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> Vec<(&'static str, SourceStatusUpdate)> {
    match area {
        Area::Sleep => vec![(
            SOURCE_SLEEP_BASIC,
            basic_sleep_status(outcome, window, attempted_at),
        )],
        Area::Files => vec![
            (
                SOURCE_FILES_SLEEP,
                files_sleep_status(outcome, window, attempted_at),
            ),
            (
                SOURCE_STRESS,
                files_stress_status(outcome, window, attempted_at),
            ),
        ],
        _ => Vec::new(),
    }
}

/// The status of the basic `07/0D` sleep source.
pub(super) fn basic_sleep_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match outcome {
        AreaOutcome::Ok(value) => {
            if value
                .get("recordsTruncated")
                .and_then(serde_json::Value::as_bool)
                != Some(false)
            {
                return status_update(
                    SourceState::Failed,
                    Some("The sleep read was truncated or incomplete."),
                    None,
                    window,
                    attempted_at,
                );
            }
            match basic_sleep_has_periods(value) {
                Some(true) => {
                    status_update(SourceState::Ok, None, Some("07/0D"), window, attempted_at)
                }
                Some(false) => status_update(
                    SourceState::Empty,
                    Some("No sleep periods in this window."),
                    Some("07/0D"),
                    window,
                    attempted_at,
                ),
                None => status_update(
                    SourceState::Failed,
                    Some("The sleep read returned no period list."),
                    None,
                    window,
                    attempted_at,
                ),
            }
        }
        AreaOutcome::Skipped(reason)
            if reason == huabridge_session::fetch::UNREACHABLE_AREA_SKIP =>
        {
            status_update(
                SourceState::NotSynced,
                Some(reason),
                None,
                window,
                attempted_at,
            )
        }
        AreaOutcome::Skipped(reason) => status_update(
            SourceState::Unsupported,
            Some(reason),
            None,
            window,
            attempted_at,
        ),
        AreaOutcome::Error(message) => status_update(
            SourceState::Failed,
            Some(message),
            None,
            window,
            attempted_at,
        ),
    }
}

/// True when the basic sleep document holds at least one period with a documented sleep code.
///
/// `isSleep` is written by the session for every period; the `typeCode` fallback keeps an older
/// document readable without inventing a value for codes the Fit 4 uses for daytime watch states.
pub(super) fn basic_sleep_has_periods(value: &serde_json::Value) -> Option<bool> {
    if let Some(periods) = value.get("periods").and_then(serde_json::Value::as_array) {
        return Some(periods.iter().any(is_sleep_period));
    }
    let records = value.get("records").and_then(serde_json::Value::as_array)?;
    Some(records.iter().any(|record| {
        record
            .get("periods")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|periods| periods.iter().any(is_sleep_period))
    }))
}

/// True for a period the session marked as sleep, or one carrying a documented sleep type code.
pub(super) fn is_sleep_period(period: &serde_json::Value) -> bool {
    period
        .get("isSleep")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or_else(|| {
            matches!(
                period.get("typeCode").and_then(serde_json::Value::as_i64),
                Some(0x06 | 0x07)
            )
        })
}

/// The status of the Files detailed-sleep source (dictionary or legacy fallback).
pub(super) fn files_sleep_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    let AreaOutcome::Ok(value) = outcome else {
        return files_common_status(outcome, window, attempted_at);
    };
    let sleep = value.get("sleep");
    let legacy = value.get("sleepLegacy");

    if let Some(document) = sleep {
        if let Some(sleeps) = document.get("sleeps").and_then(serde_json::Value::as_array) {
            return parsed_records_status(
                sleeps,
                "TruSleep dictionary",
                "No detailed sleep records in this window.",
                "The watch returned only detailed sleep records older than this window.",
                window,
                attempted_at,
            );
        }
        if let Some(periods) = document
            .get("periods")
            .and_then(serde_json::Value::as_array)
        {
            return parsed_records_status(
                periods,
                "sleep_state.bin",
                "No legacy sleep periods in this window.",
                "The watch returned only legacy sleep periods older than this window.",
                window,
                attempted_at,
            );
        }
    }

    if let Some(document) = legacy {
        if let Some(periods) = document
            .get("periods")
            .and_then(serde_json::Value::as_array)
        {
            return parsed_records_status(
                periods,
                "sleep_state.bin",
                "No legacy sleep periods in this window.",
                "The watch returned only legacy sleep periods older than this window.",
                window,
                attempted_at,
            );
        }
        if let Some(error) = document.get("error").and_then(serde_json::Value::as_str) {
            return status_update(SourceState::Failed, Some(error), None, window, attempted_at);
        }
    }

    if let Some(error) = sleep
        .and_then(|document| document.get("error"))
        .and_then(serde_json::Value::as_str)
    {
        let state = if error.starts_with("Malformed Huawei data:") {
            SourceState::Unrecognized
        } else {
            SourceState::Failed
        };
        return status_update(state, Some(error), None, window, attempted_at);
    }
    if let Some(skipped) = sleep
        .and_then(|document| document.get("skipped"))
        .and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    if let Some(skipped) = legacy
        .and_then(|document| document.get("skipped"))
        .and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    status_update(
        SourceState::Failed,
        Some("The files read returned no detailed sleep document."),
        None,
        window,
        attempted_at,
    )
}

/// The status of the Files stress source.
pub(super) fn files_stress_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    let AreaOutcome::Ok(value) = outcome else {
        return files_common_status(outcome, window, attempted_at);
    };
    let Some(document) = value.get("stress") else {
        return status_update(
            SourceState::Failed,
            Some("The files read returned no stress document."),
            None,
            window,
            attempted_at,
        );
    };
    if let Some(entries) = document
        .get("entries")
        .and_then(serde_json::Value::as_array)
    {
        if document
            .get("unrecognized")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            return status_update(
                SourceState::Unrecognized,
                Some("Some stress files use a format the app does not decode."),
                None,
                window,
                attempted_at,
            );
        }
        match stress_completeness(document) {
            StressCompleteness::Complete => {}
            StressCompleteness::Incomplete => {
                return status_update(
                    SourceState::Failed,
                    Some("The stress file ended before its last record; the series is incomplete."),
                    None,
                    window,
                    attempted_at,
                );
            }
            StressCompleteness::Unknown => {
                return status_update(
                    SourceState::Failed,
                    Some("The stress file did not report enough to prove it is complete."),
                    None,
                    window,
                    attempted_at,
                );
            }
        }
        let origin = if document.get("version").is_some() {
            "rrisqi_data.bin"
        } else {
            "RRI files"
        };
        return parsed_records_status(
            entries,
            origin,
            "No stress intervals in this window.",
            "The watch returned only stress intervals older than this window.",
            window,
            attempted_at,
        );
    }
    if document.get("version").is_some()
        && let Some(note) = document.get("note").and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unrecognized,
            Some(note),
            None,
            window,
            attempted_at,
        );
    }
    if let Some(error) = document.get("error").and_then(serde_json::Value::as_str) {
        return status_update(SourceState::Failed, Some(error), None, window, attempted_at);
    }
    if let Some(skipped) = document.get("skipped").and_then(serde_json::Value::as_str) {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    status_update(
        SourceState::Failed,
        Some("The files read returned no stress document."),
        None,
        window,
        attempted_at,
    )
}

/// The status an unread files area proves for both of its sources.
pub(super) fn files_common_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match outcome {
        AreaOutcome::Skipped(reason)
            if reason == huabridge_session::fetch::UNREACHABLE_AREA_SKIP =>
        {
            status_update(
                SourceState::NotSynced,
                Some(reason),
                None,
                window,
                attempted_at,
            )
        }
        AreaOutcome::Skipped(reason) => status_update(
            SourceState::Unsupported,
            Some(reason),
            None,
            window,
            attempted_at,
        ),
        AreaOutcome::Error(message) => status_update(
            SourceState::Failed,
            Some(message),
            None,
            window,
            attempted_at,
        ),
        // The caller already parsed a Files document.
        AreaOutcome::Ok(_) => status_update(
            SourceState::Failed,
            Some("The files read returned no document."),
            None,
            window,
            attempted_at,
        ),
    }
}

/// A parsed source judged against the requested window.
///
/// An empty list is a successful empty window; any overlapping record is a success; records that
/// exist only outside the window are `Stale`; records without usable bounds cannot prove the
/// window and are `Failed`.
pub(super) fn parsed_records_status(
    records: &[serde_json::Value],
    origin: &str,
    empty_detail: &str,
    stale_detail: &str,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match window_evidence(records, window) {
        WindowEvidence::Empty => status_update(
            SourceState::Empty,
            Some(empty_detail),
            Some(origin),
            window,
            attempted_at,
        ),
        WindowEvidence::InWindow => {
            status_update(SourceState::Ok, None, Some(origin), window, attempted_at)
        }
        WindowEvidence::Stale => status_update(
            SourceState::Stale,
            Some(stale_detail),
            Some(origin),
            window,
            attempted_at,
        ),
        WindowEvidence::Unknown => status_update(
            SourceState::Failed,
            Some("The records carried no usable window bounds."),
            None,
            window,
            attempted_at,
        ),
    }
}

/// One status update with the window and attempt time already attached.
pub(super) fn status_update(
    state: SourceState,
    detail: Option<&str>,
    origin: Option<&str>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    SourceStatusUpdate {
        state,
        detail: detail.map(str::to_owned),
        origin: origin.map(str::to_owned),
        window_since: Some(window.since.timestamp()),
        window_until: Some(window.until.timestamp()),
        attempted_at,
    }
}
