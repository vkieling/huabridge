use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value};

use huabridge_proto::codec::link;
use huabridge_proto::frame;
use huabridge_proto::policy::{Area, Intent};
use huabridge_proto::tlv::Tlv;
use huabridge_session::account as account_source;
use huabridge_session::channel::{Channel, Request};
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::fetch::SessionOpener;

use crate::backend::{Backend, HUAWEI_SERVICE_UUID, find_device, normalize_address};
use crate::output::{CliError, emit};
use crate::report::{self, SessionFacts};

use super::util::{check_sim_policy, resolve_account};

/// Name of the live transport in `doctor` output.
fn platform_label(sim: bool) -> &'static str {
    if sim {
        "simulator"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else {
        "unsupported"
    }
}

/// `doctor`: platform and controller state, no connection.
///
/// The simulator reports itself instead of a live Bluetooth controller.
///
/// # Errors
///
/// The platform spawn/diagnose failure on a live path.
pub async fn doctor(backend: &Backend, json: bool) -> Result<(), CliError> {
    let (available, power_state) = backend.controller().await?;
    let mut result = Map::new();
    result.insert(
        "platform".to_owned(),
        Value::String(platform_label(backend.is_sim()).to_owned()),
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
        println!("Platform: {}", platform_label(backend.is_sim()));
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
///
/// # Errors
///
/// The platform failure on a live path.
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
/// The helper reports no separate timeout flag, so `scanTimedOut` is
/// `false` on a successful inquiry.
///
/// # Errors
///
/// The platform failure on a live path.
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
/// The address is echoed in the JSON (Swift does) but never written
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
/// `--capture` never overwrites.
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
        "Safety: this sends one unencrypted link-parameters query only. No authentication, pairing API, reset, or sync command is used. The OS or the watch may still request Bluetooth pairing as part of opening RFCOMM; cancel that prompt if it appears."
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

/// `diagnose`: what the OS already knows plus the stored-credential state.
///
/// Like Swift, the plain result is
/// always JSON; `--json` changes nothing there.
///
/// With `--report` the command also queries SDP and, when a verified credential exists, opens
/// exactly one read-only `fetch device` session to collect the authentication path, LinkParams
/// bytes, capability map and non-identifying product versions. It never binds and writes nothing.
/// The report is human-readable by default and JSON with `--json`.
///
/// `--draft` adds [`report::draft`] to the output: a draft registry row and the pre-filled
/// `docs/devices/verification.md` §9 results template.
///
/// # Errors
///
/// The platform failure on a live path, or a simulator policy violation while reading the report.
pub async fn diagnose(
    backend: &mut Backend,
    json: bool,
    with_report: bool,
    with_draft: bool,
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
    let draft = with_draft.then(|| report::draft::build(&report));
    let mut object = report::to_json(&report);
    if let Some(draft) = &draft {
        object.insert("draft".to_owned(), report::draft::to_json(draft));
    }
    emit(&object, json, || {
        print!("{}", report::render_human(&report));
        if let Some(draft) = &draft {
            print!("{}", report::draft::render_human(draft));
        }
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

/// The device list in the documented JSON shape.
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

/// The watch name for output: the paired name when the platform knows it, else `Unknown device`.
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

/// Writes probe bytes to a new file, refusing to overwrite.
///
/// The file is created new atomically, so an existing capture is never overwritten.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_refuses_to_overwrite() {
        let root =
            std::env::temp_dir().join(format!("huabridge-cli-capture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch");
        let path = root.join("probe.bin");
        write_capture(&path, b"one").expect("first write");
        let error = write_capture(&path, b"two").expect_err("must refuse");
        assert!(error.to_string().contains("refusing to overwrite"));
        assert_eq!(std::fs::read(&path).expect("read"), b"one");
        let _ = std::fs::remove_dir_all(&root);
    }
}
