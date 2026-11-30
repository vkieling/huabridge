//! The store checkpoint that records each area as it finishes.

use super::*;

/// Persists each finished area as soon as the fetch loop reports it.
///
/// A crash or cancel after area N leaves areas 1..=N in the store and the cache; the final bulk
/// write then skips exactly those areas. Every write is idempotent, so a repeated area (a resumed
/// run) cannot create a second row or a second raw file.
pub(super) struct StoreCheckpoint {
    state: Arc<AppState>,
    database: Arc<Mutex<Database>>,
    address: String,
    started_at: i64,
    /// The exact per-area windows this run reads, so coverage records what was actually read.
    options: FetchOptions,
    /// The dialog's per-area list, so a cancelled run still shows what its checkpoints stored.
    progress: Arc<Mutex<Vec<AreaProgress>>>,
    written: Vec<Area>,
    records: i64,
    areas: u32,
    failure: Option<String>,
}

impl StoreCheckpoint {
    pub(super) fn new(
        state: Arc<AppState>,
        database: Arc<Mutex<Database>>,
        address: &str,
        started_at: i64,
        options: FetchOptions,
        progress: Arc<Mutex<Vec<AreaProgress>>>,
    ) -> Self {
        Self {
            state,
            database,
            address: address.to_owned(),
            started_at,
            options,
            progress,
            written: Vec::new(),
            records: 0,
            areas: 0,
            failure: None,
        }
    }

    pub(super) fn written(&self) -> &[Area] {
        &self.written
    }

    pub(super) fn records(&self) -> i64 {
        self.records
    }

    pub(super) fn areas(&self) -> u32 {
        self.areas
    }

    pub(super) fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }
}

impl AreaCheckpoint for StoreCheckpoint {
    fn area_finished(
        &mut self,
        area: Area,
        outcome: &AreaOutcome<serde_json::Value>,
        raw_files: &[RawFile],
    ) {
        if self.written.contains(&area) {
            return;
        }
        let started = Instant::now();
        let captured_at = Utc::now().timestamp();
        let result = (|| -> CommandResult<(i64, u32)> {
            let cache = self.state.cache(&self.address)?;
            let guard = lock(&self.database);
            let persisted = persist_area(
                &guard,
                &cache,
                &self.address,
                captured_at,
                area,
                outcome,
                raw_files,
            )?;
            let (state_kind, records, message) = outcome_summary(outcome);
            let sync_outcome = match state_kind {
                AreaState::Done => SyncOutcome::Ok,
                AreaState::Skipped => SyncOutcome::Skipped,
                _ => SyncOutcome::Error,
            };
            record_area(
                &guard,
                &self.address,
                area,
                (self.started_at, captured_at),
                sync_outcome,
                records,
                message.as_deref(),
            )?;
            // Only after the area document/rows are in the store: coverage is the proof a later
            // run may narrow against, so a failed write must not create it.
            record_area_coverage(
                &guard,
                &self.address,
                area,
                outcome,
                self.options.window_for(area),
                captured_at,
            )?;
            record_area_source_status(
                &guard,
                &self.address,
                area,
                outcome,
                self.options.window_for(area),
                captured_at,
            )?;
            Ok((persisted.records, persisted.areas))
        })();
        match result {
            Ok((records, areas)) => {
                self.records = self.records.saturating_add(records);
                self.areas = self.areas.saturating_add(areas);
                self.written.push(area);
            }
            Err(error) => {
                if self.failure.is_none() {
                    self.failure = Some(error.to_string());
                }
            }
        }
        // The dialog reads this list when the fetch is cancelled and no report returns; record the
        // document's own row count and message now, exactly as the final report loop would.
        let (state_kind, records, message) = outcome_summary(outcome);
        {
            let mut entries = lock(&self.progress);
            if let Some(entry) = entries.iter_mut().find(|entry| entry.area == area.name()) {
                entry.records = Some(records);
                if state_kind == AreaState::Failed {
                    entry.message = message;
                }
            }
        }
        if sync_timing_enabled() {
            let line = checkpoint_timing_line(area, started.elapsed());
            tracing::debug!(target: SYNC_TIMING_TARGET, "{line}");
        }
    }
}

pub(super) fn requested_areas(names: &[String]) -> CommandResult<Vec<Area>> {
    if names.is_empty() {
        return Ok(Area::ALL.to_vec());
    }
    names
        .iter()
        .map(|name| Area::from_name(name).ok_or_else(|| CommandError::UnknownArea(name.clone())))
        .collect()
}

pub(super) fn outcome_summary(
    outcome: &AreaOutcome<serde_json::Value>,
) -> (AreaState, i64, Option<String>) {
    match outcome {
        AreaOutcome::Ok(value) => (AreaState::Done, document_records(value), None),
        AreaOutcome::Skipped(reason) => (AreaState::Skipped, 0, Some(reason.clone())),
        AreaOutcome::Error(message) => (AreaState::Failed, 0, Some(message.clone())),
    }
}

/// Counts the arrays in one area document, which is how many rows the store writes.
pub(super) fn document_records(value: &serde_json::Value) -> i64 {
    let Some(object) = value.as_object() else {
        return 0;
    };
    let mut records = 0i64;
    for (key, value) in object {
        if let Some(rows) = value.as_array() {
            records += i64::try_from(rows.len()).unwrap_or(i64::MAX);
            if key == "records" {
                for row in rows {
                    records += row
                        .get("periods")
                        .and_then(serde_json::Value::as_array)
                        .map_or(0, |periods| {
                            i64::try_from(periods.len()).unwrap_or(i64::MAX)
                        });
                }
            }
        }
    }
    // A device or capability document has no array at the top level but is still one read.
    if records == 0 && !object.is_empty() {
        1
    } else {
        records
    }
}

/// The opt-in persistence timing line: durations, counts and no device address.
///
/// `store` is the report write (area documents, rows and raw files);
/// `rows` is the per-area `sync_runs` loop; `fetch_ms` is the monotonic span around the
/// `fetch_areas` call. It is emitted only when `HUABRIDGE_SYNC_TIMING=1`.
pub(super) fn persist_timing_line(
    ok: bool,
    records: i64,
    areas: u32,
    store: Duration,
    rows: Duration,
    fetch: Duration,
) -> String {
    format!(
        "sync timing persist outcome={} records={records} areas={areas} store_ms={:.1} \
         rows_ms={:.1} fetch_ms={:.1}",
        if ok { "ok" } else { "error" },
        store.as_secs_f64() * 1_000.0,
        rows.as_secs_f64() * 1_000.0,
        fetch.as_secs_f64() * 1_000.0,
    )
}

/// The opt-in per-area checkpoint line: the area name and its write time only.
pub(super) fn checkpoint_timing_line(area: Area, persist: Duration) -> String {
    format!(
        "sync timing checkpoint area={} persist_ms={:.1}",
        area.name(),
        persist.as_secs_f64() * 1_000.0,
    )
}

pub(super) fn persist_report_to_store(
    state: &AppState,
    database: &Arc<Mutex<Database>>,
    address: &str,
    report: &FetchReport,
    captured_at: i64,
    skip_areas: &[Area],
    skip_raw_files: bool,
) -> CommandResult<(i64, u32)> {
    let cache = state.cache(address)?;
    let guard = database
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let persisted = persist_report_skipping(
        &guard,
        &cache,
        address,
        captured_at,
        report,
        skip_areas,
        skip_raw_files,
    )?;
    Ok((persisted.records, persisted.areas))
}

pub(super) fn stored_battery(state: &AppState, address: &str) -> Option<(Option<u32>, bool)> {
    let cache = state.cache(address).ok()?;
    let value = cache.read("device").ok()??;
    let level = value
        .get("battery")
        .and_then(|battery| battery.get("level"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|level| u32::try_from(level).ok());
    let charging = value
        .get("battery")
        .and_then(|battery| battery.get("componentStatus"))
        .and_then(serde_json::Value::as_array)
        .is_some_and(|status| status.iter().any(|value| value.as_u64() == Some(1)));
    Some((level, charging))
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
