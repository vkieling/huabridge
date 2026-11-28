//! Command bodies: the port of `CLI.run` (`macos/Sources/HuaweiFitCLI/CommandLine.swift`).
//!
//! Every command keeps the Swift output: the same JSON key names (camelCase), the same human
//! summary lines, and the same safety prompts. `fetch` and `pair` open sessions through
//! [`huabridge_session`]; `probe` sends its one `01/01` request through [`huabridge_session::channel`].
//! No command writes a time, settings, sync, reset or account-switch command — the policy refuses
//! them before the transport sees a byte.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, TimeZone as _, Utc};
use serde_json::{Map, Value};

use huabridge_devices::Support;
use huabridge_devices::profile::DeviceProfile;
use huabridge_proto::codec::link;
use huabridge_proto::codec::music::{ALL_SONGS_PLAYLIST, OPERATION_SUCCESS};
use huabridge_proto::codec::watchface::WatchfaceOperation;
use huabridge_proto::frame;
use huabridge_proto::policy::{Area, Intent};
use huabridge_proto::tlv::Tlv;
use huabridge_session::account::{self as account_source, AccountError};
use huabridge_session::channel::{Channel, Request};
use huabridge_session::connect::{AuthenticatedSession, ConnectError, ProgressEvent, ProgressSink};
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::fetch::{
    AreaOutcome, FetchEvent, FetchOptions, FetchProgressSink, FetchWindow, SessionOpener,
    fetch_areas,
};
use huabridge_session::music_manage::{DeleteMusicRequest, UNREACHABLE_DELETE_NOTE};
use huabridge_session::music_upload::{UPLOAD_METADATA_WAIT, UploadOptions, UploadSessions};
use huabridge_session::watchface_manage::{UNREACHABLE_MANAGE_NOTE, WatchfaceManageRequest};
use huabridge_store::credential_file::FileCredentialStore;

use crate::backend::{Backend, HUAWEI_SERVICE_UUID, find_device, normalize_address};
use crate::output::{CliError, emit};
use crate::report::{self, SessionFacts};
use crate::samples::{SampleStore, summary};

/// Default sample root, `SampleStore`'s Swift default.
pub const DEFAULT_SAMPLE_ROOT: &str = "samples";
/// Default cap on indexed records (`HuaweiFetchOptions.maxRecords`).
pub const DEFAULT_MAX_RECORDS: u64 = 2_000;

/// `doctor`: platform and controller state, no connection.
///
/// Port of the `doctor` case. The simulator reports itself instead of a macOS controller.
///
/// # Errors
///
/// The helper spawn/diagnose failure on macOS.
pub async fn doctor(backend: &Backend, json: bool) -> Result<(), CliError> {
    let (available, power_state) = backend.controller().await?;
    let mut result = Map::new();
    result.insert(
        "platform".to_owned(),
        Value::String(
            if backend.is_sim() {
                "simulator"
            } else {
                "macOS"
            }
            .to_owned(),
        ),
    );
    result.insert(
        "bluetoothControllerAvailable".to_owned(),
        Value::Bool(available),
    );
    result.insert(
        "bluetoothPowerState".to_owned(),
        Value::String(power_state.clone()),
    );
    result.insert(
        "huaweiServiceUUID".to_owned(),
        Value::String(HUAWEI_SERVICE_UUID.to_owned()),
    );
    result.insert("authenticationAttempted".to_owned(), Value::Bool(false));
    result.insert("healthDataAccessed".to_owned(), Value::Bool(false));
    emit(&result, json, || {
        println!(
            "Platform: {}",
            if backend.is_sim() {
                "simulator"
            } else {
                "macOS"
            }
        );
        println!(
            "Bluetooth controller: {}",
            if available {
                "available"
            } else {
                "unavailable"
            }
        );
        println!("Bluetooth power: {power_state}");
        println!("Huawei RFCOMM service UUID: {HUAWEI_SERVICE_UUID}");
        println!("This command does not connect to or modify the watch.");
    });
    Ok(())
}

/// `devices`: the paired-device list.
///
/// Port of the `devices` case, including the empty-list sentence.
///
/// # Errors
///
/// The helper failure on macOS.
pub async fn devices(backend: &Backend, json: bool) -> Result<(), CliError> {
    let devices = backend.paired_devices().await?;
    let list = device_values(&devices);
    let mut result = Map::new();
    result.insert("devices".to_owned(), Value::Array(list));
    emit(&result, json, || {
        if devices.is_empty() {
            println!("No Bluetooth devices are paired with this Mac.");
        } else {
            for device in &devices {
                println!(
                    "{}  {}  paired=true",
                    device.name.as_deref().unwrap_or("Unknown device"),
                    device.address
                );
            }
        }
    });
    Ok(())
}

/// `scan`: one bounded inquiry.
///
/// Port of the `scan` case. The helper reports no separate timeout flag, so `scanTimedOut` is
/// `false` on a successful inquiry.
///
/// # Errors
///
/// The helper failure on macOS.
pub async fn scan(backend: &Backend, timeout: Duration, json: bool) -> Result<(), CliError> {
    let devices = backend.scan(timeout).await?;
    let list = device_values(&devices);
    let mut result = Map::new();
    result.insert("devices".to_owned(), Value::Array(list));
    result.insert("scanTimedOut".to_owned(), Value::Bool(false));
    emit(&result, json, || {
        if devices.is_empty() {
            println!("No devices found. A failed inquiry does not prove RFCOMM is unavailable.");
        } else {
            for device in &devices {
                println!(
                    "{}  {}  paired=true",
                    device.name.as_deref().unwrap_or("Unknown device"),
                    device.address
                );
            }
        }
    });
    Ok(())
}

/// `services`: SDP only, no RFCOMM data channel.
///
/// Port of the `services` case. The address is echoed in the JSON (Swift does) but never written
/// to stderr or a sample file.
///
/// # Errors
///
/// The helper failure, or [`CliError::Failure`] when the Huawei record is absent or has no
/// RFCOMM channel.
pub async fn services(backend: &Backend, verbose: bool, json: bool) -> Result<(), CliError> {
    if verbose {
        eprintln!("Querying Huawei's SDP service UUID…");
    }
    let records = backend.services().await?;
    let record = records
        .iter()
        .find(|record| record.uuid.eq_ignore_ascii_case(HUAWEI_SERVICE_UUID))
        .ok_or_else(|| {
            CliError::failure(
                "The SDP query returned no Huawei RFCOMM service record for this device.",
            )
        })?;
    let channel = record.rfcomm_channel.ok_or_else(|| {
        CliError::failure(
            "The Huawei SDP record has no RFCOMM channel; the data path is unavailable.",
        )
    })?;
    let device_name = resolved_device_name(backend).await;
    let mut result = Map::new();
    result.insert("device".to_owned(), Value::String(device_name.clone()));
    result.insert(
        "address".to_owned(),
        Value::String(normalize_address(backend.address())),
    );
    result.insert(
        "serviceUUID".to_owned(),
        Value::String(HUAWEI_SERVICE_UUID.to_owned()),
    );
    result.insert("found".to_owned(), Value::Bool(true));
    result.insert("rfcommChannel".to_owned(), Value::from(channel));
    result.insert("authenticated".to_owned(), Value::Bool(false));
    emit(&result, json, || {
        println!("Device: {device_name}");
        println!("Huawei service: found ({HUAWEI_SERVICE_UUID})");
        println!("RFCOMM channel: {channel}");
        println!("No RFCOMM data channel was opened; authentication was not attempted.");
    });
    Ok(())
}

/// `probe`: exactly one unencrypted `01/01` request, with an optional capture.
///
/// Port of the `probe` case and `BluetoothClient.probe`: one link-parameters request, CRC-checked
/// by the frame decoder, an optional new-file capture of the raw reply bytes, and no
/// authentication. `--capture` never overwrites.
///
/// # Errors
///
/// A transport/channel/frame failure, or [`CliError::Failure`] when the capture file exists.
pub async fn probe(
    backend: &Backend,
    capture: Option<&Path>,
    json: bool,
    verbose: bool,
) -> Result<(), CliError> {
    eprintln!(
        "Safety: this sends one unencrypted link-parameters query only. No authentication, pairing API, reset, or sync command is used. macOS/watch may still request Bluetooth pairing as part of opening RFCOMM; cancel that prompt if it appears."
    );
    if verbose {
        eprintln!("Connecting…");
    }
    // `probe` never authenticates, so `prepare_session` never runs: resolve the paired name from
    // the helper's local device list instead of the `Unknown device` placeholder.
    let device_name = resolved_device_name(backend).await;
    let link = backend.open_link().await?;
    let transport = link.transport;
    let mut channel = Channel::new(transport, backend.timeout(), Intent::Probe);
    let payload = Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]);
    let reply = channel
        .request(Request::new(link::SERVICE, link::COMMAND, &payload))
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
    let parameters =
        link::parse(&reply.payload).map_err(|error| CliError::failure(error.to_string()))?;
    let wire = frame::encode(&reply, 244)
        .map_err(|error| CliError::failure(error.to_string()))?
        .concat();
    if let Some(path) = capture {
        write_capture(path, &wire)?;
    }
    let parameters = serde_json::to_value(&parameters).map_err(|error| {
        CliError::failure(format!("the reply summary did not serialize: {error}"))
    })?;
    let mut result = Map::new();
    result.insert("device".to_owned(), Value::String(device_name.clone()));
    result.insert(
        "address".to_owned(),
        Value::String(normalize_address(backend.address())),
    );
    result.insert(
        "serviceUUID".to_owned(),
        Value::String(HUAWEI_SERVICE_UUID.to_owned()),
    );
    result.insert("responseBytes".to_owned(), Value::from(wire.len()));
    result.insert("crcValid".to_owned(), Value::Bool(true));
    result.insert("parameters".to_owned(), parameters);
    result.insert("authenticated".to_owned(), Value::Bool(false));
    result.insert("healthDataSynced".to_owned(), Value::Bool(false));
    if let Some(path) = capture {
        result.insert(
            "capturePath".to_owned(),
            Value::String(path.display().to_string()),
        );
    }
    let response_bytes = wire.len();
    channel.close().await;
    let parameters = result
        .get("parameters")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    emit(&result, json, || {
        println!(
            "Device: {device_name} ({})",
            normalize_address(backend.address())
        );
        println!("Huawei service: found");
        println!("Link-parameters response: valid; CRC passed; {response_bytes} bytes");
        if let Value::Object(object) = &parameters
            && !object.is_empty()
        {
            for (key, value) in object {
                println!("{key}: {}", display_json(value));
            }
        } else {
            println!("No recognized link-parameter TLVs were returned.");
        }
        println!("Authenticated: no");
        println!("Health data synced: no");
        if let Some(path) = capture {
            println!("Raw response capture: {}", path.display());
        }
        println!("Disconnected.");
    });
    Ok(())
}

/// `diagnose`: what macOS already knows plus the stored-credential state.
///
/// Port of the `diagnose` case and `credentialState(address:)`. Like Swift, the plain result is
/// always JSON; `--json` changes nothing there.
///
/// With `--report` the command also queries SDP and, when a verified credential exists, opens
/// exactly one read-only `fetch device` session to collect the authentication path, LinkParams
/// bytes, capability map and non-identifying product versions. It never binds and writes nothing.
/// The report is human-readable by default and JSON with `--json`.
///
/// # Errors
///
/// The helper failure on macOS, or a simulator policy violation while reading the report.
pub async fn diagnose(
    backend: &mut Backend,
    json: bool,
    with_report: bool,
) -> Result<(), CliError> {
    let mut result = backend.diagnose().await?;
    result.insert(
        "credentialState".to_owned(),
        Value::String(credential_state(backend)),
    );
    result.insert(
        "credentialFile".to_owned(),
        Value::String(backend.store().url().display().to_string()),
    );
    if !with_report {
        emit(&result, true, || {});
        return Ok(());
    }

    let profile = backend.report_profile().await;
    let expected_sdp = report::expected_sdp(profile.as_ref());
    let sdp = match backend.services().await {
        Ok(records) => report::sdp_facts(&records, Some(expected_sdp)),
        Err(error) => report::sdp_failure(&error),
    };
    let credential = credential_state(backend);
    let session = report_session(backend, profile.as_ref(), &credential).await?;
    let report = report::build(profile.as_ref(), &result, sdp, credential, session);
    let object = report::to_json(&report);
    emit(&object, json, || {
        println!("{}", report::render_human(&report))
    });
    Ok(())
}

/// Collects the report's one read-only session, or says why it cannot.
async fn report_session(
    backend: &Backend,
    profile: Option<&huabridge_devices::profile::DeviceProfile>,
    credential: &str,
) -> Result<SessionFacts, CliError> {
    let Some(profile) = profile else {
        return Ok(SessionFacts::Skipped {
            reason: "unknownModel",
        });
    };
    let Ok(resolved) = resolve_account() else {
        return Ok(SessionFacts::Skipped {
            reason: "accountIDNotConfigured",
        });
    };
    if credential != "verified" {
        return Ok(SessionFacts::Skipped {
            reason: "noVerifiedCredential",
        });
    }
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Ok(SessionFacts::Skipped {
                reason: "noVerifiedCredential",
            });
        }
        Err(_) => {
            return Ok(SessionFacts::Skipped {
                reason: "credentialUnreadable",
            });
        }
    }

    let mut opener = backend.opener(resolved.account, profile.clone())?;
    match opener.open(Area::Device).await {
        Ok(mut session) => {
            let facts = report::connected_facts(&mut session).await;
            session.close().await;
            check_sim_policy(&opener)?;
            Ok(SessionFacts::Connected(facts))
        }
        Err(error) => Ok(SessionFacts::Failed {
            stage: error.stage().as_str().to_owned(),
            detail: error.to_string(),
        }),
    }
}

/// `pair`: one same-account attempt, plus one stale-pairing recovery, with the on-watch prompt
/// warning first.
///
/// Port of the `pair` case and `PairingClient.pairSameAccount`. The confirmation flag is checked
/// before any account or transport work. When the watch rejects a verified credential, the shared
/// recovery backs the record up, retires it and does one first bind; every other failure stands.
///
/// # Errors
///
/// [`CliError::Usage`] without `--confirm-same-account-pair`; [`CliError::Failure`] when the
/// account is unconfigured or the session fails.
pub async fn pair(backend: &mut Backend, confirm: bool) -> Result<(), CliError> {
    if !confirm {
        return Err(CliError::usage(
            "pair can change the watch's trust state; re-run with --confirm-same-account-pair",
        ));
    }
    let resolved = resolve_account()?;
    eprintln!(
        "Same-account pairing with {}. Accept a pairing confirmation on the watch if shown; DECLINE any reset/restore prompt. One stale-pairing rebind may follow; nothing else is retried.",
        resolved.account.masked()
    );
    // Resolve the model before connecting, as fetch does: the live backend learns the profile
    // from the paired device name (the simulator sets it up front).
    backend.prepare_session().await?;
    let mut progress = StderrProgress;
    let mut announce = |message: &str| eprintln!("… {message}");
    let mut connected = backend
        .connect_pair(&resolved.account, &mut progress, &mut announce)
        .await?;
    let session = &connected.session;
    let capabilities = &session.capabilities().capabilities;
    let supported_services: Vec<Value> = capabilities
        .supported_services
        .iter()
        .map(|service| Value::String(format!("0x{service:02x}")))
        .collect();
    let account_response = session
        .account_report()
        .map_or("unknown", |report| report.response.as_str());
    let mut result = Map::new();
    result.insert(
        "device".to_owned(),
        Value::String(backend.device_name().to_owned()),
    );
    result.insert(
        "intent".to_owned(),
        Value::String(session.pairing_intent_name().to_owned()),
    );
    result.insert(
        "authenticationPath".to_owned(),
        Value::String(session.authentication_path().as_str().to_owned()),
    );
    result.insert("authenticated".to_owned(), Value::Bool(true));
    result.insert("accountSubmitted".to_owned(), Value::Bool(true));
    result.insert(
        "accountResponse".to_owned(),
        Value::String(account_response.to_owned()),
    );
    result.insert(
        "supportedServices".to_owned(),
        Value::Array(supported_services),
    );
    result.insert(
        "expandedCapabilityCount".to_owned(),
        Value::from(capabilities.expanded_capability_ids.len()),
    );
    result.insert("settingsOrTimeWritten".to_owned(), Value::Bool(false));
    // Swift always emits pair as JSON.
    emit(&result, true, || {});
    connected.session.close().await;
    Ok(())
}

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
/// Port of the `fetch` case, with the Rust runner opening one read-only session per area. The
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

    // The Swift CLI refuses a read without a verified credential (`WatchConnectionError`).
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

/// Options of one `music upload` command.
#[derive(Debug, Clone)]
pub struct MusicUploadArgs {
    /// Audio file to upload.
    pub file: PathBuf,
    /// `--title`.
    pub title: Option<String>,
    /// `--artist`.
    pub artist: Option<String>,
    /// `--confirm-upload`.
    pub confirm_upload: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `music upload`: send one audio file to the watch, traced step by step.
///
/// The upload is the watch-driven `28/02`–`28/08` sequence of `docs/data/music-upload.md`. This
/// command is the traced live run the diagnostics lane needs: it reads the `25/04` capabilities and
/// the stored tracks first, applies the same pre-upload check as the desktop
/// ([`huabridge_session::music_upload::upload_problem`]), then opens a second, upload-only session and
/// prints every progress event the watch causes.
///
/// # Errors
///
/// [`CliError::Usage`] without `--confirm-upload` or a file name; [`CliError::Failure`] when the
/// file cannot be read, the credential is missing, the capabilities cannot be read, the check
/// refuses the file or the upload fails.
pub async fn music_upload(
    backend: &mut Backend,
    args: &MusicUploadArgs,
    json: bool,
) -> Result<(), CliError> {
    if !args.confirm_upload {
        return Err(CliError::usage(
            "music upload writes to the watch's music storage; re-run with --confirm-upload",
        ));
    }
    let data = std::fs::read(&args.file).map_err(|error| {
        CliError::failure(format!(
            "the file {} could not be read: {error}",
            args.file.display()
        ))
    })?;
    let file_name = args
        .file
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            CliError::usage(format!(
                "{} has no file name the watch can store",
                args.file.display()
            ))
        })?;
    let title = args
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| file_stem(&file_name));
    let artist = args
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|artist| !artist.is_empty())
        .unwrap_or("Unknown artist")
        .to_owned();

    // Uploading needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }

    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    let capabilities = read_capabilities(backend, &resolved.account, &profile).await?;
    let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    if let Some(problem) =
        huabridge_session::music_upload::upload_problem(&file_name, size, &capabilities)
    {
        return Err(CliError::failure(problem));
    }

    eprintln!(
        "This writes to your watch: uploads {file_name} ({} KB).",
        size.saturating_add(1023) / 1024
    );
    let started = std::time::Instant::now();
    // With the account submitted on every connection a full song fits one connection for the Fit
    // 4 (`docs/data/fit4-observed.md` quirk 8). A model whose profile documents a connection limit
    // gets it as the per-connection budget; the watch still decides when the upload ends.
    let options = UploadOptions::for_profile(&profile);
    let mut first = backend
        .open_upload(&resolved.account, &profile)
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
    if let Err(error) = require_connected_write_support(
        &profile,
        first.session.reported_product_model(),
        args.experimental_ok,
    ) {
        first.session.close().await;
        return Err(error);
    }
    let mut sessions = BackendSessions {
        backend,
        account: resolved.account.clone(),
        profile: profile.clone(),
        max_connections: options.max_connections,
        current: first,
        previous: Vec::new(),
    };
    let metadata = huabridge_session::music_upload::MusicUploadMetadata {
        file_name: file_name.clone(),
        title: title.clone(),
        artist: artist.clone(),
    };
    let mut progress = |event: huabridge_session::music_upload::UploadProgress| {
        let transfer = event.transfer();
        let prefix = if event.connection > 1 {
            format!("connection {} · ", event.connection)
        } else {
            String::new()
        };
        eprintln!(
            "… {prefix}{} {} ({:.1} KB/s)",
            event.stage.as_str(),
            transfer,
            transfer.kibibytes_per_second()
        );
    };
    let outcome = huabridge_session::music_upload::upload_music(
        &mut sessions,
        &options,
        &data,
        &metadata,
        &mut progress,
    )
    .await
    .map_err(|error| CliError::failure(error.description()))?;
    sessions.session().close().await;

    let mut result = Map::new();
    result.insert("fileName".to_owned(), Value::String(outcome.file_name));
    result.insert("title".to_owned(), Value::String(outcome.title));
    result.insert("artist".to_owned(), Value::String(outcome.artist));
    result.insert("fileId".to_owned(), Value::from(outcome.file_id));
    result.insert(
        "songIndex".to_owned(),
        outcome.song_index.map_or(Value::Null, Value::from),
    );
    result.insert("bytesSent".to_owned(), Value::from(outcome.bytes_sent));
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    result.insert("connections".to_owned(), Value::from(outcome.connections));
    result.insert("restarted".to_owned(), Value::Bool(outcome.restarted));
    result.insert(
        "metadataSent".to_owned(),
        Value::Bool(outcome.metadata_sent),
    );
    result.insert(
        "watchFileName".to_owned(),
        outcome
            .watch_file_name
            .clone()
            .map_or(Value::Null, Value::String),
    );
    let transfer = huabridge_session::music_upload::TransferProgress {
        sent: outcome.bytes_sent,
        total: size,
        elapsed: outcome.elapsed,
    };
    emit(&result, json, || {
        println!("Uploaded {file_name}.");
        if outcome.metadata_sent {
            println!(
                "The watch stored \"{}\" by {}{}.",
                title,
                artist,
                outcome
                    .song_index
                    .map(|index| format!(" as track {index}"))
                    .unwrap_or_default()
            );
            if let Some(watch_name) = outcome
                .watch_file_name
                .as_deref()
                .filter(|name| *name != file_name)
            {
                println!("The watch lists the file under its own name {watch_name}.");
            }
        } else {
            println!(
                "The watch did not ask for the title and artist within {} s, so it keeps its own \
                 name for the track.",
                UPLOAD_METADATA_WAIT.as_secs()
            );
        }
        println!(
            "{} bytes in {:.1} s ({:.1} KB/s, {:.1} s wall clock).",
            outcome.bytes_sent,
            outcome.elapsed.as_secs_f64(),
            transfer.kibibytes_per_second(),
            started.elapsed().as_secs_f64()
        );
        if outcome.connections > 1 {
            println!(
                "Took {} connections; the watch ended the first and the upload resumed at the \"
                offset it reported.",
                outcome.connections
            );
        }
        if outcome.restarted {
            println!("The watch restarted the upload from zero at least once.");
        }
    });
    Ok(())
}

/// Options of one `music delete` command.
#[derive(Debug, Clone)]
pub struct MusicDeleteArgs {
    /// `--track-id`, the `25/05` tag `04` index.
    pub track_ids: Vec<u16>,
    /// `--playlist-id`, the `25/06` tag `03` id.
    pub playlist_ids: Vec<u16>,
    /// `--yes`: actually send the `25/08` operations.
    pub yes: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `music delete`: remove selected songs and playlists with `25/08`.
///
/// Without `--yes` this never connects: it echoes the ids it would send and exits. With `--yes` it
/// checks the stored credential, opens one [`huabridge_session::connect::SessionIntent::MusicManage`]
/// session through [`Backend::open_manage`] and runs
/// [`huabridge_session::music_manage::delete_music`] once. Songs travel together in operation `4` with
/// playlist `0` ("All songs"); each playlist is one operation `1`. Nothing is retried, and there is
/// no follow-up read: `fetch music` is the authoritative list after a delete.
///
/// # Errors
///
/// [`CliError::Usage`] for an empty selection or playlist `0`; [`CliError::Failure`] when the
/// account or credential is missing, the session cannot open, or the watch refuses an operation.
pub async fn music_delete(
    backend: &mut Backend,
    args: &MusicDeleteArgs,
    json: bool,
) -> Result<(), CliError> {
    let request = DeleteMusicRequest {
        track_ids: unique_ids(&args.track_ids),
        playlist_ids: unique_ids(&args.playlist_ids),
    };
    if request.is_empty() {
        return Err(CliError::usage(
            "music delete needs at least one --track-id or --playlist-id",
        ));
    }
    if request.playlist_ids.contains(&ALL_SONGS_PLAYLIST) {
        return Err(CliError::usage(
            "'All songs' is not a playlist that can be deleted",
        ));
    }

    if !args.yes {
        let mut result = Map::new();
        result.insert("ok".to_owned(), Value::Bool(false));
        result.insert("dryRun".to_owned(), Value::Bool(true));
        result.insert("trackIds".to_owned(), id_values(&request.track_ids));
        result.insert("playlistIds".to_owned(), id_values(&request.playlist_ids));
        result.insert(
            "operations".to_owned(),
            Value::Array(delete_operations(&request, None)),
        );
        emit(&result, json, || {
            println!("Dry run: the watch is not contacted.");
            println!(
                "Would delete {} track{} from All songs and {} playlist{}.",
                request.track_ids.len(),
                plural(request.track_ids.len()),
                request.playlist_ids.len(),
                plural(request.playlist_ids.len())
            );
            if !request.track_ids.is_empty() {
                println!("  track ids: {}", join_ids(&request.track_ids));
            }
            if !request.playlist_ids.is_empty() {
                println!("  playlist ids: {}", join_ids(&request.playlist_ids));
            }
            println!("Re-run with --yes to send the 25/08 operation(s).");
        });
        return Ok(());
    }

    // Deleting needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }

    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    eprintln!(
        "This writes to your watch: deletes {} track{} and {} playlist{}.",
        request.track_ids.len(),
        plural(request.track_ids.len()),
        request.playlist_ids.len(),
        plural(request.playlist_ids.len())
    );
    let mut connected = backend
        .open_manage(&resolved.account, &profile)
        .await
        .map_err(|error| {
            if error.is_unreachable() {
                CliError::failure(UNREACHABLE_DELETE_NOTE)
            } else {
                CliError::failure(error.to_string())
            }
        })?;
    if let Err(error) = require_connected_write_support(
        &profile,
        connected.session.reported_product_model(),
        args.experimental_ok,
    ) {
        connected.session.close().await;
        return Err(error);
    }
    let outcome =
        huabridge_session::music_manage::delete_music(&mut connected.session, &request).await;
    connected.session.close().await;
    let outcome = outcome.map_err(|error| CliError::failure(error.description()))?;

    let mut result = Map::new();
    result.insert("ok".to_owned(), Value::Bool(true));
    result.insert("dryRun".to_owned(), Value::Bool(false));
    result.insert(
        "deletedTrackIds".to_owned(),
        id_values(&outcome.deleted_track_ids),
    );
    result.insert(
        "deletedPlaylistIds".to_owned(),
        id_values(&outcome.deleted_playlist_ids),
    );
    result.insert(
        "operations".to_owned(),
        Value::Array(delete_operations(&request, Some(OPERATION_SUCCESS))),
    );
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    emit(&result, json, || {
        println!(
            "Deleted {} track{} and {} playlist{} from the watch.",
            outcome.deleted_track_ids.len(),
            plural(outcome.deleted_track_ids.len()),
            outcome.deleted_playlist_ids.len(),
            plural(outcome.deleted_playlist_ids.len())
        );
        if !outcome.deleted_track_ids.is_empty() {
            println!("  track ids: {}", join_ids(&outcome.deleted_track_ids));
        }
        if !outcome.deleted_playlist_ids.is_empty() {
            println!(
                "  playlist ids: {}",
                join_ids(&outcome.deleted_playlist_ids)
            );
        }
        println!("Run `fetch music` to read the watch's list again.");
    });
    Ok(())
}

/// Options of one `watchfaces activate|delete` command.
#[derive(Debug, Clone)]
pub struct WatchfaceManageArgs {
    /// File name from `fetch watchfaces`, or its display name.
    pub name: String,
    /// Operation to send.
    pub operation: WatchfaceOperation,
    /// `--confirm`: required before a delete opens a connection.
    pub confirm: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `watchfaces activate|delete`: one `27/03` operation with a list read before and after it.
///
/// A delete without `--confirm` never connects. With a confirmed delete, the command checks the
/// stored credential, opens one [`huabridge_session::connect::SessionIntent::WatchfaceManage`] session
/// through [`Backend::open_watchface_manage`] and runs
/// [`huabridge_session::watchface_manage::manage`] once. The session refuses a factory face and the
/// current face before it sends anything, and the desktop shows the same rules. Nothing is retried
/// and there is no second connection.
///
/// # Errors
///
/// [`CliError::Usage`] for an empty name or an unconfirmed delete; [`CliError::Failure`] when the
/// account or credential is missing, the session cannot open, or the watch refuses the operation.
pub async fn watchface_manage(
    backend: &mut Backend,
    args: &WatchfaceManageArgs,
    json: bool,
) -> Result<(), CliError> {
    let name = args.name.trim();
    if name.is_empty() {
        return Err(CliError::usage(
            "watchfaces needs a file name from `fetch watchfaces` or a display name",
        ));
    }
    if args.operation == WatchfaceOperation::Delete && !args.confirm {
        return Err(CliError::usage(
            "watchfaces delete removes the face from the watch; re-run with --confirm",
        ));
    }

    // The change needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }
    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    eprintln!(
        "This changes your watch: {} one face.",
        match args.operation {
            WatchfaceOperation::Activate => "activates",
            WatchfaceOperation::Delete => "deletes",
        }
    );

    let mut connected = backend
        .open_watchface_manage(&resolved.account, &profile)
        .await
        .map_err(|error| {
            if error.is_unreachable() {
                CliError::failure(UNREACHABLE_MANAGE_NOTE)
            } else {
                CliError::failure(error.to_string())
            }
        })?;
    if let Err(error) = require_connected_write_support(
        &profile,
        connected.session.reported_product_model(),
        args.experimental_ok,
    ) {
        connected.session.close().await;
        return Err(error);
    }
    let request = WatchfaceManageRequest {
        operation: args.operation,
        target: name.to_owned(),
    };
    let outcome =
        huabridge_session::watchface_manage::manage(&mut connected.session, &request).await;
    connected.session.close().await;
    let outcome = outcome.map_err(|error| CliError::failure(error.description()))?;

    let mut result = Map::new();
    result.insert("ok".to_owned(), Value::Bool(true));
    result.insert(
        "operation".to_owned(),
        Value::String(outcome.operation.name().to_owned()),
    );
    result.insert(
        "fileName".to_owned(),
        Value::String(outcome.file_name.clone()),
    );
    result.insert("acknowledged".to_owned(), Value::Bool(outcome.acknowledged));
    result.insert(
        "resultCode".to_owned(),
        outcome.result_code.map_or(Value::Null, Value::from),
    );
    result.insert(
        "activeAfter".to_owned(),
        outcome
            .active_after
            .clone()
            .map_or(Value::Null, Value::String),
    );
    result.insert(
        "faces".to_owned(),
        serde_json::to_value(&outcome.faces).map_err(|error| {
            CliError::failure(format!("the face list could not be written: {error}"))
        })?,
    );
    result.insert(
        "names".to_owned(),
        serde_json::to_value(&outcome.names).map_err(|error| {
            CliError::failure(format!("the names could not be written: {error}"))
        })?,
    );
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    emit(&result, json, || {
        match outcome.operation {
            WatchfaceOperation::Activate => println!("Activated {}.", outcome.file_name),
            WatchfaceOperation::Delete => println!("Deleted {} from the watch.", outcome.file_name),
        }
        if let Some(active) = outcome.active_after.as_deref() {
            println!("The watch now shows {active}.");
        } else {
            println!("The watch flagged no active face after the change.");
        }
        println!(
            "{} installed face{} remain.",
            outcome.faces.len(),
            if outcome.faces.len() == 1 { "" } else { "s" }
        );
        println!("Run `fetch watchfaces` to store the list.");
    });
    Ok(())
}

/// One JSON object per operation the request sends.
///
/// `result_code` is `None` for the dry run, because nothing was sent. A completed run reports the
/// watch's success code for every operation: `delete_music` only returns `Ok` after each reply
/// carried it.
fn delete_operations(request: &DeleteMusicRequest, result_code: Option<u32>) -> Vec<Value> {
    let mut operations = Vec::new();
    if !request.track_ids.is_empty() {
        let mut operation = Map::new();
        operation.insert(
            "operation".to_owned(),
            Value::String("deleteSongs".to_owned()),
        );
        operation.insert("playlistId".to_owned(), Value::from(ALL_SONGS_PLAYLIST));
        operation.insert("trackIds".to_owned(), id_values(&request.track_ids));
        if let Some(code) = result_code {
            operation.insert("resultCode".to_owned(), Value::from(code));
        }
        operations.push(Value::Object(operation));
    }
    for playlist_id in &request.playlist_ids {
        let mut operation = Map::new();
        operation.insert(
            "operation".to_owned(),
            Value::String("deletePlaylist".to_owned()),
        );
        operation.insert("playlistId".to_owned(), Value::from(*playlist_id));
        if let Some(code) = result_code {
            operation.insert("resultCode".to_owned(), Value::from(code));
        }
        operations.push(Value::Object(operation));
    }
    operations
}

/// Preserves the caller's order while dropping a repeated id, as the session does before sending.
fn unique_ids(ids: &[u16]) -> Vec<u16> {
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    unique
}

/// A JSON array of numeric ids.
fn id_values(ids: &[u16]) -> Value {
    Value::Array(ids.iter().map(|id| Value::from(*id)).collect())
}

/// `"s"` for any count other than one.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// The ids as a comma-separated list.
fn join_ids(ids: &[u16]) -> String {
    ids.iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The sessions `music upload` runs on: one fresh connection per attempt, through the same
/// [`Backend::open_upload`] path the first connection uses. A bind never happens here.
struct BackendSessions<'a> {
    backend: &'a Backend,
    account: huabridge_session::account::Account,
    profile: huabridge_devices::profile::DeviceProfile,
    /// Connection cap, for the reconnect line.
    max_connections: u32,
    /// The connection the upload is using.
    current: crate::backend::Connected,
    /// Connections the upload has closed; each one's helper process is already terminated.
    previous: Vec<crate::backend::Connected>,
}

impl UploadSessions for BackendSessions<'_> {
    fn session(&mut self) -> &mut AuthenticatedSession {
        &mut self.current.session
    }

    async fn connect(&mut self) -> Result<(), ConnectError> {
        let connection = u32::try_from(self.previous.len()).unwrap_or(u32::MAX) + 2;
        eprintln!(
            "… reconnecting for the upload: connection {connection} of {}",
            self.max_connections
        );
        let next = self
            .backend
            .open_upload(&self.account, &self.profile)
            .await?;
        let previous = std::mem::replace(&mut self.current, next);
        self.previous.push(previous);
        Ok(())
    }
}

/// Reads the `25/04` capabilities and stored tracks on a fresh read-only session.
async fn read_capabilities(
    backend: &Backend,
    account: &huabridge_session::account::Account,
    profile: &huabridge_devices::profile::DeviceProfile,
) -> Result<huabridge_session::music_upload::UploadCapabilities, CliError> {
    let mut opener = backend.opener(account.clone(), profile.clone())?;
    let mut session = opener
        .open(Area::Music)
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
    let capabilities =
        huabridge_session::music_upload::read_upload_capabilities(&mut session).await;
    session.close().await;
    check_sim_policy(&opener)?;
    capabilities.map_err(|error| {
        CliError::failure(format!(
            "the watch's music capabilities could not be read: {error}"
        ))
    })
}

/// Fails when the simulator refused a host command the intent does not allow.
fn check_sim_policy(opener: &crate::backend::CliOpener) -> Result<(), CliError> {
    let violations = opener.violations();
    if violations.is_empty() {
        return Ok(());
    }
    let commands: Vec<String> = violations
        .iter()
        .map(|(service, command)| format!("{service:02x}/{command:02x}"))
        .collect();
    Err(CliError::failure(format!(
        "the simulator refused a command the policy does not allow: {}",
        commands.join(", ")
    )))
}

/// The file name without its extension, or the whole name when it has none.
fn file_stem(name: &str) -> String {
    name.rsplit_once('.')
        .map_or_else(|| name.to_owned(), |(stem, _)| stem.to_owned())
}

/// `credentials status`.
///
/// Port of the `status` half of `CLI.runCredentials`
/// (`macos/Sources/HuaweiFitCLI/CommandLine.swift`). The Swift-only `migrate` action (Keychain
/// import) was removed with the Swift CLI; the file store is the only credential source now.
///
/// # Errors
///
/// [`CliError::Usage`] for an unknown action; [`CliError::Failure`] for a credential-file failure.
pub fn credentials(action: &str, device: Option<&str>, json: bool) -> Result<(), CliError> {
    match action {
        "status" => {
            let store = FileCredentialStore::from_environment().map_err(|error| {
                CliError::failure(format!(
                    "the credential file location is unavailable: {error}"
                ))
            })?;
            let address = device.map(normalize_address);
            let slots = store
                .present_slots(address.as_deref())
                .map_err(|error| CliError::failure(error.to_string()))?;
            let mut result = Map::new();
            result.insert(
                "path".to_owned(),
                Value::String(store.url().display().to_string()),
            );
            result.insert(
                "slots".to_owned(),
                Value::Array(slots.iter().cloned().map(Value::String).collect()),
            );
            result.insert("usesKeychain".to_owned(), Value::Bool(false));
            emit(&result, json, || {
                println!("Credential file: {}", store.url().display());
                if slots.is_empty() {
                    println!("Stored slots: none");
                } else {
                    println!("Stored slots: {}", slots.join(", "));
                }
            });
            Ok(())
        }
        other => Err(CliError::usage(format!(
            "credentials requires status, not {other}"
        ))),
    }
}

/// `account status`: the configured account id, masked.
///
/// Port of `CLI.runAccount`. A missing key is `configured: false`, exit 0; an invalid key is an
/// error, as in Swift.
///
/// # Errors
///
/// [`CliError::Failure`] when the value is present but invalid.
pub fn account_status(json: bool) -> Result<(), CliError> {
    match account_source::resolve() {
        Ok(resolved) => {
            let masked = resolved.account.masked();
            let source = resolved.source_label();
            let config_file = resolved.kind() == account_source::AccountSourceKind::ConfigFile;
            let mut result = Map::new();
            result.insert("configured".to_owned(), Value::Bool(true));
            result.insert("maskedAccountID".to_owned(), Value::String(masked.clone()));
            result.insert("source".to_owned(), Value::String(source.clone()));
            // The environment and `.env` labels already name their source, so only the new app
            // fallback adds a key; an existing `.env` keeps its byte-identical output.
            if config_file {
                result.insert(
                    "sourceKind".to_owned(),
                    Value::String(resolved.kind().as_str().to_owned()),
                );
            }
            emit(&result, json, || {
                if config_file {
                    println!("Huawei account ID: {masked} (from {source}, the app setting)");
                } else {
                    println!("Huawei account ID: {masked} (from {source})");
                }
            });
            Ok(())
        }
        Err(AccountError::NotConfigured) => {
            let mut result = Map::new();
            result.insert("configured".to_owned(), Value::Bool(false));
            emit(&result, json, || {
                println!("Huawei account ID: not configured (set HUABRIDGE_USER_ID in .env)");
            });
            Ok(())
        }
        Err(error) => Err(CliError::failure(error.to_string())),
    }
}

/// Refuses a watch write the selected model's support tier does not allow.
///
/// Reads, pairing and connecting stay available. A verified model writes as before. An
/// experimental model writes only after the caller passes `--experimental-ok`, which is the CLI's
/// one-time-per-operation acknowledgement that the watch is running Watch Fit 4 behaviour without
/// its own trace. An unverified model never writes. The desktop backend applies the same matrix
/// (`AppState::require_write_support`).
fn require_write_support(profile: &DeviceProfile, experimental_ok: bool) -> Result<(), CliError> {
    gate_write_support(
        profile.support,
        &profile.display_name,
        None,
        experimental_ok,
    )
}

/// Applies the tier matrix again with the product model the watch reported after connecting.
///
/// The Bluetooth name is only a hint. `huabridge_devices::registry::write_identity` keeps the selected tier only
/// when the watch reports the same model, lowers it when the model differs, and blocks a verified
/// name whose model could not be confirmed. This runs on the write session itself, before the
/// first write command; a failure closes that session.
fn require_connected_write_support(
    profile: &DeviceProfile,
    reported_product_model: Option<&str>,
    experimental_ok: bool,
) -> Result<(), CliError> {
    let identity = huabridge_devices::registry::write_identity(profile, reported_product_model);
    gate_write_support(
        identity.support,
        &identity.display_name,
        identity.reason.as_deref(),
        experimental_ok,
    )
}

/// The shared tier matrix for the name-selected and device-reported identity.
fn gate_write_support(
    support: Support,
    display_name: &str,
    reason: Option<&str>,
    experimental_ok: bool,
) -> Result<(), CliError> {
    match support {
        Support::Verified => Ok(()),
        Support::Experimental if experimental_ok => Ok(()),
        Support::Experimental => Err(CliError::failure(format!(
            "Experimental support: {display_name} hasn't been tested with this app; it uses Watch \
             Fit 4 behaviour. Re-run with --experimental-ok to continue."
        ))),
        Support::Unverified => Err(CliError::failure(reason.map(str::to_owned).unwrap_or_else(
            || "This model isn't verified yet; changes to the watch are disabled.".to_owned(),
        ))),
    }
}

/// Resolves the account or reports the Swift message.
fn resolve_account() -> Result<account_source::ResolvedAccount, CliError> {
    account_source::resolve().map_err(|error| CliError::failure(error.to_string()))
}

/// The `WatchConnectionError.credentialRequired` text.
fn credential_required() -> CliError {
    CliError::failure(
        "No verified credential for this account/watch. Run `pair --confirm-same-account-pair` \
         first; fetch never binds or finishes a pending bind.",
    )
}

/// Keychain-only credential check for `diagnose`, as `CLI.credentialState` does it.
fn credential_state(backend: &Backend) -> String {
    let Ok(resolved) = account_source::resolve() else {
        return "accountIDNotConfigured".to_owned();
    };
    let lifecycle = CredentialLifecycle::new(backend.store());
    let address = Some(backend.address());
    match lifecycle.verified_credential(resolved.account.id(), address) {
        Ok(Some(_)) => "verified".to_owned(),
        Ok(None) => match lifecycle.pending_credential(resolved.account.id(), address) {
            Ok(Some(_)) => "pending".to_owned(),
            Ok(None) => "none".to_owned(),
            Err(error) => format!("error: {error}"),
        },
        Err(huabridge_session::credentials::CredentialLifecycleError::AccountMismatch) => {
            "accountMismatch".to_owned()
        }
        Err(error) => format!("error: {error}"),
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

/// The device list in the Swift `json` shape.
fn device_values(devices: &[huabridge_transport::DeviceRef]) -> Vec<Value> {
    devices
        .iter()
        .map(|device| {
            let mut object = Map::new();
            object.insert(
                "name".to_owned(),
                Value::String(
                    device
                        .name
                        .clone()
                        .unwrap_or_else(|| "Unknown device".to_owned()),
                ),
            );
            object.insert("address".to_owned(), Value::String(device.address.clone()));
            object.insert("paired".to_owned(), Value::Bool(true));
            Value::Object(object)
        })
        .collect()
}

/// The watch name for output: the paired name when macOS knows it, else `Unknown device`.
async fn resolved_device_name(backend: &Backend) -> String {
    if backend.is_sim() {
        return backend.device_name().to_owned();
    }
    if let Ok(devices) = backend.paired_devices().await
        && let Some(device) = find_device(&devices, backend.address())
        && let Some(name) = &device.name
    {
        return name.clone();
    }
    "Unknown device".to_owned()
}

/// Parses `--since`/`--until`: a day offset, ISO 8601, or `YYYY-MM-DD` in the local time zone.
///
/// Port of `CLI.parseDate` (`macos/Sources/HuaweiFitCLI/CommandLine.swift`).
///
/// # Errors
///
/// [`CliError::Usage`] for an unrecognised value.
fn parse_date(value: Option<&str>, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, CliError> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.to_lowercase().ends_with('d')
        && let Ok(days) = value[..value.len() - 1].parse::<f64>()
        && days > 0.0
    {
        let millis = (days * 86_400_000.0).round() as i64;
        return Ok(Some(now - chrono::Duration::milliseconds(millis)));
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Ok(Some(parsed.with_timezone(&Utc)));
    }
    if let Ok(day) = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        && let Some(midnight) = day.and_hms_opt(0, 0, 0)
    {
        // Swift's DateFormatter uses the current time zone; fall back to UTC across a DST gap.
        let local = Local
            .from_local_datetime(&midnight)
            .earliest()
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(|| Utc.from_utc_datetime(&midnight));
        return Ok(Some(local));
    }
    Err(CliError::usage(format!(
        "Unrecognized date {value}; use YYYY-MM-DD, ISO 8601 or a day offset such as 7d"
    )))
}

/// Writes probe bytes to a new file, refusing to overwrite.
///
/// The Swift CLI writes with `.withoutOverwriting`; this keeps the same guarantee with an atomic
/// create-new open.
fn write_capture(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                CliError::failure(format!(
                    "refusing to overwrite the existing capture {}; choose a new file",
                    path.display()
                ))
            } else {
                CliError::failure(format!(
                    "the capture {} could not be created: {error}",
                    path.display()
                ))
            }
        })?;
    file.write_all(bytes).map_err(|error| {
        CliError::failure(format!(
            "the capture {} could not be written: {error}",
            path.display()
        ))
    })
}

/// Renders one JSON value for the human probe summary, like `\(parameters[key]!)`.
fn display_json(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Progress lines for `pair`, printed to stderr as the Swift closures do.
struct StderrProgress;

impl ProgressSink for StderrProgress {
    fn event(&mut self, event: ProgressEvent) {
        if let Some(line) = crate::backend::describe_progress(&event) {
            eprintln!("{line}");
        }
    }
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

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 12, 0, 0)
            .single()
            .expect("timestamp")
    }

    #[test]
    fn day_offsets_and_iso_and_calendar_dates_parse() {
        let seven = parse_date(Some("7d"), now()).expect("7d").expect("some");
        assert_eq!(seven, now() - chrono::Duration::days(7));
        let iso = parse_date(Some("2026-11-01T00:00:00Z"), now())
            .expect("iso")
            .expect("some");
        assert_eq!(iso.timestamp(), 1_793_491_200);
        let day = parse_date(Some("2026-11-01"), now())
            .expect("day")
            .expect("some");
        // Swift parses a calendar date at local midnight, so the UTC instant may be the day
        // before depending on the machine's time zone.
        assert_eq!(
            day.with_timezone(&Local).date_naive(),
            NaiveDate::from_ymd_opt(2026, 11, 1).unwrap()
        );
        assert!(parse_date(None, now()).expect("none").is_none());
        assert!(parse_date(Some(""), now()).expect("empty").is_none());
        assert!(parse_date(Some("nope"), now()).is_err());
        assert!(parse_date(Some("0d"), now()).is_err());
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

    #[test]
    fn capture_refuses_to_overwrite() {
        let root =
            std::env::temp_dir().join(format!("huabridge-fit-capture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch");
        let path = root.join("probe.bin");
        write_capture(&path, b"one").expect("first write");
        let error = write_capture(&path, b"two").expect_err("must refuse");
        assert!(error.to_string().contains("refusing to overwrite"));
        assert_eq!(std::fs::read(&path).expect("read"), b"one");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_write_gate_matrix_allows_verified_and_confirmed_experimental_only() {
        let registry = huabridge_devices::Registry::global();
        let verified = registry
            .lookup("HUAWEI WATCH FIT 4-1A2B")
            .expect("verified Fit 4");
        assert!(require_write_support(verified, false).is_ok());
        assert!(require_write_support(verified, true).is_ok());

        let experimental = registry
            .lookup("HUAWEI WATCH FIT 3-1A2B")
            .expect("experimental Fit 3");
        let error = require_write_support(experimental, false).expect_err("needs the flag");
        let text = error.to_string();
        assert!(
            text.contains("Experimental support: Huawei Watch Fit 3"),
            "{text}"
        );
        assert!(text.contains("hasn't been tested with this app"), "{text}");
        assert!(text.contains("--experimental-ok"), "{text}");
        assert!(require_write_support(experimental, true).is_ok());

        let unverified = registry
            .lookup("HONOR MAGICWATCH 2-1A2B")
            .expect("unverified MagicWatch 2");
        for flag in [false, true] {
            let error = require_write_support(unverified, flag).expect_err("blocked");
            assert!(
                error.to_string().contains("isn't verified yet"),
                "flag={flag}"
            );
        }
    }

    #[test]
    fn the_reported_model_can_only_lower_the_write_tier() {
        let fit4 = DeviceProfile::watch_fit_4();
        assert!(require_connected_write_support(&fit4, Some("SYA-B19"), false).is_ok());
        assert!(require_connected_write_support(&fit4, Some("Watch Fit 4 SIM"), false).is_ok());

        let error = require_connected_write_support(&fit4, Some("MagicWatch 2 SIM"), false)
            .expect_err("a different reported model blocks the Fit 4 write");
        assert!(error.to_string().contains("disabled"), "{error}");

        let error = require_connected_write_support(&fit4, None, false)
            .expect_err("an unconfirmed model blocks the Fit 4 write");
        assert!(
            error.to_string().contains("could not be confirmed"),
            "{error}"
        );

        let error = require_connected_write_support(&fit4, Some("Watch Fit 3 SIM"), false)
            .expect_err("a known experimental model needs its acknowledgement");
        assert!(
            error.to_string().contains("Experimental support"),
            "{error}"
        );
        assert!(require_connected_write_support(&fit4, Some("Watch Fit 3 SIM"), true).is_ok());
    }
}
