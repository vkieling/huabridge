#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end tests for every `huabridge-cli` command against the virtual Watch Fit 4.
//!
//! Nothing here touches Bluetooth: `--sim` starts an in-process simulator on a memory link. Each
//! test uses its own temp HOME, credential file and working directory, so no real account,
//! credential or sample can be read or written.

mod support;

use predicates::prelude::*;
use serde_json::json;

use huabridge_config::env::{
    HUABRIDGE_ACCOUNT_FILE, HUABRIDGE_SYNC_TIMING, HUABRIDGE_TRACE, HUABRIDGE_UPLOAD_TIMING,
    HUABRIDGE_USER_ID,
};

use support::{ACCOUNT, ADDRESS, TempHome, command, keys, only_run, read_json, stdout_json};

/// The Fit 4's advertised RFCOMM channel.
const SIM_CHANNEL: u64 = 16;

#[test]
fn doctor_reports_platform_and_controller_state() {
    let home = TempHome::new("doctor");
    let output = command(&home)
        .args(["doctor", "--sim", "default", "--json"])
        .output()
        .expect("run doctor");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "authenticationAttempted",
            "bluetoothControllerAvailable",
            "bluetoothPowerState",
            "healthDataAccessed",
            "huaweiServiceUUID",
            "platform"
        ]
    );
    assert_eq!(value["platform"], "simulator");
    assert_eq!(value["authenticationAttempted"], false);
    assert_eq!(value["healthDataAccessed"], false);
}

#[test]
fn devices_and_scan_list_the_virtual_watch() {
    let home = TempHome::new("devices");
    for subcommand in ["devices", "scan"] {
        let output = command(&home)
            .args([subcommand, "--sim", "default", "--json"])
            .output()
            .expect("run list command");
        assert!(output.status.success(), "{output:?}");
        let value = stdout_json(&output);
        let devices = value["devices"].as_array().expect("devices array");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0]["address"], ADDRESS);
        assert_eq!(devices[0]["name"], "HUAWEI WATCH FIT 4");
        assert_eq!(devices[0]["paired"], true);
        if subcommand == "scan" {
            assert_eq!(value["scanTimedOut"], false);
        }
    }
}

#[test]
fn services_returns_the_huawei_record_and_channel() {
    let home = TempHome::new("services");
    let output = command(&home)
        .args(["services", "--sim", "default", "--json"])
        .output()
        .expect("run services");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "address",
            "authenticated",
            "device",
            "found",
            "rfcommChannel",
            "serviceUUID"
        ]
    );
    assert_eq!(value["found"], true);
    assert_eq!(value["authenticated"], false);
    assert_eq!(value["rfcommChannel"], SIM_CHANNEL);
    assert_eq!(value["serviceUUID"], "82FF3820-8411-400C-B85A-55BDB32CF060");
}

#[test]
fn probe_sends_one_query_and_capture_never_overwrites() {
    let home = TempHome::new("probe");
    let output = command(&home)
        .args(["probe", "--sim", "default", "--json"])
        .output()
        .expect("run probe");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "address",
            "authenticated",
            "crcValid",
            "device",
            "healthDataSynced",
            "parameters",
            "responseBytes",
            "serviceUUID"
        ]
    );
    assert_eq!(value["device"], "HUAWEI WATCH FIT 4");
    assert_eq!(value["crcValid"], true);
    assert_eq!(value["authenticated"], false);
    assert_eq!(value["healthDataSynced"], false);
    assert_eq!(value["parameters"]["sliceSize"], 1022);
    assert_eq!(value["parameters"]["mtu"], 666);
    assert_eq!(value["parameters"]["deviceSupportType"], 4);
    assert_eq!(value["parameters"]["serverNonceLength"], 16);
    // The probe summary reports the nonce length, never the nonce itself.
    assert!(value["parameters"].get("serverNonce").is_none());

    let capture = home.path().join("probe.bin");
    command(&home)
        .args([
            "probe",
            "--sim",
            "default",
            "--capture",
            capture.to_str().expect("path"),
        ])
        .assert()
        .success();
    assert!(std::fs::metadata(&capture).expect("capture").len() > 0);

    let refused = command(&home)
        .args([
            "probe",
            "--sim",
            "default",
            "--capture",
            capture.to_str().expect("path"),
        ])
        .output()
        .expect("second capture");
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("refusing to overwrite"),
        "{refused:?}"
    );
}

#[test]
fn diagnose_reports_the_stored_credential_state() {
    let home = TempHome::new("diagnose");
    let output = command(&home)
        .args(["diagnose", "--sim", "default"])
        .output()
        .expect("run diagnose");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    for key in [
        "bluetoothAuthorization",
        "controllerPowered",
        "credentialFile",
        "credentialState",
        "deviceObject",
        "foundInPairedDevices",
        "pairedDeviceCount",
    ] {
        assert!(value.get(key).is_some(), "missing {key}: {value}");
    }
    assert_eq!(value["credentialState"], "none");
    assert_eq!(value["foundInPairedDevices"], true);

    home.seed_credential();
    let output = command(&home)
        .args(["diagnose", "--sim", "default"])
        .output()
        .expect("run diagnose with a credential");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(stdout_json(&output)["credentialState"], "verified");
}

#[test]
fn diagnose_report_is_privacy_safe_and_names_every_verification_fact() {
    let home = TempHome::new("diagnose-report");
    home.seed_credential();
    let output = command(&home)
        .args(["diagnose", "--sim", "default", "--report", "--json"])
        .output()
        .expect("run diagnose report");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "credentialState",
            "formatVersion",
            "host",
            "model",
            "sdp",
            "session"
        ]
    );
    assert_eq!(value["formatVersion"], 1);
    assert_eq!(value["model"]["id"], "watch-fit-4");
    assert_eq!(value["model"]["verified"], true);
    assert_eq!(value["model"]["support"], "verified");
    assert_eq!(value["model"]["family"], "harmonyFit");
    assert_eq!(value["model"]["quirksSource"], "observed");
    assert_eq!(
        value["model"]["quirksInheritedFrom"],
        serde_json::Value::Null
    );
    assert_eq!(value["model"]["transport"], "classic");
    assert_eq!(value["model"]["quirkCount"], 11);
    assert_eq!(value["model"]["expectedSdp"], "huawei");
    assert_eq!(value["credentialState"], "verified");
    assert_eq!(value["sdp"]["queried"], true);
    assert_eq!(value["sdp"]["huaweiRecordFound"], true);
    assert_eq!(value["sdp"]["expectedRecordFound"], true);
    assert_eq!(value["sdp"]["rfcommChannelPresent"], true);
    assert_eq!(value["host"]["bluetoothAuthorization"], "allowedAlways");
    assert_eq!(value["host"]["paired"], true);
    assert_eq!(value["session"]["status"], "ok");
    assert_eq!(value["session"]["pairingIntent"], "reconnect");
    assert_eq!(value["session"]["authenticationPath"], "hiChain");
    assert_eq!(value["session"]["linkParameters"]["deviceSupportType"], 4);
    assert_eq!(value["session"]["transactionsEncrypted"]["observed"], true);
    assert_eq!(value["session"]["transactionsEncrypted"]["expected"], true);
    assert_eq!(
        value["session"]["transactionsEncrypted"]["expectedSource"],
        "profile"
    );
    let services = value["session"]["capabilities"]["supportedServices"]
        .as_array()
        .expect("services");
    assert!(services.iter().any(|service| service == "0x01"));
    assert!(
        value["session"]["capabilities"]["commandCount"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    assert_eq!(
        value["session"]["versions"]["productModel"],
        "Watch Fit 4 SIM"
    );
    assert_eq!(
        value["session"]["versions"]["softwareVersion"],
        "SIM-1.0.0.1"
    );
    assert!(
        value["session"]["versions"].get("serialNumber").is_none(),
        "the report must not carry the serial number: {}",
        value["session"]["versions"]
    );
    let steps = value["session"]["steps"].as_array().expect("steps");
    assert!(steps.iter().all(|step| step["result"] == "ok"));

    // Nothing identifying reaches either form of the report.
    let json = String::from_utf8_lossy(&output.stdout);
    for secret in [ADDRESS, ACCOUNT, huabridge_sim::dataset::SIM_SERIAL_NUMBER] {
        assert!(!json.contains(secret), "JSON leaked {secret}: {json}");
    }
    let human = command(&home)
        .args(["diagnose", "--sim", "default", "--report"])
        .output()
        .expect("run human report");
    assert!(human.status.success(), "{human:?}");
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("HuaBridge verification report"));
    assert!(text.contains("watch-fit-4"));
    assert!(text.contains("Steps: linkParameters=ok"));
    for secret in [ADDRESS, ACCOUNT, huabridge_sim::dataset::SIM_SERIAL_NUMBER] {
        assert!(
            !text.contains(secret),
            "human report leaked {secret}: {text}"
        );
    }
}

#[test]
fn diagnose_evidence_writes_a_privacy_safe_bundle_and_optional_private_raw_files() {
    let home = TempHome::new("diagnose-evidence");
    home.seed_credential();
    let bundle = home.path().join("bundle");
    let output = command(&home)
        .args([
            "diagnose",
            "--sim",
            "default",
            "--evidence",
            bundle.to_str().expect("path"),
            "--keep-raw",
            "--json",
        ])
        .output()
        .expect("run diagnose evidence");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "account",
            "capabilities",
            "connection",
            "files",
            "formatVersion",
            "model",
            "notes",
            "since",
            "until"
        ]
    );
    assert_eq!(value["formatVersion"], 1);
    assert_eq!(value["model"], "watch-fit-4");
    assert_eq!(value["connection"]["pairingIntent"], "reconnect");
    assert_eq!(value["connection"]["transactionsEncrypted"], true);
    // Every connection submits the account; the simulator's default reply body is the observed
    // unknown, but the step itself is recorded.
    assert_eq!(value["account"]["response"], "receivedButUnclassified");
    assert!(value["account"]["reply"]["payloadLen"].is_number());
    // The stress file is the unparsed version 3584 and the sleep dictionary holds records that
    // are all outside the recent window, which is the two data gaps this run exists for.
    assert_eq!(
        value["files"]["stress"]["files"][0]["shape"]["version"],
        3584
    );
    assert!(
        value["files"]["sleep"]["dictionaryRecords"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    assert_eq!(value["files"]["sleep"]["dictionaryRecordsInWindow"], 0);
    assert_eq!(value["capabilities"]["truSleepCommand"], true);
    assert_eq!(value["capabilities"]["dictionarySleepBit"], true);

    // The shareable files are written; the raw directory is private and mode-tightened.
    let report = read_json(&bundle.join("evidence.json"));
    assert_eq!(report["formatVersion"], 1);
    let summary = std::fs::read_to_string(bundle.join("summary.txt")).expect("summary");
    assert!(
        summary.contains("HuaBridge evidence bundle"),
        "summary was: {summary:?}"
    );
    assert!(summary.contains("version=3584"), "summary was: {summary:?}");
    assert!(summary.contains("NEVER COMMIT OR SHARE"));
    let raw = bundle.join("raw");
    assert!(raw.join("PRIVATE-NEVER-COMMIT.txt").is_file());
    assert!(
        std::fs::read_dir(&raw)
            .expect("raw listing")
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "bin"))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&raw)
                .expect("raw dir")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&bundle)
                .expect("bundle dir")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let first = std::fs::read_dir(&raw)
            .expect("raw listing")
            .filter_map(Result::ok)
            .find(|entry| entry.path().extension().is_some_and(|ext| ext == "bin"))
            .expect("raw file");
        assert_eq!(
            first.metadata().expect("raw file").permissions().mode() & 0o777,
            0o600
        );
    }

    // Neither the terminal output nor any written artifact may carry the address, account id or
    // serial.
    for secret in [ADDRESS, ACCOUNT, huabridge_sim::dataset::SIM_SERIAL_NUMBER] {
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains(secret), "stdout leaked {secret}");
        let json_text = std::fs::read_to_string(bundle.join("evidence.json")).expect("report");
        assert!(!json_text.contains(secret), "evidence.json leaked {secret}");
        assert!(!summary.contains(secret), "summary leaked {secret}");
    }

    // Without --keep-raw nothing private is written.
    let redacted = home.path().join("redacted");
    command(&home)
        .args([
            "diagnose",
            "--sim",
            "default",
            "--evidence",
            redacted.to_str().expect("path"),
        ])
        .assert()
        .success();
    assert!(!redacted.join("raw").exists());
}

#[test]
fn magicwatch2_diagnose_report_shows_plaintext_transactions_and_the_verified_row() {
    let home = TempHome::new("diagnose-report-magicwatch2");
    home.seed_magicwatch2_credential();
    let output = command(&home)
        .args([
            "diagnose",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
            "--report",
            "--json",
        ])
        .output()
        .expect("run MagicWatch 2 diagnose report");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["model"]["id"], "honor-magic-watch-2");
    assert_eq!(value["model"]["verified"], true);
    assert_eq!(value["model"]["support"], "verified");
    assert_eq!(value["model"]["family"], "other");
    assert_eq!(value["model"]["quirksSource"], "observed");
    // The five flags from docs/devices/honor-magicwatch-2.md, none of the Fit 4's.
    assert_eq!(value["model"]["quirkCount"], 5);
    assert_eq!(value["model"]["transport"], "classic");
    assert_eq!(value["model"]["expectedSdp"], "huawei");
    assert_eq!(value["session"]["status"], "ok");
    assert_eq!(value["session"]["authenticationPath"], "legacy");
    assert_eq!(value["session"]["linkParameters"]["deviceSupportType"], 0);
    assert_eq!(value["session"]["linkParameters"]["authenticationMode"], 0);
    assert_eq!(value["session"]["transactionsEncrypted"]["observed"], false);
    assert_eq!(value["session"]["transactionsEncrypted"]["expected"], false);
    assert_eq!(
        value["session"]["transactionsEncrypted"]["expectedSource"],
        "profile"
    );
    let services = value["session"]["capabilities"]["supportedServices"]
        .as_array()
        .expect("services");
    // The live service map: music and watchfaces answer, while the Fit 4's `14`, `1b`, `30`,
    // `34` and `35` are absent (the P2P gate and the file services follow from that).
    for unsupported in ["0x14", "0x1b", "0x30", "0x34", "0x35"] {
        assert!(
            !services.iter().any(|service| service == unsupported),
            "{unsupported} must not be advertised: {services:?}"
        );
    }
    for supported in ["0x25", "0x27"] {
        assert!(
            services.iter().any(|service| service == supported),
            "{supported} is part of the live map: {services:?}"
        );
    }
    assert_eq!(
        value["session"]["versions"]["productModel"],
        "MagicWatch 2 SIM"
    );

    // The same model reads an area, and the tier gate no longer refuses a write.
    let fetch = command(&home)
        .args([
            "fetch",
            "device",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
            "--json",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("fetch device");
    assert!(fetch.status.success(), "{fetch:?}");
    assert_eq!(
        stdout_json(&fetch)["device"]["productInformation"]["productModel"],
        "MagicWatch 2 SIM"
    );

    let write = command(&home)
        .args([
            "watchfaces",
            "activate",
            "face-1",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
        ])
        .output()
        .expect("watchface activate");
    let text = String::from_utf8_lossy(&write.stderr);
    // The tier gate lets a verified row through; only the watch's own capability answer may
    // still stop the operation (the MagicWatch 2 advertises no watchface management).
    assert!(
        !text.contains("isn't verified yet"),
        "the verified row must pass the tier gate: {text}"
    );
}

#[test]
fn diagnose_draft_prints_a_registry_row_and_the_results_template() {
    let home = TempHome::new("diagnose-draft-magicwatch2");
    home.seed_magicwatch2_credential();
    let output = command(&home)
        .args([
            "diagnose",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
            "--report",
            "--draft",
            "--json",
        ])
        .output()
        .expect("run MagicWatch 2 draft report");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    let draft = &value["draft"];
    let row = draft["registryRow"].as_str().expect("registry row");
    // Classic transport plus the Huawei SDP record select the Huawei coordinator family. The link
    // reply omits the support type, so the draft cannot claim an auth hint from it.
    assert!(row.contains("CoordinatorFamily::HuaweiBr"), "{row}");
    assert!(row.contains("transport=classic, sdp=huawei"), "{row}");
    assert!(row.contains("AuthHint::Unknown"), "{row}");
    // The observed plaintext envelope makes the row a PLAINTEXT_TRANSACTION_MODELS entry.
    assert!(row.contains("transactions_encrypted: false"), "{row}");
    assert!(row.contains("PLAINTEXT_TRANSACTION_MODELS"), "{row}");
    // A draft never claims a verified tier.
    assert!(row.contains("Support::Unverified"), "{row}");

    let template = draft["resultsTemplate"].as_str().expect("results template");
    assert!(
        template.contains("### Model verification: Honor MagicWatch 2"),
        "{template}"
    );
    assert!(template.contains("support=verified"), "{template}");
    assert!(
        template.contains("transport=classic, SDP=huawei"),
        "{template}"
    );
    assert!(
        template.contains("Encryption: observed=false"),
        "{template}"
    );
    assert!(template.contains("| capabilities |"), "{template}");

    let assert_no_identifiers = |text: &str| {
        for secret in [ADDRESS, ACCOUNT, huabridge_sim::dataset::SIM_SERIAL_NUMBER] {
            assert!(!text.contains(secret), "the draft leaked {secret}: {text}");
        }
        for token in
            text.split(|character: char| !character.is_ascii_hexdigit() && character != ':')
        {
            assert!(
                !(token.len() == 17 && token.matches(':').count() == 5),
                "the draft leaked a Bluetooth address: {token}"
            );
        }
    };
    assert_no_identifiers(&String::from_utf8_lossy(&output.stdout));

    // The human form appends both artifacts to the report.
    let human = command(&home)
        .args([
            "diagnose",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
            "--report",
            "--draft",
        ])
        .output()
        .expect("run human draft report");
    assert!(human.status.success(), "{human:?}");
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("HuaBridge verification report"), "{text}");
    assert!(text.contains("Draft registry row"), "{text}");
    assert!(text.contains("CoordinatorFamily::HuaweiBr"), "{text}");
    assert!(text.contains("### Model verification:"), "{text}");
    assert_no_identifiers(&text);
}

#[test]
fn every_fit_family_model_is_selectable_and_keeps_the_fit4_session() {
    let home = TempHome::new("diagnose-report-fit-family");
    home.seed_credential();
    for (model, expected_id) in [
        ("fit3", "huawei-watch-fit-3"),
        ("fit4pro", "huawei-watch-fit-4-pro"),
        ("fit5", "huawei-watch-fit-5"),
        ("fit5pro", "huawei-watch-fit-5-pro"),
    ] {
        let output = command(&home)
            .args([
                "diagnose",
                "--sim",
                "default",
                "--sim-model",
                model,
                "--report",
                "--json",
            ])
            .output()
            .expect("run Fit family diagnose report");
        assert!(output.status.success(), "{model}: {output:?}");
        let value = stdout_json(&output);
        assert_eq!(value["model"]["id"], expected_id, "{model}");
        // Experimental until verified on hardware; the quirk source records the borrowing.
        assert_eq!(value["model"]["verified"], false, "{model}");
        assert_eq!(value["model"]["support"], "experimental", "{model}");
        assert_eq!(value["model"]["family"], "harmonyFit", "{model}");
        assert_eq!(value["model"]["quirksSource"], "inherited", "{model}");
        assert_eq!(
            value["model"]["quirksInheritedFrom"], "watch-fit-4",
            "{model}"
        );
        // The experimental Fit rows carry the inherited Fit 4 set; device reads are sealed because
        // `transactions_encrypted` is true, which is also what makes the simulator (like the real
        // watch) answer them instead of returning 0x000186AA.
        assert_eq!(value["model"]["quirkCount"], 11, "{model}");
        assert_eq!(value["model"]["transport"], "classic", "{model}");
        assert_eq!(value["session"]["status"], "ok", "{model}");
        assert_eq!(value["session"]["authenticationPath"], "hiChain", "{model}");
        assert_eq!(
            value["session"]["linkParameters"]["deviceSupportType"], 4,
            "{model}"
        );
        assert_eq!(
            value["session"]["linkParameters"]["authenticationMode"], 4,
            "{model}"
        );
        assert_eq!(
            value["session"]["transactionsEncrypted"]["observed"], true,
            "{model}"
        );
        assert_eq!(
            value["session"]["transactionsEncrypted"]["expected"], true,
            "{model}"
        );
    }

    // Every Fit row keeps `transactions_encrypted: true`, so a plain `fetch device`
    // (01/07 and 01/08) is sealed and must succeed against each simulator variant that refuses
    // plaintext reads.
    for (model, product_model) in [
        ("fit3", "Watch Fit 3 SIM"),
        ("fit4pro", "Watch Fit 4 Pro SIM"),
        ("fit5", "Watch Fit 5 SIM"),
        ("fit5pro", "Watch Fit 5 Pro SIM"),
    ] {
        let out = home.samples().join(model);
        let fetch = command(&home)
            .args([
                "fetch",
                "device",
                "--sim",
                "default",
                "--sim-model",
                model,
                "--json",
                "--out",
                out.to_str().expect("sample path"),
            ])
            .output()
            .expect("fetch device through the Fit family simulator");
        assert!(fetch.status.success(), "{model}: {fetch:?}");
        let value = stdout_json(&fetch);
        assert_eq!(
            value["device"]["productInformation"]["productModel"], product_model,
            "{model}"
        );
    }

    // The registry-id spelling is accepted as an alias for the compact simulator name.
    let alias = command(&home)
        .args([
            "fetch",
            "capabilities",
            "--sim",
            "default",
            "--sim-model",
            "watch-fit-3",
        ])
        .output()
        .expect("run fetch capabilities through the alias");
    assert!(alias.status.success(), "{alias:?}");
    let stdout = String::from_utf8_lossy(&alias.stdout);
    assert!(
        stdout.contains("capabilities:")
            && stdout.contains("services=27")
            && stdout.contains("expandedCapabilityCount=8"),
        "the Fit 3 alias still reads the Fit 4 capability map: {stdout}"
    );
}

#[test]
fn diagnose_report_without_a_credential_says_why_the_session_was_skipped() {
    let home = TempHome::new("diagnose-report-no-credential");
    let output = command(&home)
        .args(["diagnose", "--sim", "default", "--report", "--json"])
        .output()
        .expect("run diagnose report");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["credentialState"], "none");
    assert_eq!(value["session"]["status"], "skipped");
    assert_eq!(value["session"]["reason"], "noVerifiedCredential");
    assert!(
        value["session"]["steps"]
            .as_array()
            .is_some_and(Vec::is_empty)
    );
    // The radio-free facts still answer.
    assert_eq!(value["model"]["id"], "watch-fit-4");
    assert_eq!(value["sdp"]["huaweiRecordFound"], true);
    assert_eq!(value["sdp"]["rfcommChannelPresent"], true);
}

#[test]
fn pair_refuses_without_the_confirmation_flag_before_connecting() {
    let home = TempHome::new("pair-refused");
    let output = command(&home)
        .args(["pair", "--sim", "first-bind"])
        .output()
        .expect("run pair");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("re-run with --confirm-same-account-pair"),
        "{stderr}"
    );
    // Nothing was written: no credential, no client identity.
    assert!(!home.credentials_path().exists());
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn pair_first_bind_reports_the_swift_keys_and_stores_the_credential() {
    let home = TempHome::new("pair-bind");
    let output = command(&home)
        .args(["pair", "--sim", "first-bind", "--confirm-same-account-pair"])
        .output()
        .expect("run pair");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "accountResponse",
            "accountSubmitted",
            "authenticated",
            "authenticationPath",
            "device",
            "expandedCapabilityCount",
            "intent",
            "settingsOrTimeWritten",
            "supportedServices"
        ]
    );
    assert_eq!(value["intent"], "firstBind");
    assert_eq!(value["authenticationPath"], "hiChain");
    assert_eq!(value["authenticated"], true);
    assert_eq!(value["accountSubmitted"], true);
    assert_eq!(value["accountResponse"], "receivedButUnclassified");
    assert_eq!(value["settingsOrTimeWritten"], false);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Accept the pairing confirmation on the watch"),
        "{stderr}"
    );
    assert!(
        stderr.contains("DECLINE any reset/restore prompt"),
        "{stderr}"
    );
    assert!(stderr.contains("nothing else is retried"), "{stderr}");
    // The account is masked everywhere; the watch credential is never printed.
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains(ACCOUNT));

    let status = command(&home)
        .args(["credentials", "status", "--device", ADDRESS, "--json"])
        .output()
        .expect("run credentials status");
    assert!(status.status.success(), "{status:?}");
    let slots = stdout_json(&status)["slots"].clone();
    assert!(
        slots
            .as_array()
            .expect("slots")
            .iter()
            .any(|slot| slot == "persistent-auth-credential"),
        "{slots}"
    );
}

#[test]
fn a_first_bind_credential_reconnects_on_the_following_read() {
    let home = TempHome::new("pair-then-fetch");
    let pair = command(&home)
        .args(["pair", "--sim", "first-bind", "--confirm-same-account-pair"])
        .output()
        .expect("run pair");
    assert!(pair.status.success(), "{pair:?}");

    let output = command(&home)
        .args(["fetch", "capabilities", "--sim", "default", "--json"])
        .output()
        .expect("run fetch");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    let services = value["capabilities"]["services"]
        .as_array()
        .expect("capability services");
    assert!(!services.is_empty(), "{value}");
}

#[test]
fn magicwatch2_pair_skips_the_account_and_uses_the_legacy_path() {
    let home = TempHome::new("pair-magicwatch2");
    let output = command(&home)
        .args([
            "pair",
            "--sim",
            "default",
            "--sim-model",
            "magicwatch2",
            "--confirm-same-account-pair",
        ])
        .output()
        .expect("run pair");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["intent"], "firstBind");
    assert_eq!(value["authenticationPath"], "legacy");
    // The watch advertises neither account command, so nothing was sent and nothing pretends a
    // refusal came back.
    assert_eq!(value["accountSubmitted"], false);
    assert_eq!(value["accountResponse"], "notAdvertised");
    assert_eq!(value["authenticated"], true);
    // The legacy pair set the clock once; that is the one approved time write.
    assert_eq!(value["settingsOrTimeWritten"], true);
    assert!(!String::from_utf8_lossy(&output.stderr).contains(ACCOUNT));
}

#[test]
fn pair_reconnects_with_a_stored_credential() {
    let home = TempHome::new("pair-reconnect");
    home.seed_credential();
    let output = command(&home)
        .args(["pair", "--sim", "default", "--confirm-same-account-pair"])
        .output()
        .expect("run pair");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["intent"], "reconnect");
    assert_eq!(value["authenticated"], true);
    assert_eq!(value["accountResponse"], "receivedButUnclassified");
}

#[test]
fn pair_backs_up_and_recovers_from_a_stale_verified_credential() {
    let home = TempHome::new("pair-stale");
    home.seed_stale_credential();
    let original =
        huabridge_store::credential_file::FileCredentialStore::new(home.credentials_path())
            .load_entries()
            .expect("stale credential file");
    let output = command(&home)
        .args(["pair", "--sim", "default", "--confirm-same-account-pair"])
        .output()
        .expect("run pair");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["intent"], "firstBind");
    assert_eq!(value["authenticated"], true);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no longer accepts the stored pairing"),
        "{stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");

    let backups: Vec<std::path::PathBuf> = std::fs::read_dir(home.path())
        .expect("temp home")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("credentials.stale-"))
        })
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    // The first attempt saves a client identity before it fails, so the backup is the file as it
    // stood at recovery time: every originally seeded entry must still be there, byte-for-byte.
    let backup = huabridge_store::credential_file::FileCredentialStore::new(&backups[0])
        .load_entries()
        .expect("backup entries");
    for (key, value) in &original {
        assert_eq!(backup.get(key), Some(value), "{key} changed in the backup");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&backups[0])
            .expect("backup metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "{}", backups[0].display());
    }

    let status = command(&home)
        .args(["credentials", "status", "--device", ADDRESS, "--json"])
        .output()
        .expect("run credentials status");
    assert!(status.status.success(), "{status:?}");
    let slots = stdout_json(&status)["slots"].clone();
    let slots = slots.as_array().expect("slots");
    assert!(
        slots
            .iter()
            .any(|slot| slot == "persistent-auth-credential"),
        "{slots:?}"
    );
    assert!(
        !slots.iter().any(|slot| slot == "pending-auth-credential"),
        "{slots:?}"
    );
}

#[test]
fn pair_stops_on_a_bad_peer_proof_without_storing_a_credential() {
    let home = TempHome::new("pair-bad-proof");
    let output = command(&home)
        .args(["pair", "--sim", "bad-proof", "--confirm-same-account-pair"])
        .output()
        .expect("run pair");
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8_lossy(&output.stdout);
    assert!(
        message.contains("\"error\"") || String::from_utf8_lossy(&output.stderr).contains("Error:"),
        "{output:?}"
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains(ACCOUNT));

    // A failed bind may leave the pending token and the client identity behind (an interrupted
    // bind must be resumable), but only a verified proof may promote it.
    let status = command(&home)
        .args(["credentials", "status", "--device", ADDRESS, "--json"])
        .output()
        .expect("run credentials status");
    assert!(status.status.success(), "{status:?}");
    let slots = stdout_json(&status)["slots"].clone();
    assert!(
        !slots
            .as_array()
            .expect("slots")
            .iter()
            .any(|slot| slot == "persistent-auth-credential"),
        "a bad proof must not store a verified credential: {slots}"
    );
}

#[test]
fn a_dashed_lower_case_address_reaches_the_same_credential() {
    let home = TempHome::new("address-normalization");
    home.seed_credential();
    let status = command(&home)
        .args([
            "credentials",
            "status",
            "--device",
            "aa-bb-cc-dd-ee-ff",
            "--json",
        ])
        .output()
        .expect("run credentials status");
    assert!(status.status.success(), "{status:?}");
    let slots = stdout_json(&status)["slots"].clone();
    assert!(
        slots
            .as_array()
            .expect("slots")
            .iter()
            .any(|slot| slot == "persistent-auth-credential"),
        "{slots}"
    );

    let services = command(&home)
        .args([
            "services",
            "--sim",
            "default",
            "--device",
            "aa-bb-cc-dd-ee-ff",
            "--json",
        ])
        .output()
        .expect("run services");
    assert!(services.status.success(), "{services:?}");
    assert_eq!(stdout_json(&services)["address"], ADDRESS);
}

#[test]
fn fetch_without_a_credential_refuses_before_writing_samples() {
    let home = TempHome::new("fetch-no-credential");
    let output = command(&home)
        .args([
            "fetch",
            "activity",
            "--sim",
            "default",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("No verified credential for this account/watch"),
        "{stderr}"
    );
    assert!(stderr.contains("fetch never binds"), "{stderr}");
    assert!(!home.samples().exists());
}

#[test]
fn fetch_exits_nonzero_when_the_watch_forgot_the_pairing() {
    // Live 2026-11-23: the watch refused the first op-2 step with `errorCode` -1. The report is
    // written, but a script must see the failure, not exit 0 with an area error printed.
    let home = TempHome::new("fetch-forgotten-step1");
    home.seed_credential();
    let output = command(&home)
        .args([
            "fetch",
            "capabilities",
            "--sim",
            "forgotten-step1",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("1 of 1 areas failed"), "{stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Huawei Health on your phone reconnected"),
        "{stdout}"
    );
    assert!(
        stdout.contains("huabridge-cli pair --confirm-same-account-pair"),
        "{stdout}"
    );

    let run = only_run(&home.samples());
    let capabilities = read_json(&run.join("capabilities.json"));
    assert!(
        capabilities["error"]
            .as_str()
            .is_some_and(|text| text.contains("no longer accepts this computer's stored pairing")),
        "{capabilities}"
    );
}

#[test]
fn fetch_activity_writes_the_sample_layout_and_a_value_free_summary() {
    let home = TempHome::new("fetch-activity");
    home.seed_credential();
    let output = command(&home)
        .args([
            "fetch",
            "activity",
            "--sim",
            "default",
            "--since",
            "30d",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Stored samples in"), "{stdout}");
    assert!(stdout.contains("  activity: "), "{stdout}");
    assert!(stdout.contains("recordCount="), "{stdout}");
    // The summary carries counts and flags, never a value: no serial, name or health sample.
    assert!(!stdout.contains("SIM0000000001"), "{stdout}");
    assert!(!stdout.contains("SIM Fit 4"), "{stdout}");

    let run = only_run(&home.samples());
    assert!(run.join("activity.json").is_file());
    assert!(run.join("meta.json").is_file());
    let meta = read_json(&run.join("meta.json"));
    assert_eq!(
        keys(&meta),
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
    assert_eq!(meta["connectionsPerArea"], true);
    assert_eq!(meta["device"], "HUAWEI WATCH FIT 4");
    // No address, account id or key in meta.json.
    let text = std::fs::read_to_string(run.join("meta.json")).expect("meta");
    assert!(!text.contains(ADDRESS), "{text}");
    assert!(!text.contains(ACCOUNT), "{text}");
    assert!(!text.contains("5a5a"), "{text}");
}

#[test]
fn fetch_files_stores_the_raw_downloads_below_raw() {
    let home = TempHome::new("fetch-files");
    home.seed_credential();
    let output = command(&home)
        .args([
            "fetch",
            "files",
            "--sim",
            "default",
            "--since",
            "30d",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch files");
    assert!(output.status.success(), "{output:?}");
    let run = only_run(&home.samples());
    let raw = run.join("raw");
    for name in ["sequence_data.bin", "rrisqi_data.bin"] {
        let path = raw.join(name);
        let metadata =
            std::fs::metadata(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(metadata.len() > 0, "{name} is empty");
    }
    let files = read_json(&run.join("files.json"));
    assert_eq!(
        files["sleep"]["source"],
        "sequence_data (dictionary 700013)"
    );
    assert!(files["ecg"].get("skipped").is_some());
}

#[test]
fn sync_timing_is_opt_in_and_visible_without_the_wire_trace() {
    let timed_home = TempHome::new("sync-timing-on");
    timed_home.seed_credential();
    let timed = command(&timed_home)
        .env(HUABRIDGE_SYNC_TIMING, "1")
        .env_remove(HUABRIDGE_TRACE)
        .env_remove(HUABRIDGE_UPLOAD_TIMING)
        .args([
            "fetch",
            "files",
            "--sim",
            "default",
            "--since",
            "30d",
            "--out",
            timed_home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch with sync timing");
    assert!(timed.status.success(), "{timed:?}");
    let stderr = String::from_utf8_lossy(&timed.stderr);
    assert!(
        stderr.contains("sync timing area=files"),
        "missing per-area timing: {stderr}"
    );
    assert!(
        stderr.contains("sync timing file area=files subread=sleep"),
        "missing Files sub-read timing: {stderr}"
    );
    assert!(
        stderr.contains("sync timing run wall_ms="),
        "missing run timing: {stderr}"
    );
    // Timing-only must not install the wire trace or the provider trace.
    assert!(
        !stderr.contains("huawei frame"),
        "sync timing must not print per-frame trace: {stderr}"
    );
    assert!(
        !stderr.contains("connect stage"),
        "sync timing must not print the connect trace: {stderr}"
    );
    assert!(
        !stderr.contains("upload timing "),
        "sync timing must not enable upload timing: {stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");

    // The same command without the switch stays quiet.
    let plain_home = TempHome::new("sync-timing-off");
    plain_home.seed_credential();
    let plain = command(&plain_home)
        .env_remove(HUABRIDGE_SYNC_TIMING)
        .env_remove(HUABRIDGE_TRACE)
        .env_remove(HUABRIDGE_UPLOAD_TIMING)
        .args([
            "fetch",
            "files",
            "--sim",
            "default",
            "--since",
            "30d",
            "--out",
            plain_home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch without sync timing");
    assert!(plain.status.success(), "{plain:?}");
    let plain_stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(
        !plain_stderr.contains("sync timing "),
        "sync timing must be opt-in: {plain_stderr}"
    );
    assert!(
        !plain_stderr.contains("huawei frame"),
        "a normal run stays quiet: {plain_stderr}"
    );
}

#[test]
fn sync_timing_and_the_wire_trace_can_be_combined() {
    let home = TempHome::new("sync-timing-trace");
    home.seed_credential();
    let output = command(&home)
        .env(HUABRIDGE_SYNC_TIMING, "1")
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "fetch",
            "files",
            "--sim",
            "default",
            "--since",
            "30d",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch with sync timing and trace");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("sync timing area=files"),
        "the added switch must keep the timing line: {stderr}"
    );
    assert!(
        stderr.contains("huawei frame"),
        "sync timing must not disable the wire trace: {stderr}"
    );
    assert!(
        stderr.contains("payload_len"),
        "the wire trace keeps its fields: {stderr}"
    );
    assert!(
        !stderr.contains("upload timing "),
        "the sync switch does not turn on upload timing: {stderr}"
    );
}

#[test]
fn sim_files_serves_one_runs_raw_files_instead_of_the_generated_ones() {
    let home = TempHome::new("sim-files");
    home.seed_credential();

    // One local run's layout: meta.json plus raw/. The bytes are synthetic.
    let run = home.path().join("replay-run");
    std::fs::create_dir_all(run.join("raw")).expect("replay raw");
    std::fs::write(
        run.join("meta.json"),
        serde_json::to_vec(&json!({
            "since": "2026-11-01T00:00:00Z",
            "until": "2026-11-22T00:00:00Z",
        }))
        .expect("meta"),
    )
    .expect("write replay meta");
    let planted: Vec<u8> = (0..64_u8).collect();
    std::fs::write(run.join("raw/rrisqi_data.bin"), &planted).expect("planted file");

    let output = command(&home)
        .args([
            "fetch",
            "files",
            "--sim",
            "default",
            "--sim-files",
            run.to_str().expect("path"),
            "--since",
            "2026-11-01",
            "--until",
            "2026-11-22",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run fetch with replay");
    assert!(output.status.success(), "{output:?}");
    let stored = only_run(&home.samples()).join("raw/rrisqi_data.bin");
    assert_eq!(std::fs::read(stored).expect("stored raw"), planted);
}

#[test]
fn account_status_masks_the_configured_id() {
    let home = TempHome::new("account");
    let output = command(&home)
        .args(["account", "status", "--json"])
        .output()
        .expect("run account status");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["configured"], true);
    assert_eq!(value["source"], "environment");
    let masked = value["maskedAccountID"].as_str().expect("masked");
    assert!(masked.ends_with("7890"), "{masked}");
    assert!(!stdout_text(&output).contains(ACCOUNT));
}

#[test]
fn account_status_reports_a_missing_value_without_failing() {
    let home = TempHome::new("account-missing");
    let output = command(&home)
        .env_remove(HUABRIDGE_USER_ID)
        .env_remove(HUABRIDGE_ACCOUNT_FILE)
        .args(["account", "status", "--json"])
        .output()
        .expect("run account status");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(stdout_json(&output)["configured"], false);
}

/// The masked form the CLI prints: the last four digits stay visible.
fn masked_account(id: &str) -> String {
    let visible = if id.len() > 4 { 4 } else { 0 };
    format!(
        "{}{}",
        "•".repeat(id.len() - visible),
        &id[id.len() - visible..]
    )
}

/// Asserts the CLI printed `expected` as an absolute path.
///
/// Compared after canonicalizing both sides: the CLI builds the path from `current_dir`, which may
/// resolve symlinks (macOS `/var`) or keep Windows 8.3 short names (`RUNNER~1`) differently from
/// the test's own temp path.
fn assert_printed_path(printed: &str, expected: &std::path::Path) {
    let printed = std::path::Path::new(printed);
    assert!(printed.is_absolute(), "not absolute: {}", printed.display());
    assert_eq!(
        std::fs::canonicalize(printed).expect("printed path exists"),
        std::fs::canonicalize(expected).expect("expected path exists")
    );
}

#[test]
fn account_status_with_an_existing_dotenv_is_byte_identical() {
    let home = TempHome::new("account-dotenv");
    let env_file = home.path().join(".env");
    std::fs::write(&env_file, format!("{HUABRIDGE_USER_ID}={ACCOUNT}\n")).expect("write .env");
    // A config file is present but must not win in the CLI: `HUABRIDGE_USER_ID` and `.env` keep
    // their historical precedence, and the app setting is only the last fallback.
    let config = home.path().join(".config").join("huabridge");
    std::fs::create_dir_all(&config).expect("config dir");
    std::fs::write(
        config.join("account.json"),
        "{\"userId\":\"9876543210987\"}",
    )
    .expect("write config");

    let output = command(&home)
        .env_remove(HUABRIDGE_USER_ID)
        .env_remove(HUABRIDGE_ACCOUNT_FILE)
        .args(["account", "status"])
        .output()
        .expect("run account status");
    assert!(output.status.success(), "{output:?}");
    let text = stdout_text(&output);
    let prefix = format!("Huawei account ID: {} (from ", masked_account(ACCOUNT));
    let printed = text
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix(")\n"))
        .unwrap_or_else(|| panic!("unexpected output: {text:?}"));
    assert_printed_path(printed, &env_file);

    let json = command(&home)
        .env_remove(HUABRIDGE_USER_ID)
        .env_remove(HUABRIDGE_ACCOUNT_FILE)
        .args(["account", "status", "--json"])
        .output()
        .expect("run account status json");
    let value = stdout_json(&json);
    assert_eq!(
        keys(&value),
        vec!["configured", "maskedAccountID", "source"]
    );
    assert_printed_path(value["source"].as_str().expect("source"), &env_file);
}

#[test]
fn account_status_falls_back_to_the_app_setting_and_names_it() {
    let home = TempHome::new("account-file");
    let config = home.path().join(".config").join("huabridge");
    std::fs::create_dir_all(&config).expect("config dir");
    std::fs::write(
        config.join("account.json"),
        "{\"userId\":\"1234567890123\"}",
    )
    .expect("write config");

    let output = command(&home)
        .env_remove(HUABRIDGE_USER_ID)
        .env_remove(HUABRIDGE_ACCOUNT_FILE)
        .args(["account", "status", "--json"])
        .output()
        .expect("run account status");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["configured"], true);
    assert_eq!(value["sourceKind"], "configFile");
    assert_eq!(
        value["source"],
        config.join("account.json").display().to_string()
    );
    let masked = value["maskedAccountID"].as_str().expect("masked");
    assert_eq!(masked, masked_account("1234567890123"));
    assert!(!stdout_text(&output).contains("1234567890123"));
}

#[test]
fn unknown_area_and_reversed_window_are_usage_errors() {
    let home = TempHome::new("usage");
    home.seed_credential();
    let unknown = command(&home)
        .args(["fetch", "steps", "--sim", "default"])
        .output()
        .expect("unknown area");
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("fetch requires an area"),
        "{unknown:?}"
    );

    let reversed = command(&home)
        .args([
            "fetch",
            "activity",
            "--sim",
            "default",
            "--since",
            "2026-11-22",
            "--until",
            "2026-11-01",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("reversed window");
    assert_eq!(reversed.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&reversed.stderr).contains("--since must be before --until"),
        "{reversed:?}"
    );
    assert!(!home.samples().exists());
}

#[test]
fn every_command_runs_offline_with_sim() {
    let home = TempHome::new("all-commands");
    home.seed_credential();
    let samples = home.samples();
    let runs: Vec<Vec<String>> = vec![
        vec!["doctor".into(), "--sim".into(), "default".into()],
        vec!["devices".into(), "--sim".into(), "default".into()],
        vec!["scan".into(), "--sim".into(), "default".into()],
        vec!["services".into(), "--sim".into(), "default".into()],
        vec!["probe".into(), "--sim".into(), "default".into()],
        vec!["diagnose".into(), "--sim".into(), "default".into()],
        vec!["account".into(), "status".into()],
        vec!["credentials".into(), "status".into()],
        vec![
            "fetch".into(),
            "capabilities".into(),
            "--sim".into(),
            "default".into(),
            "--out".into(),
            samples.to_str().expect("path").into(),
        ],
    ];
    for arguments in runs {
        command(&home)
            .args(&arguments)
            .assert()
            .success()
            .code(predicate::eq(0));
    }
}

#[test]
fn music_upload_refuses_without_the_confirmation_flag() {
    let home = TempHome::new("music-refused");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    std::fs::write(&file, b"ID3fake").expect("fixture");

    let output = command(&home)
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--sim",
            "default",
        ])
        .output()
        .expect("run music upload");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("writes to the watch's music storage"),
        "{stderr}"
    );
    assert!(stderr.contains("re-run with --confirm-upload"), "{stderr}");
    // A refused upload prints no announcement and never opens a session.
    assert!(!stderr.contains("This writes to your watch"), "{stderr}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn music_delete_without_yes_lists_the_ids_and_never_connects() {
    // No credential is seeded: a session would fail before printing this result.
    let home = TempHome::new("music-delete-dry-run");
    let output = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "music",
            "delete",
            "--track-id",
            "7",
            "--track-id",
            "9",
            "--playlist-id",
            "3",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music delete dry run");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec!["dryRun", "ok", "operations", "playlistIds", "trackIds"]
    );
    assert_eq!(value["dryRun"], true);
    assert_eq!(value["ok"], false);
    assert_eq!(value["trackIds"], json!([7, 9]));
    assert_eq!(value["playlistIds"], json!([3]));
    assert_eq!(value["operations"][0]["operation"], "deleteSongs");
    assert_eq!(value["operations"][0]["playlistId"], 0);
    assert_eq!(value["operations"][0]["trackIds"], json!([7, 9]));
    assert_eq!(value["operations"][1]["operation"], "deletePlaylist");
    assert_eq!(value["operations"][1]["playlistId"], 3);
    assert!(
        value["operations"][0].get("resultCode").is_none(),
        "nothing was sent, so there is no result code: {value}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("huawei frame"),
        "dry run connected: {stderr}"
    );
    assert!(
        !stderr.contains("This writes to your watch"),
        "dry run announced a write: {stderr}"
    );
}

#[test]
fn music_delete_reports_a_dead_link_with_the_huawei_health_guidance() {
    let home = TempHome::new("music-delete-unreachable");
    home.seed_credential();
    let output = command(&home)
        .args([
            "music",
            "delete",
            "--playlist-id",
            "1",
            "--yes",
            "--sim",
            "phone-busy",
            "--json",
        ])
        .output()
        .expect("run music delete on a dead link");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let value = stdout_json(&output);
    let message = value["error"].as_str().expect("error string");
    assert!(
        message.contains("did not answer the Bluetooth connection"),
        "{message}"
    );
    assert!(message.contains("Huawei Health"), "{message}");
    assert!(message.contains("Nothing was deleted"), "{message}");
    assert!(message.contains("no automatic retry"), "{message}");
    assert!(
        !message.contains("transport timed out"),
        "the raw transport failure is replaced: {message}"
    );
}

#[test]
fn music_delete_sends_the_playlist_operation_to_the_virtual_watch() {
    let home = TempHome::new("music-delete");
    home.seed_credential();
    let output = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "music",
            "delete",
            "--playlist-id",
            "1",
            "--yes",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music delete");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "deletedPlaylistIds",
            "deletedTrackIds",
            "dryRun",
            "elapsedMs",
            "ok",
            "operations"
        ]
    );
    assert_eq!(value["ok"], true);
    assert_eq!(value["dryRun"], false);
    assert_eq!(value["deletedTrackIds"], json!([]));
    assert_eq!(value["deletedPlaylistIds"], json!([1]));
    assert_eq!(value["operations"][0]["operation"], "deletePlaylist");
    assert_eq!(value["operations"][0]["playlistId"], 1);
    assert_eq!(value["operations"][0]["resultCode"], 100_000);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("This writes to your watch: deletes 0 tracks and 1 playlist."),
        "{stderr}"
    );
    // The trace shows the decrypted 25/08 command and reply, not only the sealed envelope.
    assert!(
        stderr
            .lines()
            .any(|line| { line.contains("service=37 command=8") && line.contains("tags=[1, 2]") }),
        "the inner request is missing: {stderr}"
    );
    assert!(
        stderr.lines().any(|line| {
            line.contains("service=37 command=8") && line.contains("tags=[127, 1, 2]")
        }),
        "the inner reply is missing: {stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
}

#[test]
fn music_upload_sends_a_track_to_the_virtual_watch() {
    let home = TempHome::new("music-upload");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    let bytes: Vec<u8> = (0..4_096_u32).map(|index| (index % 251) as u8).collect();
    std::fs::write(&file, &bytes).expect("fixture");

    let output = command(&home)
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--title",
            "Glass Harbour",
            "--artist",
            "Neon Ferry",
            "--confirm-upload",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music upload");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        keys(&value),
        vec![
            "artist",
            "bytesSent",
            "connections",
            "elapsedMs",
            "fileId",
            "fileName",
            "metadataSent",
            "restarted",
            "songIndex",
            "title",
            "watchFileName"
        ]
    );
    assert_eq!(value["connections"], 1);
    assert_eq!(value["restarted"], false);
    assert_eq!(value["fileName"], "glass_harbour.mp3");
    assert_eq!(value["title"], "Glass Harbour");
    assert_eq!(value["artist"], "Neon Ferry");
    assert_eq!(value["bytesSent"], 4_096);
    assert_eq!(value["songIndex"], 1);
    assert_eq!(
        value["metadataSent"], true,
        "the watch asked for the title and artist after the completion"
    );
    assert_eq!(
        value["watchFileName"], "3f6c1f9e-0000-4000-8000-000000000001.mp3",
        "the simulated watch reports the UUID name it stored the file under"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("This writes to your watch: uploads glass_harbour.mp3 (4 KB)."),
        "{stderr}"
    );
    // Progress lines carry the step, the bytes and a rate.
    assert!(stderr.contains("… announced 0 of 4,096 bytes"), "{stderr}");
    assert!(
        stderr.contains("… transferring 4,096 of 4,096 bytes"),
        "{stderr}"
    );
    assert!(stderr.contains("KB/s"), "{stderr}");
    assert!(
        stderr.contains("… complete 4,096 of 4,096 bytes"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("Warning:"),
        "a 4 KB file is well inside one connection: {stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
}

#[test]
fn music_upload_completes_with_pushes_around_the_capability_read() {
    let home = TempHome::new("music-pushes");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    let bytes: Vec<u8> = (0..4_096_u32).map(|index| (index % 251) as u8).collect();
    std::fs::write(&file, &bytes).expect("fixture");
    let path = file.to_str().expect("path");

    let plain = command(&home)
        .args([
            "music",
            "upload",
            path,
            "--title",
            "Glass Harbour",
            "--artist",
            "Neon Ferry",
            "--confirm-upload",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music upload");
    assert!(plain.status.success(), "{plain:?}");

    // The live 2026-11-29 shape: an unrelated `34/01` and a DataSync `37/02` arrive while the
    // pre-upload `25/04`/`25/05` reads run on the upload connection.
    let pushed = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "music",
            "upload",
            path,
            "--title",
            "Glass Harbour",
            "--artist",
            "Neon Ferry",
            "--confirm-upload",
            "--sim",
            "default",
            "--sim-push",
            "34/01",
            "--sim-push",
            "37/02",
            "--json",
        ])
        .output()
        .expect("run music upload with injected pushes");
    assert!(pushed.status.success(), "{pushed:?}");

    let plain_value = stdout_json(&plain);
    let pushed_value = stdout_json(&pushed);
    for field in [
        "artist",
        "bytesSent",
        "connections",
        "fileId",
        "fileName",
        "metadataSent",
        "restarted",
        "songIndex",
        "title",
        "watchFileName",
    ] {
        assert_eq!(
            pushed_value[field], plain_value[field],
            "the pushes must not change {field}"
        );
    }
    assert_eq!(pushed_value["bytesSent"], 4_096);
    assert_eq!(pushed_value["connections"], 1);

    // The pushes really travelled sealed to the host and were skipped, not answered.
    let stderr = String::from_utf8_lossy(&pushed.stderr);
    for push in [
        "direction=recv service=52 command=1",
        "direction=recv service=55 command=2",
    ] {
        assert!(
            stderr.contains(push),
            "the injected push was not traced: {push}\n{stderr}"
        );
    }
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
}

#[test]
fn music_upload_does_not_warn_about_a_large_file() {
    let home = TempHome::new("music-large");
    home.seed_credential();
    let file = home.path().join("long_track.mp3");
    // 860 KB: the live file's size class, uploaded completely in one connection on 2026-11-23.
    let bytes: Vec<u8> = (0..860_u32 * 1024)
        .map(|index| (index % 251) as u8)
        .collect();
    std::fs::write(&file, &bytes).expect("fixture");

    let output = command(&home)
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music upload");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("Warning:"),
        "there is no one-connection size warning any more: {stderr}"
    );
    assert!(!stderr.contains("450 KB"), "{stderr}");
    assert!(
        stderr.contains("This writes to your watch"),
        "the upload still announces itself: {stderr}"
    );
    let value = stdout_json(&output);
    assert_eq!(value["bytesSent"], 860 * 1024);
    assert_eq!(value["connections"], 1);
}

#[test]
fn music_upload_refuses_a_format_the_watch_does_not_accept() {
    let home = TempHome::new("music-format");
    home.seed_credential();
    let file = home.path().join("glass_harbour.ogg");
    std::fs::write(&file, b"OggS").expect("fixture");

    let output = command(&home)
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
        ])
        .output()
        .expect("run music upload");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("This watch does not accept ogg files"),
        "{stderr}"
    );
    assert!(stderr.contains("mp3"), "{stderr}");
    assert!(!stderr.contains("This writes to your watch"), "{stderr}");
}

#[test]
fn music_upload_prints_a_bounded_timing_summary_when_opted_in() {
    let home = TempHome::new("music-timing");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    std::fs::write(&file, [0x49_u8, 0x44, 0x33, 0x04].repeat(1_024)).expect("fixture");

    let output = command(&home)
        .env(HUABRIDGE_UPLOAD_TIMING, "1")
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music upload with timing");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(
        value["bytesSent"], 4_096,
        "timing must not change the bytes"
    );
    assert_eq!(value["connections"], 1, "timing must not add a connection");
    assert_eq!(value["metadataSent"], true);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let summary = stderr
        .lines()
        .find(|line| line.contains("upload timing "))
        .unwrap_or_else(|| panic!("no upload timing summary in:\n{stderr}"));

    for field in [
        "conn=1",
        "outcome=complete",
        "data_ms=",
        "rounds=1",
        "frames=",
        "bytes=4096",
        "rate_kib_s=",
        "chunk_send_total_ms=",
        "chunk_send_max_ms=",
        "gap_total_ms=",
        "gap_max_ms=",
        "gaps=",
        "final_wait_ms=",
        "local_residual_ms=",
        "unit_size=",
        "req_bytes_min=",
        "req_bytes_max=",
        "writes=",
        "metadata_ms=",
        "metadata_wait_budget_ms=",
        "metadata_waited_ms=",
    ] {
        assert!(summary.contains(field), "missing {field}: {summary}");
    }
    // Privacy: durations, counts and sizes only; no name, account or address.
    assert!(!summary.contains("glass_harbour"), "{summary}");
    assert!(!summary.contains(ACCOUNT), "{summary}");
    assert!(!summary.contains(ADDRESS), "{summary}");
    // Timing-only must not install the per-frame wire trace that would perturb the IPC cost.
    assert!(
        !stderr.contains("huawei frame"),
        "timing-only must not print per-frame trace: {stderr}"
    );
    assert!(!stderr.contains("account step"), "{stderr}");
    assert!(!stderr.contains("connect stage"), "{stderr}");
    // The simulator transport does not report helper write samples; no all-write line is expected.
    assert!(
        !stderr.contains("helper_samples="),
        "no helper metrics means no all-write summary: {stderr}"
    );
    // The summary is gated: the same upload without the switch has no such line.
    let plain = command(&home)
        .env_remove(HUABRIDGE_UPLOAD_TIMING)
        .env_remove(HUABRIDGE_TRACE)
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
        ])
        .output()
        .expect("run music upload without timing");
    assert!(plain.status.success(), "{plain:?}");
    let plain_stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(
        !plain_stderr.contains("upload timing "),
        "timing must be opt-in: {plain_stderr}"
    );
    assert!(
        !plain_stderr.contains("huawei frame"),
        "a normal run stays quiet: {plain_stderr}"
    );
}

/// The pre-upload check reads `25/04`/`25/05` on the upload connection, so a successful upload
/// opens exactly one link: one link-parameters exchange, not a read connection plus the upload.
#[test]
fn music_upload_reads_capabilities_on_the_upload_connection() {
    let home = TempHome::new("music-one-connection");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    std::fs::write(&file, [0x49_u8, 0x44, 0x33, 0x04].repeat(1_024)).expect("fixture");

    let output = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
            "--json",
        ])
        .output()
        .expect("run music upload with trace");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);
    assert_eq!(value["connections"], 1);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // One authentication handshake means one connection; the old path opened a second one for the
    // capability read. `01/01` is sent once per link (service 1, command 1).
    let handshakes = stderr
        .lines()
        .filter(|line| {
            line.contains("huawei frame")
                && line.contains("direction=send")
                && line.contains("service=1 command=1")
        })
        .count();
    assert_eq!(handshakes, 1, "one connection, not two: {stderr}");

    // The capability read went out before the first `28/02`, on that same connection.
    let position = |needle: &str| {
        stderr
            .lines()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle} in:\n{stderr}"))
    };
    let info = position("service=37 command=4");
    let announce = position("service=40 command=2");
    assert!(info < announce, "25/04 must precede 28/02: {stderr}");
    // The default virtual library is empty, so its capability read sends no track page; when one
    // is sent (`frameCount > 0`) it also precedes the announcement.
    if let Some(tracks) = stderr
        .lines()
        .position(|line| line.contains("service=37 command=5"))
    {
        assert!(tracks < announce, "25/05 must precede 28/02: {stderr}");
    }
    // The playlist read is not part of an upload.
    assert!(
        !stderr.contains("service=37 command=6"),
        "an upload never sends 25/06: {stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
}

#[test]
fn music_upload_traces_every_frame_without_identifiers() {
    let home = TempHome::new("music-trace");
    home.seed_credential();
    let file = home.path().join("glass_harbour.mp3");
    std::fs::write(&file, [0x49_u8, 0x44, 0x33, 0x04].repeat(512)).expect("fixture");

    let output = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "music",
            "upload",
            file.to_str().expect("path"),
            "--confirm-upload",
            "--sim",
            "default",
        ])
        .output()
        .expect("run music upload with trace");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("huawei frame"), "{stderr}");
    // The upload's own messages are traced: the watch's chunk request and the host's chunk.
    assert!(stderr.contains("command=5"), "{stderr}");
    assert!(stderr.contains("command=6"), "{stderr}");
    assert!(stderr.contains("service=40"), "{stderr}");
    assert!(
        !stderr.contains("upload timing "),
        "the wire trace alone must not turn on the timing summary: {stderr}"
    );
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
}

#[test]
fn the_trace_prints_without_identifiers() {
    let home = TempHome::new("trace");
    home.seed_credential();
    let output = command(&home)
        .env(HUABRIDGE_TRACE, "1")
        .args([
            "fetch",
            "capabilities",
            "--sim",
            "default",
            "--out",
            home.samples().to_str().expect("path"),
        ])
        .output()
        .expect("run with trace");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("huawei frame"), "{stderr}");
    assert!(stderr.contains("payload_len"), "{stderr}");
    assert!(!stderr.contains(ACCOUNT), "{stderr}");
    assert!(!stderr.contains(ADDRESS), "{stderr}");
    assert!(!stderr.contains("5a5a5a"), "{stderr}");
}

/// Whole stdout as text, for privacy assertions.
fn stdout_text(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}
