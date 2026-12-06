use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chrono::Utc;
use serde_json::{Map, Value};

use huabridge_proto::policy::Area;
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::fetch::{
    AreaOutcome, FetchEvent, FetchOptions, FetchProgressSink, FetchWindow, fetch_areas,
};

use crate::backend::Backend;
use crate::output::{CliError, emit};
use crate::samples::{SampleStore, summary};

use super::util::{check_sim_policy, credential_required, parse_date, resolve_account};

/// Options of one `fetch` command.
#[derive(Debug, Clone)]
pub struct FetchArgs {
    /// Area name (`all` for every area).
    pub area: String,
    /// `--since`.
    pub since: Option<String>,
    /// `--until`.
    pub until: Option<String>,
    /// `--out`.
    pub out: PathBuf,
    /// `--max-records`.
    pub max_records: u64,
    /// `--no-workout-samples`.
    pub no_workout_samples: bool,
    /// `--ecg-samples`.
    pub ecg_samples: bool,
}

/// `fetch`: one authenticated connection per area and a sample run directory.
///
/// The
/// credential is checked before a session or a run directory is created, so a fetch without a
/// stored credential fails instead of writing an empty sample set.
///
/// The exit status tells a script what happened: non-zero when every requested area failed, zero
/// when at least one succeeded (the stderr line `N of M areas failed` names the rest). The report
/// and the samples are written either way.
///
/// # Errors
///
/// [`CliError::Usage`] for an unknown area or a reversed window; [`CliError::Failure`] when the
/// account or credential is missing, the model is unknown or a sample file cannot be written.
pub async fn fetch(
    backend: &mut Backend,
    args: &FetchArgs,
    json: bool,
) -> Result<ExitCode, CliError> {
    let areas = requested_areas(&args.area)?;
    let resolved = resolve_account()?;
    let now = Utc::now();
    let until = parse_date(args.until.as_deref(), now)?.unwrap_or(now);
    let since = parse_date(args.since.as_deref(), now)?
        .unwrap_or_else(|| until - chrono::Duration::days(7));
    let max_records = usize::try_from(args.max_records).unwrap_or(usize::MAX);
    let window = FetchWindow::new(since, until, max_records)
        .map_err(|error| CliError::usage(error.to_string()))?;

    // A read is refused without a verified credential, before any link is opened.
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }

    let profile = backend.prepare_session().await?;
    let store = SampleStore::new(&args.out)?;
    let run_directory = store.make_run_directory(now)?;

    // One authenticated connection per area with no host-imposed budget: every connection submits
    // the account (`1a/05`), which is what kept the Fit 4 from cutting it at about 26 s
    // (`docs/data/fit4-observed.md` quirk 8). The reconnect-and-resume path stays for a genuine
    // link drop; a diagnostic bisect can pass `FetchOptions::with_session_budget` here.
    let options = FetchOptions::new(window)
        .with_workout_samples(!args.no_workout_samples)
        .with_ecg_samples(args.ecg_samples);
    let mut opener = backend.opener(resolved.account.clone(), profile)?;
    let mut progress = StderrFetchProgress;
    let report = fetch_areas(&mut opener, &areas, &options, &mut progress).await;

    check_sim_policy(&opener)?;

    store.write_raw(&run_directory, &report.raw_files)?;

    let mut output = Map::new();
    for (area, outcome) in &report.results {
        output.insert(area.clone(), area_value(outcome));
    }
    output.insert(
        "meta".to_owned(),
        Value::Object(meta(backend.device_name(), &report, &run_directory)),
    );
    store.write(&output, &run_directory)?;
    if json {
        emit(&output, true, || {});
    } else {
        println!("Stored samples in {}", run_directory.display());
        println!("{}", summary(&output));
    }
    Ok(fetch_status(&report, &areas))
}

/// The exit status of one `fetch`: non-zero when every requested area failed.
///
/// A partial failure keeps exit 0 so `fetch all` stays usable when one area's service is absent, but
/// the stderr line says how many failed. The line goes to stderr in `--json` mode too, so stdout
/// stays one JSON document.
fn fetch_status(report: &huabridge_session::FetchReport, areas: &[Area]) -> ExitCode {
    let failed = areas
        .iter()
        .filter(|area| matches!(report.area(**area), Some(AreaOutcome::Error(_))))
        .count();
    if failed == 0 {
        return ExitCode::SUCCESS;
    }
    eprintln!("{failed} of {} areas failed", areas.len());
    if failed == areas.len() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// The requested areas in CLI order, `all` expanding to every area.
fn requested_areas(name: &str) -> Result<Vec<Area>, CliError> {
    if name == "all" {
        return Ok(Area::ALL.to_vec());
    }
    Area::from_name(name).map(|area| vec![area]).ok_or_else(|| {
        let names: Vec<&str> = Area::ALL.iter().map(|area| area.name()).collect();
        CliError::usage(format!("fetch requires an area: {}, all", names.join(", ")))
    })
}

/// One area outcome in the Swift shape: the value, `{"skipped": …}` or `{"error": …}`.
fn area_value(outcome: &AreaOutcome<Value>) -> Value {
    match outcome {
        AreaOutcome::Ok(value) => value.clone(),
        AreaOutcome::Skipped(reason) => {
            let mut object = Map::new();
            object.insert("skipped".to_owned(), Value::String(reason.clone()));
            Value::Object(object)
        }
        AreaOutcome::Error(message) => {
            let mut object = Map::new();
            object.insert("error".to_owned(), Value::String(message.clone()));
            Value::Object(object)
        }
    }
}

/// `meta.json`: the Swift keys, no address, account id or key.
fn meta(
    device_name: &str,
    report: &huabridge_session::FetchReport,
    directory: &Path,
) -> Map<String, Value> {
    let mut meta = Map::new();
    meta.insert("device".to_owned(), Value::String(device_name.to_owned()));
    meta.insert("intent".to_owned(), Value::String("reconnect".to_owned()));
    meta.insert("since".to_owned(), Value::String(report.since.clone()));
    meta.insert("until".to_owned(), Value::String(report.until.clone()));
    meta.insert(
        "sampleDirectory".to_owned(),
        Value::String(directory.display().to_string()),
    );
    meta.insert("connectionsPerArea".to_owned(), Value::Bool(true));
    meta
}

/// Fetch progress lines: area boundaries and the readers' per-record lines.
struct StderrFetchProgress;

impl FetchProgressSink for StderrFetchProgress {
    fn event(&mut self, event: FetchEvent) {
        match event {
            FetchEvent::AreaStarted(area) => {
                eprintln!("… connecting for {}", area.name());
                eprintln!("… reading {}", area.name());
            }
            FetchEvent::Message(message) => eprintln!("… {message}"),
            FetchEvent::AreaFinished { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, TimeZone as _};

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 12, 0, 0)
            .single()
            .expect("timestamp")
    }

    #[test]
    fn area_names_cover_all_and_every_single_area() {
        assert_eq!(requested_areas("all").expect("all").len(), Area::ALL.len());
        assert_eq!(requested_areas("files").expect("files"), vec![Area::Files]);
        let error = requested_areas("steps").expect_err("unknown area");
        assert!(error.to_string().contains("capabilities"));
    }

    #[test]
    fn area_outcomes_use_the_swift_error_and_skipped_keys() {
        let ok = area_value(&AreaOutcome::Ok(serde_json::json!({"count": 1})));
        assert_eq!(ok["count"], 1);
        let skipped = area_value(&AreaOutcome::Skipped("service 0x07".to_owned()));
        assert_eq!(skipped["skipped"], "service 0x07");
        let failed = area_value(&AreaOutcome::Error("refused".to_owned()));
        assert_eq!(failed["error"], "refused");
    }

    #[test]
    fn meta_has_the_swift_keys_and_no_address() {
        let report = huabridge_session::FetchReport::new(
            &FetchWindow::new(now(), now() + chrono::Duration::days(1), 10).expect("window"),
        );
        let meta = meta("watch", &report, Path::new("/tmp/run"));
        let keys: Vec<&str> = meta.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec![
                "connectionsPerArea",
                "device",
                "intent",
                "sampleDirectory",
                "since",
                "until"
            ]
        );
        assert_eq!(meta["intent"], "reconnect");
        assert!(!meta.values().any(|value| value == "AA:BB:CC:DD:EE:FF"));
    }

    #[test]
    fn fetch_exit_status_is_nonzero_only_when_every_area_failed() {
        let window =
            FetchWindow::new(now(), now() + chrono::Duration::days(1), 10).expect("window");
        let mut report = huabridge_session::fetch::FetchReport::new(&window);
        report.results.insert(
            Area::Activity.name().to_owned(),
            AreaOutcome::Ok(serde_json::json!({ "days": [] })),
        );
        report.results.insert(
            Area::Sleep.name().to_owned(),
            AreaOutcome::Error("the watch refused the area".to_owned()),
        );
        report.results.insert(
            Area::Music.name().to_owned(),
            AreaOutcome::Skipped("service 0x25".to_owned()),
        );

        assert_eq!(fetch_status(&report, &[Area::Activity]), ExitCode::SUCCESS);
        assert_eq!(
            fetch_status(&report, &[Area::Activity, Area::Sleep]),
            ExitCode::SUCCESS,
            "one successful area keeps exit 0"
        );
        assert_eq!(
            fetch_status(&report, &[Area::Sleep, Area::Music]),
            ExitCode::SUCCESS,
            "a skipped area is not a failed one"
        );
        assert_eq!(fetch_status(&report, &[Area::Sleep]), ExitCode::from(1));
    }
}
