//! `diagnose --report`: the privacy-safe verification summary.
//!
//! The report is the paste-able artifact of the promotion runbook
//! (`docs/devices/verification.md`). It intentionally copies values out of typed fields instead
//! of dumping the helper's diagnosis map or a session's product information, so no Bluetooth
//! address, account id, serial number, key, nonce or health value can reach stdout by accident.
//! Free text that does come from an error is passed through [`redact_text`].
//!
//! The session part is collected by `commands::diagnose` from one read-only `fetch device`
//! session: capability discovery (`01/02`, `01/03`, `01/37`), `01/07` product information and the
//! `1a/05` account submission. It never binds or writes anything. Without a verified credential
//! the report says why the session was skipped and still prints the radio-free facts.
//!
//! [`draft`] turns the same redacted fields into a draft registry row and a pre-filled results
//! template (`--draft`).

pub mod draft;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use huabridge_devices::profile::{AuthHint, DeviceProfile, TransportKind};
use huabridge_devices::registry::{Registry, UNKNOWN_ID};
use huabridge_devices::{ModelFamily, QuirksSource, Support};
use huabridge_proto::codec::device::ProductInformation;
use huabridge_session::connect::AuthenticatedSession;

use crate::output::CliError;

/// Version of the report shape. Bump it when a field is renamed or removed.
pub const FORMAT_VERSION: u32 = 1;

/// The connect stages in the order the session runs them.
const CONNECT_STAGES: [&str; 6] = [
    "linkParameters",
    "deviceStatus",
    "negotiation",
    "authenticating",
    "capabilities",
    "accountSubmitted",
];

/// The whole report.
#[derive(Debug, Clone)]
pub struct VerificationReport {
    /// Shape version of this document.
    pub format_version: u32,
    /// Registry facts about the selected model.
    pub model: ModelReport,
    /// What the SDP query (or its failure) showed.
    pub sdp: SdpReport,
    /// Radio-free host state from the helper's `diagnose` map.
    pub host: HostReport,
    /// The stored-credential state `diagnose` already reports.
    pub credential_state: String,
    /// The one read-only session, or why it did not run.
    pub session: SessionReport,
}

/// Registry facts, never the observed Bluetooth name (which can carry a serial suffix).
#[derive(Debug, Clone)]
pub struct ModelReport {
    /// Registry id, or `unknown` when the name did not match a row.
    pub id: String,
    /// Registry display name; absent for an unknown model.
    pub display_name: Option<String>,
    /// Whether real hardware confirmed this row.
    pub verified: bool,
    /// `verified`, `experimental` or `unverified`.
    pub support: &'static str,
    /// `harmonyFit` or `other`; `other` for an unknown model.
    pub family: &'static str,
    /// `observed`, `inherited` or `none` (an unknown model).
    pub quirks_source: &'static str,
    /// The model id the quirks were borrowed from, when inherited.
    pub quirks_inherited_from: Option<String>,
    /// `classic` or `le`; absent for an unknown model.
    pub transport: Option<&'static str>,
    /// The registry's authentication hint; absent for an unknown model.
    pub auth_hint: Option<&'static str>,
    /// Number of documented quirk flags enabled on the row.
    pub quirk_count: Option<usize>,
    /// SDP service the model's support class registers.
    pub expected_sdp: &'static str,
}

/// The SDP answer.
#[derive(Debug, Clone)]
pub struct SdpReport {
    /// False only when the query never ran (for example a helper spawn failure).
    pub queried: bool,
    /// A Huawei `82FF3820-…` record was present.
    pub huawei_record_found: bool,
    /// An Honor `C9770A18-…` record was present.
    pub honor_record_found: bool,
    /// The record the registry expects was present.
    pub expected_record_found: bool,
    /// The expected record (or any record for an unknown model) has an RFCOMM channel.
    pub rfcomm_channel_present: bool,
    /// The redacted query failure, when it failed.
    pub error: Option<String>,
}

/// Radio-free host state, copied from a whitelist of helper keys.
#[derive(Debug, Clone)]
pub struct HostReport {
    /// The OS privacy grant (TCC on macOS; `notApplicable` on Linux).
    pub bluetooth_authorization: Option<String>,
    /// IOBluetooth's view: the watch is paired.
    pub paired: Option<bool>,
    /// IOBluetooth's view: the watch is connected.
    pub connected: Option<bool>,
    /// The cached SDP records contain a Huawei record.
    pub cached_huawei_record: Option<bool>,
    /// The cached Huawei record carries an RFCOMM channel.
    pub cached_rfcomm_channel_present: Option<bool>,
}

/// The session part.
#[derive(Debug, Clone)]
pub struct SessionReport {
    /// `ok`, `failed` or `skipped`.
    pub status: &'static str,
    /// Why a skipped session did not run.
    pub reason: Option<String>,
    /// The redacted connect error when the session failed.
    pub detail: Option<String>,
    /// `firstBind`, `resumeBind` or `reconnect`.
    pub pairing_intent: Option<String>,
    /// `legacy`, `hiChainLite` or `hiChain`.
    pub authentication_path: Option<String>,
    /// The link-parameters and negotiation bytes.
    pub link_parameters: Option<LinkParametersReport>,
    /// Encryption: what was observed and what the profile expects.
    pub transactions_encrypted: EncryptedReport,
    /// Capability discovery.
    pub capabilities: Option<CapabilityReport>,
    /// Product information, reduced to non-identifying version strings.
    pub versions: Option<ProductVersions>,
    /// Stage-by-stage result codes.
    pub steps: Vec<StepReport>,
    /// The `1a/05` reply classification.
    pub account_response: Option<String>,
}

/// The four bytes that select the authentication path.
#[derive(Debug, Clone)]
pub struct LinkParametersReport {
    /// LinkParams tag `07`: the device support type.
    pub device_support_type: u8,
    /// LinkParams tag `09`: the authentication version.
    pub authentication_version: u8,
    /// The `01/33` auth-mode byte (`0x00`, `0x02` or `0x04`).
    pub authentication_mode: u8,
}

/// Whether the transaction envelope was encrypted, observed and expected.
#[derive(Debug, Clone)]
pub struct EncryptedReport {
    /// Whether the session's post-auth traffic used the transaction envelope.
    ///
    /// False is a valid observation on a plaintext model such as the Honor MagicWatch 2.
    pub observed: Option<bool>,
    /// The negotiated encryption method (`aesCbc`, `aesGcm`), not the effective cipher.
    pub negotiated_method: Option<&'static str>,
    /// The registry row's `transactions_encrypted`.
    pub expected: Option<bool>,
    /// Where [`Self::expected`] came from.
    pub expected_source: &'static str,
}

/// The capability map, in protocol ids only.
#[derive(Debug, Clone)]
pub struct CapabilityReport {
    /// Number of advertised services.
    pub service_count: usize,
    /// Advertised service ids as `0xNN`.
    pub supported_services: Vec<String>,
    /// Number of advertised commands over every service.
    pub command_count: usize,
    /// Commands per service, keyed by `0xNN`.
    pub commands: BTreeMap<String, Vec<String>>,
    /// Bits set in the `01/37` bitfield.
    pub expanded_capability_count: usize,
}

/// Non-identifying product strings.
#[derive(Debug, Clone, Default)]
pub struct ProductVersions {
    /// `01/07` tag `03`: hardware revision.
    pub hardware_version: Option<String>,
    /// `01/07` tag `07`: firmware version.
    pub software_version: Option<String>,
    /// `01/07` tag `0a`: product model.
    pub product_model: Option<String>,
}

/// One stage result.
#[derive(Debug, Clone)]
pub struct StepReport {
    /// Stage name, matching [`CONNECT_STAGES`] or `productInformation`.
    pub step: String,
    /// `ok`, `failed`, `notStarted` or `skipped`.
    pub result: &'static str,
    /// The redacted failure text, when the stage failed.
    pub detail: Option<String>,
}

/// What one `services` query found.
#[derive(Debug, Clone, Default)]
pub struct SdpFacts {
    /// The query ran.
    pub queried: bool,
    /// A Huawei record was present.
    pub huawei_record_found: bool,
    /// An Honor record was present.
    pub honor_record_found: bool,
    /// The matching record carried an RFCOMM channel.
    pub rfcomm_channel_present: bool,
    /// The redacted failure, when the query failed.
    pub error: Option<String>,
}

/// The session outcome handed to [`build`].
#[derive(Debug, Clone)]
pub enum SessionFacts {
    /// No session was opened.
    Skipped {
        /// A short machine-readable reason.
        reason: &'static str,
    },
    /// The session failed before it was usable.
    Failed {
        /// The stage that failed.
        stage: String,
        /// The redacted error.
        detail: String,
    },
    /// The session opened and was read.
    Connected(ConnectedFacts),
}

/// The fields collected from an open session.
#[derive(Debug, Clone)]
pub struct ConnectedFacts {
    /// The pairing intent the credential state selected.
    pub pairing_intent: String,
    /// The negotiated authentication path.
    pub authentication_path: String,
    /// LinkParams device support type.
    pub support_type: u8,
    /// LinkParams authentication version.
    pub authentication_version: u8,
    /// The `01/33` auth-mode byte.
    pub authentication_mode: u8,
    /// The negotiated encryption method.
    pub encryption_method: u8,
    /// Advertised services.
    pub supported_services: Vec<u8>,
    /// Advertised commands per service.
    pub commands: BTreeMap<u8, Vec<u8>>,
    /// Set `01/37` bits.
    pub expanded_capability_count: usize,
    /// Non-identifying product strings, when `01/07` answered.
    pub versions: Option<ProductVersions>,
    /// The redacted `01/07` failure.
    pub product_information_error: Option<String>,
    /// The `1a/05` reply classification.
    pub account_response: Option<String>,
    /// Whether the channel sealed post-auth payloads (`transactions_encrypted`).
    pub transactions_encrypted: bool,
}

/// The SDP service the registry expects for a model, or `unknown`.
#[must_use]
pub fn expected_sdp(profile: Option<&DeviceProfile>) -> &'static str {
    profile.map_or("unknown", |profile| {
        Registry::global()
            .entries()
            .iter()
            .find(|entry| entry.profile.id == profile.id)
            .map_or("unknown", |entry| match entry.sdp {
                huabridge_devices::registry::SdpService::Huawei => "huawei",
                huabridge_devices::registry::SdpService::Honor => "honor",
                huabridge_devices::registry::SdpService::None => "none",
            })
    })
}

/// Builds the report from already-collected facts.
#[must_use]
pub fn build(
    model: Option<&DeviceProfile>,
    diagnosis: &Map<String, Value>,
    sdp: SdpFacts,
    credential_state: String,
    session: SessionFacts,
) -> VerificationReport {
    let entry = model.and_then(|profile| {
        Registry::global()
            .entries()
            .iter()
            .find(|entry| entry.profile.id == profile.id)
    });
    let expected_sdp = expected_sdp(model);
    let expected_record_found = match expected_sdp {
        "huawei" => sdp.huawei_record_found,
        "honor" => sdp.honor_record_found,
        "none" => false,
        _ => sdp.huawei_record_found || sdp.honor_record_found,
    };
    // `DeviceProfile::transactions_encrypted` carries each registry row's
    // `HuaweiCoordinator.isTransactionCrypted()`; the registry row above is only the reason the
    // expectation exists at all.
    let expected_encryption =
        entry.and_then(|_| model.map(|profile| profile.transactions_encrypted));

    VerificationReport {
        format_version: FORMAT_VERSION,
        model: model_report(model, expected_sdp),
        sdp: SdpReport {
            queried: sdp.queried,
            huawei_record_found: sdp.huawei_record_found,
            honor_record_found: sdp.honor_record_found,
            expected_record_found,
            rfcomm_channel_present: sdp.rfcomm_channel_present,
            error: sdp.error.as_deref().map(redact_text),
        },
        host: host_report(diagnosis),
        credential_state: redact_text(&credential_state),
        session: session_report(&session, expected_encryption),
    }
}

fn model_report(model: Option<&DeviceProfile>, expected_sdp: &'static str) -> ModelReport {
    let Some(profile) = model else {
        return ModelReport {
            id: UNKNOWN_ID.to_owned(),
            display_name: None,
            verified: false,
            support: Support::Unverified.as_str(),
            family: ModelFamily::Other.as_str(),
            quirks_source: "none",
            quirks_inherited_from: None,
            transport: None,
            auth_hint: None,
            quirk_count: None,
            expected_sdp,
        };
    };
    ModelReport {
        id: profile.id.clone(),
        display_name: Some(profile.display_name.clone()),
        verified: profile.verified(),
        support: profile.support.as_str(),
        family: profile.family.as_str(),
        quirks_source: profile.quirks_source.as_str(),
        quirks_inherited_from: match &profile.quirks_source {
            QuirksSource::Observed => None,
            QuirksSource::InheritedFrom(id) => Some(id.clone()),
        },
        transport: Some(match profile.transport {
            TransportKind::Classic => "classic",
            TransportKind::Le => "le",
        }),
        auth_hint: Some(match profile.auth_hint {
            AuthHint::Unknown => "unknown",
            AuthHint::Legacy => "legacy",
            AuthHint::HiChainLite => "hiChainLite",
            AuthHint::HiChainClassic => "hiChainClassic",
        }),
        quirk_count: Some(profile.quirks.enabled_count()),
        expected_sdp,
    }
}

fn host_report(diagnosis: &Map<String, Value>) -> HostReport {
    HostReport {
        bluetooth_authorization: safe_word(diagnosis, "bluetoothAuthorization"),
        paired: bool_field(diagnosis, "isPaired")
            .or_else(|| bool_field(diagnosis, "foundInPairedDevices")),
        connected: bool_field(diagnosis, "isConnected"),
        cached_huawei_record: bool_field(diagnosis, "cachedHuaweiRecord"),
        cached_rfcomm_channel_present: diagnosis
            .get("cachedHuaweiRFCOMMChannel")
            .and_then(Value::as_u64)
            .map(|_| true),
    }
}

fn session_report(session: &SessionFacts, expected_encryption: Option<bool>) -> SessionReport {
    let mut report = SessionReport {
        status: "skipped",
        reason: None,
        detail: None,
        pairing_intent: None,
        authentication_path: None,
        link_parameters: None,
        transactions_encrypted: EncryptedReport {
            observed: None,
            negotiated_method: None,
            expected: expected_encryption,
            expected_source: if expected_encryption.is_some() {
                "profile"
            } else {
                "none"
            },
        },
        capabilities: None,
        versions: None,
        steps: Vec::new(),
        account_response: None,
    };
    match session {
        SessionFacts::Skipped { reason } => {
            report.reason = Some((*reason).to_owned());
        }
        SessionFacts::Failed { stage, detail } => {
            report.status = "failed";
            report.detail = Some(redact_text(detail));
            report.steps = failed_steps(stage, detail);
        }
        SessionFacts::Connected(facts) => {
            report.status = "ok";
            report.pairing_intent = Some(facts.pairing_intent.clone());
            report.authentication_path = Some(facts.authentication_path.clone());
            report.link_parameters = Some(LinkParametersReport {
                device_support_type: facts.support_type,
                authentication_version: facts.authentication_version,
                authentication_mode: facts.authentication_mode,
            });
            report.transactions_encrypted.observed = Some(facts.transactions_encrypted);
            report.transactions_encrypted.negotiated_method =
                Some(encryption_method(facts.encryption_method));
            let services = facts
                .supported_services
                .iter()
                .map(|service| format!("0x{service:02x}"))
                .collect::<Vec<_>>();
            let command_count = facts.commands.values().map(Vec::len).sum();
            let commands: BTreeMap<String, Vec<String>> = facts
                .commands
                .iter()
                .map(|(service, commands)| {
                    (
                        format!("0x{service:02x}"),
                        commands
                            .iter()
                            .map(|command| format!("0x{command:02x}"))
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            report.capabilities = Some(CapabilityReport {
                service_count: services.len(),
                supported_services: services,
                command_count,
                commands,
                expanded_capability_count: facts.expanded_capability_count,
            });
            report.versions = facts.versions.clone();
            report.account_response = facts.account_response.clone();
            report.steps = connected_steps(facts.product_information_error.as_deref());
        }
    }
    report
}

fn connected_steps(product_error: Option<&str>) -> Vec<StepReport> {
    let mut steps = CONNECT_STAGES
        .iter()
        .map(|stage| StepReport {
            step: (*stage).to_owned(),
            result: "ok",
            detail: None,
        })
        .collect::<Vec<_>>();
    steps.push(StepReport {
        step: "productInformation".to_owned(),
        result: if product_error.is_some() {
            "failed"
        } else {
            "ok"
        },
        detail: product_error.map(redact_text),
    });
    steps
}

fn failed_steps(stage: &str, detail: &str) -> Vec<StepReport> {
    let failed_at = CONNECT_STAGES
        .iter()
        .position(|candidate| *candidate == stage);
    let mut steps = Vec::with_capacity(CONNECT_STAGES.len() + 1);
    for (index, candidate) in CONNECT_STAGES.iter().enumerate() {
        let result = match failed_at {
            Some(failed_at) if index == failed_at => "failed",
            Some(failed_at) if index > failed_at => "notStarted",
            Some(_) => "ok",
            None => "notStarted",
        };
        steps.push(StepReport {
            step: (*candidate).to_owned(),
            result,
            detail: (Some(index) == failed_at).then(|| redact_text(detail)),
        });
    }
    if failed_at.is_none() {
        steps.push(StepReport {
            step: redact_text(stage),
            result: "failed",
            detail: Some(redact_text(detail)),
        });
    }
    steps
}

fn encryption_method(method: u8) -> &'static str {
    match method {
        0x00 => "aesCbc",
        _ => "aesGcm",
    }
}

/// Reads the session fields and the non-identifying product information.
///
/// `01/07` is the only extra command: it is a device read the `fetch device` intent allows, and a
/// failure is recorded rather than failing the whole report.
pub async fn connected_facts(session: &mut AuthenticatedSession) -> ConnectedFacts {
    let capabilities = session.capabilities().capabilities.clone();
    let (versions, product_information_error) =
        match huabridge_session::areas::device::product_information(session).await {
            Ok(info) => (Some(ProductVersions::from_information(&info)), None),
            Err(error) => (None, Some(error.to_string())),
        };
    ConnectedFacts {
        pairing_intent: session.pairing_intent_name().to_owned(),
        authentication_path: session.authentication_path().as_str().to_owned(),
        support_type: session.support_type(),
        authentication_version: session.authentication_version(),
        authentication_mode: session.authentication_mode(),
        encryption_method: session.encryption_method(),
        supported_services: capabilities.supported_services.into_iter().collect(),
        commands: capabilities
            .supported_commands_by_service
            .into_iter()
            .map(|(service, commands)| (service, commands.into_iter().collect()))
            .collect(),
        expanded_capability_count: capabilities.expanded_capability_ids.len(),
        versions,
        product_information_error,
        account_response: session
            .account_report()
            .map(|report| report.response.as_str().to_owned()),
        transactions_encrypted: session.channel().transactions_encrypted(),
    }
}

impl ProductVersions {
    /// Keeps only the version fields that cannot identify the watch.
    ///
    /// The serial (`01/07` tag `09`) and the device name (tag `11`) are identifiers and are never
    /// copied. A version string is dropped when it contains the serial or looks like one.
    #[must_use]
    pub fn from_information(info: &ProductInformation) -> Self {
        let serial = info.serial_number.as_deref();
        Self {
            hardware_version: non_identifying(info.hardware_version.as_deref(), serial),
            software_version: non_identifying(info.software_version.as_deref(), serial),
            product_model: non_identifying(info.product_model.as_deref(), serial),
        }
    }
}

fn non_identifying(value: Option<&str>, serial: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() || value.len() > 64 {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if let Some(serial) = serial.map(str::trim).filter(|serial| serial.len() >= 4)
        && (lower == serial.to_ascii_lowercase() || lower.contains(&serial.to_ascii_lowercase()))
    {
        return None;
    }
    if looks_like_serial(value) {
        return None;
    }
    Some(value.to_owned())
}

/// True for a string with a run that looks like a serial: 12+ mixed letters/digits or 10+ digits.
fn looks_like_serial(value: &str) -> bool {
    let mut digits = 0_usize;
    let mut letters = 0_usize;
    let mut digits_only = 0_usize;
    for character in value.chars().chain(std::iter::once(' ')) {
        if character.is_ascii_digit() {
            digits += 1;
            digits_only += 1;
            continue;
        }
        if character.is_ascii_alphabetic() {
            letters += 1;
            digits_only = 0;
            continue;
        }
        if (letters > 0 && digits > 0 && digits + letters >= 12) || digits_only >= 10 {
            return true;
        }
        digits = 0;
        letters = 0;
        digits_only = 0;
    }
    false
}

/// Removes values that must never be pasted from free text: MAC addresses, long hex runs and
/// long digit runs (account ids, serials).
#[must_use]
pub fn redact_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut token = String::new();
    for character in text.chars() {
        if character.is_ascii_hexdigit() || character == ':' || character == '-' {
            token.push(character);
            continue;
        }
        push_redacted(&mut output, &token);
        token.clear();
        output.push(character);
    }
    push_redacted(&mut output, &token);
    output
}

fn push_redacted(output: &mut String, token: &str) {
    if token.is_empty() {
        return;
    }
    let compact: String = token.chars().filter(char::is_ascii_hexdigit).collect();
    if compact.len() >= 16 {
        output.push_str("<redacted>");
        return;
    }
    let digits = token.chars().filter(char::is_ascii_digit).count();
    let separators = token.chars().filter(|c| *c == ':' || *c == '-').count();
    if digits == token.len() && digits >= 10 {
        output.push_str("<redacted>");
        return;
    }
    if separators == 5 && token.len() == 17 && compact.len() == 12 {
        output.push_str("FF:FF:FF:xx:xx:xx");
        return;
    }
    output.push_str(token);
}

/// The report as a JSON object.
///
/// Built explicitly instead of deriving `Serialize`: `serde` is not a direct dependency of this
/// crate (dependency changes are agreed in the issue or pull request), and an explicit mapping is
/// one more place that cannot copy an unlisted helper or product field.
#[must_use]
pub fn to_json(report: &VerificationReport) -> Map<String, Value> {
    let model = json!({
        "id": &report.model.id,
        "displayName": &report.model.display_name,
        "verified": report.model.verified,
        "support": report.model.support,
        "family": report.model.family,
        "quirksSource": report.model.quirks_source,
        "quirksInheritedFrom": &report.model.quirks_inherited_from,
        "transport": report.model.transport,
        "authHint": report.model.auth_hint,
        "quirkCount": report.model.quirk_count,
        "expectedSdp": report.model.expected_sdp,
    });
    let sdp = json!({
        "queried": report.sdp.queried,
        "huaweiRecordFound": report.sdp.huawei_record_found,
        "honorRecordFound": report.sdp.honor_record_found,
        "expectedRecordFound": report.sdp.expected_record_found,
        "rfcommChannelPresent": report.sdp.rfcomm_channel_present,
        "error": &report.sdp.error,
    });
    let host = json!({
        "bluetoothAuthorization": &report.host.bluetooth_authorization,
        "paired": report.host.paired,
        "connected": report.host.connected,
        "cachedHuaweiRecord": report.host.cached_huawei_record,
        "cachedRfcommChannelPresent": report.host.cached_rfcomm_channel_present,
    });
    let session = &report.session;
    let link_parameters = session.link_parameters.as_ref().map(|link| {
        json!({
            "deviceSupportType": link.device_support_type,
            "authenticationVersion": link.authentication_version,
            "authenticationMode": link.authentication_mode,
        })
    });
    let capabilities = session.capabilities.as_ref().map(|capabilities| {
        json!({
            "serviceCount": capabilities.service_count,
            "supportedServices": &capabilities.supported_services,
            "commandCount": capabilities.command_count,
            "commands": &capabilities.commands,
            "expandedCapabilityCount": capabilities.expanded_capability_count,
        })
    });
    let versions = session.versions.as_ref().map(|versions| {
        json!({
            "hardwareVersion": &versions.hardware_version,
            "softwareVersion": &versions.software_version,
            "productModel": &versions.product_model,
        })
    });
    let steps = session
        .steps
        .iter()
        .map(|step| {
            json!({
                "step": &step.step,
                "result": step.result,
                "detail": &step.detail,
            })
        })
        .collect::<Vec<_>>();
    let session = json!({
        "status": session.status,
        "reason": &session.reason,
        "detail": &session.detail,
        "pairingIntent": &session.pairing_intent,
        "authenticationPath": &session.authentication_path,
        "linkParameters": link_parameters,
        "transactionsEncrypted": {
            "observed": session.transactions_encrypted.observed,
            "negotiatedMethod": session.transactions_encrypted.negotiated_method,
            "expected": session.transactions_encrypted.expected,
            "expectedSource": session.transactions_encrypted.expected_source,
        },
        "capabilities": capabilities,
        "versions": versions,
        "steps": steps,
        "accountResponse": &session.account_response,
    });
    let root = json!({
        "formatVersion": report.format_version,
        "model": model,
        "sdp": sdp,
        "host": host,
        "credentialState": &report.credential_state,
        "session": session,
    });
    root.as_object().cloned().unwrap_or_default()
}

/// Renders the human form: one fact per line, safe to paste into an issue or a results template.
#[must_use]
pub fn render_human(report: &VerificationReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "HuaBridge verification report (format {})",
        report.format_version
    );
    let _ = match (&report.model.display_name, report.model.transport) {
        (Some(name), Some(transport)) => writeln!(
            out,
            "Model: {} / {} / support={} / family={} / verified={} / transport={} / authHint={} / quirks={} / quirkSource={}",
            report.model.id,
            name,
            report.model.support,
            report.model.family,
            report.model.verified,
            transport,
            report.model.auth_hint.unwrap_or("unknown"),
            report
                .model
                .quirk_count
                .map_or_else(|| "unknown".to_owned(), |count| count.to_string()),
            match (
                report.model.quirks_source,
                &report.model.quirks_inherited_from
            ) {
                ("inherited", Some(from)) => format!("inherited from {from}"),
                (source, _) => source.to_owned(),
            },
        ),
        _ => writeln!(
            out,
            "Model: {} / support={} / family={} / verified=false",
            report.model.id, report.model.support, report.model.family
        ),
    };
    let _ = writeln!(
        out,
        "SDP: expected={} / queried={} / huawei={} / honor={} / rfcommChannel={}",
        report.model.expected_sdp,
        report.sdp.queried,
        report.sdp.huawei_record_found,
        report.sdp.honor_record_found,
        report.sdp.rfcomm_channel_present,
    );
    if let Some(error) = &report.sdp.error {
        let _ = writeln!(out, "SDP error: {error}");
    }
    let _ = writeln!(
        out,
        "Host: authorization={} / paired={} / connected={} / cachedHuaweiRecord={} / cachedRfcommChannel={}",
        option_text(report.host.bluetooth_authorization.as_deref()),
        option_bool(report.host.paired),
        option_bool(report.host.connected),
        option_bool(report.host.cached_huawei_record),
        option_bool(report.host.cached_rfcomm_channel_present),
    );
    let _ = writeln!(out, "Credential: {}", report.credential_state);
    match report.session.status {
        "ok" => {
            let _ = writeln!(
                out,
                "Session: ok / intent={} / authPath={}",
                option_text(report.session.pairing_intent.as_deref()),
                option_text(report.session.authentication_path.as_deref()),
            );
            if let Some(link) = &report.session.link_parameters {
                let _ = writeln!(
                    out,
                    "Link params: supportType={} / authVersion={} / authMode={}",
                    link.device_support_type, link.authentication_version, link.authentication_mode
                );
            }
            let _ = writeln!(
                out,
                "Encryption: observed={} / negotiatedMethod={} / expected={} ({})",
                option_bool(report.session.transactions_encrypted.observed),
                option_text(report.session.transactions_encrypted.negotiated_method),
                option_bool(report.session.transactions_encrypted.expected),
                report.session.transactions_encrypted.expected_source,
            );
            if let Some(capabilities) = &report.session.capabilities {
                let _ = writeln!(
                    out,
                    "Capabilities: services={} / commands={} / expandedBits={} / ids={}",
                    capabilities.service_count,
                    capabilities.command_count,
                    capabilities.expanded_capability_count,
                    capabilities.supported_services.join(","),
                );
            }
            if let Some(versions) = &report.session.versions {
                let _ = writeln!(
                    out,
                    "Versions: hardware={} / software={} / product={}",
                    option_text(versions.hardware_version.as_deref()),
                    option_text(versions.software_version.as_deref()),
                    option_text(versions.product_model.as_deref()),
                );
            }
            let _ = writeln!(
                out,
                "Account submission: {}",
                option_text(report.session.account_response.as_deref())
            );
        }
        "failed" => {
            let _ = writeln!(
                out,
                "Session: failed / detail={}",
                option_text(report.session.detail.as_deref())
            );
        }
        _ => {
            let _ = writeln!(
                out,
                "Session: skipped / reason={}",
                option_text(report.session.reason.as_deref())
            );
        }
    }
    if !report.session.steps.is_empty() {
        let steps = report
            .session
            .steps
            .iter()
            .map(|step| format!("{}={}", step.step, step.result))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "Steps: {steps}");
    }
    out
}

fn option_text(value: Option<&str>) -> &str {
    value.unwrap_or("unknown")
}

fn option_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

fn bool_field(map: &Map<String, Value>, key: &str) -> Option<bool> {
    map.get(key).and_then(Value::as_bool)
}

/// A short single-token string from the helper map, with a conservative character whitelist.
fn safe_word(map: &Map<String, Value>, key: &str) -> Option<String> {
    let value = map.get(key)?.as_str()?;
    if value.is_empty()
        || value.len() > 32
        || !value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || " -_".contains(character))
    {
        return None;
    }
    Some(value.to_owned())
}

/// Builds the SDP facts from `services` records.
#[must_use]
pub fn sdp_facts(
    records: &[huabridge_transport::ServiceRecord],
    expected: Option<&str>,
) -> SdpFacts {
    use huabridge_devices::registry::{HONOR_SDP_SERVICE_UUID, HUAWEI_SDP_SERVICE_UUID};

    let huawei = records
        .iter()
        .find(|record| record.uuid.eq_ignore_ascii_case(HUAWEI_SDP_SERVICE_UUID));
    let honor = records
        .iter()
        .find(|record| record.uuid.eq_ignore_ascii_case(HONOR_SDP_SERVICE_UUID));
    let expected_record = match expected {
        Some("huawei") => huawei,
        Some("honor") => honor,
        // An unknown model gets whichever record answered.
        _ => huawei.or(honor),
    };
    SdpFacts {
        queried: true,
        huawei_record_found: huawei.is_some(),
        honor_record_found: honor.is_some(),
        rfcomm_channel_present: expected_record
            .is_some_and(|record| record.rfcomm_channel.is_some()),
        error: None,
    }
}

/// A failed query keeps the report honest: `queried=false` and the redacted error.
#[must_use]
pub fn sdp_failure(error: &CliError) -> SdpFacts {
    SdpFacts {
        queried: false,
        error: Some(redact_text(&error.to_string())),
        ..SdpFacts::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::codec::device::ProductInformation;
    use huabridge_transport::ServiceRecord;

    fn diagnosis_with_secrets() -> Map<String, Value> {
        let mut map = Map::new();
        map.insert(
            "bluetoothAuthorization".to_owned(),
            Value::String("allowedAlways".to_owned()),
        );
        map.insert("isPaired".to_owned(), Value::Bool(true));
        map.insert("isConnected".to_owned(), Value::Bool(false));
        map.insert("cachedHuaweiRecord".to_owned(), Value::Bool(true));
        map.insert("cachedHuaweiRFCOMMChannel".to_owned(), Value::from(16));
        // Values a raw helper map may carry; the report must never copy them.
        map.insert(
            "address".to_owned(),
            Value::String("AA:BB:CC:DD:EE:FF".to_owned()),
        );
        map.insert(
            "accountId".to_owned(),
            Value::String("12345678901234567890".to_owned()),
        );
        map.insert(
            "serialNumber".to_owned(),
            Value::String("SN-0123456789ABCDEF".to_owned()),
        );
        map.insert(
            "serverNonce".to_owned(),
            Value::String("0123456789abcdef0123456789abcdef".to_owned()),
        );
        map.insert(
            "authToken".to_owned(),
            Value::String("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a".to_owned()),
        );
        map.insert(
            "healthValue".to_owned(),
            Value::String("restingHeartRate=72".to_owned()),
        );
        map.insert(
            "deviceName".to_owned(),
            Value::String("HONOR MagicWatch 2-1A2B3C".to_owned()),
        );
        map
    }

    fn honor_magicwatch_2() -> DeviceProfile {
        Registry::global()
            .lookup("HONOR MagicWatch 2-1A2B3C")
            .expect("Honor MagicWatch 2 is a registry row")
            .clone()
    }

    fn product_with_secrets() -> ProductInformation {
        ProductInformation {
            error_code: None,
            hardware_version: Some("HW-1.0".to_owned()),
            software_version: Some("1.0.0.100".to_owned()),
            serial_number: Some("SN-0123456789ABCDEF".to_owned()),
            product_model: Some("MagicWatch 2".to_owned()),
            package_name: Some("com.huawei.health".to_owned()),
            device_name: Some("HONOR MagicWatch 2-1A2B3C".to_owned()),
            region_code: Some(1),
            ota_signature_length: Some(512),
        }
    }

    #[test]
    fn a_report_never_echoes_fixture_secrets() {
        let mut facts = ConnectedFacts {
            pairing_intent: "reconnect".to_owned(),
            authentication_path: "hiChain".to_owned(),
            support_type: 4,
            authentication_version: 3,
            authentication_mode: 2,
            encryption_method: 1,
            supported_services: vec![0x01, 0x1a],
            commands: BTreeMap::from([(0x01, vec![0x02, 0x03])]),
            expanded_capability_count: 2,
            versions: Some(ProductVersions::from_information(&product_with_secrets())),
            product_information_error: None,
            account_response: Some("receivedButUnclassified".to_owned()),
            transactions_encrypted: false,
        };
        facts.product_information_error = Some(
            "01/07 failed for AA:BB:CC:DD:EE:FF (account 12345678901234567890, \
             serial SN-0123456789ABCDEF, nonce 0123456789abcdef0123456789abcdef)"
                .to_owned(),
        );
        let report = build(
            Some(&honor_magicwatch_2()),
            &diagnosis_with_secrets(),
            sdp_facts(
                &[ServiceRecord {
                    uuid: huabridge_devices::registry::HUAWEI_SDP_SERVICE_UUID.to_owned(),
                    name: None,
                    rfcomm_channel: Some(16),
                }],
                Some("huawei"),
            ),
            "verified".to_owned(),
            SessionFacts::Connected(facts),
        );
        let json =
            serde_json::to_string(&Value::Object(to_json(&report))).expect("report serializes");
        let human = render_human(&report);
        for secret in [
            "AA:BB:CC:DD:EE:FF",
            "12345678901234567890",
            "SN-0123456789ABCDEF",
            "0123456789abcdef0123456789abcdef",
            "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
            "restingHeartRate=72",
            "HONOR MagicWatch 2-1A2B3C",
            "SIM Fit 4",
        ] {
            assert!(!json.contains(secret), "JSON leaked {secret}: {json}");
            assert!(
                !human.contains(secret),
                "human report leaked {secret}: {human}"
            );
        }
        // The report does carry the safe facts.
        assert!(json.contains("honor-magic-watch-2"));
        assert!(json.contains("\"expected\":false"));
        assert!(json.contains("\"expectedSdp\":\"huawei\""));
        assert!(human.contains("HW-1.0"));
        assert!(human.contains("1.0.0.100"));
        assert!(human.contains("MagicWatch 2"));
    }

    #[test]
    fn mac_addresses_serial_like_runs_and_account_ids_are_redacted() {
        let text = "device AA:BB:CC:DD:EE:FF, serial SN-0123456789ABCDEF, account 12345678901234567890, token 5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
        let redacted = redact_text(text);
        assert!(!redacted.contains("AA:BB:CC:DD:EE:FF"));
        assert!(!redacted.contains("SN-0123456789ABCDEF"));
        assert!(!redacted.contains("12345678901234567890"));
        assert!(!redacted.contains("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a"));
        assert!(redacted.contains("FF:FF:FF:xx:xx:xx"));
        assert!(redacted.contains("<redacted>"));
    }

    #[test]
    fn product_versions_drop_identifier_tags_and_serial_like_versions() {
        let mut info = product_with_secrets();
        info.software_version = Some("SN-0123456789ABCDEF".to_owned());
        let versions = ProductVersions::from_information(&info);
        assert_eq!(versions.hardware_version.as_deref(), Some("HW-1.0"));
        assert_eq!(versions.product_model.as_deref(), Some("MagicWatch 2"));
        assert_eq!(versions.software_version, None);
    }

    #[test]
    fn skipped_and_failed_sessions_keep_their_reason_and_stage() {
        let profile = honor_magicwatch_2();
        let skipped = build(
            Some(&profile),
            &Map::new(),
            SdpFacts::default(),
            "none".to_owned(),
            SessionFacts::Skipped {
                reason: "noVerifiedCredential",
            },
        );
        assert_eq!(skipped.session.status, "skipped");
        assert_eq!(
            skipped.session.reason.as_deref(),
            Some("noVerifiedCredential")
        );
        assert!(skipped.session.steps.is_empty());

        let failed = build(
            Some(&profile),
            &Map::new(),
            SdpFacts::default(),
            "verified".to_owned(),
            SessionFacts::Failed {
                stage: "authenticating".to_owned(),
                detail: "the watch did not answer authenticating".to_owned(),
            },
        );
        assert_eq!(failed.session.status, "failed");
        assert_eq!(
            failed.session.steps[0].result, "ok",
            "stages before the failure are ok"
        );
        assert_eq!(failed.session.steps[3].step, "authenticating");
        assert_eq!(failed.session.steps[3].result, "failed");
        assert_eq!(failed.session.steps[4].result, "notStarted");
        assert_eq!(failed.session.transactions_encrypted.observed, None);
        assert_eq!(failed.session.transactions_encrypted.expected, Some(false));
    }

    #[test]
    fn an_unknown_model_claims_no_transport_or_encryption_expectation() {
        let report = build(
            None,
            &Map::new(),
            SdpFacts::default(),
            "none".to_owned(),
            SessionFacts::Skipped {
                reason: "unknownModel",
            },
        );
        assert_eq!(report.model.id, "unknown");
        assert!(!report.model.verified);
        assert_eq!(report.model.support, "unverified");
        assert_eq!(report.model.family, "other");
        assert_eq!(report.model.quirks_source, "none");
        assert_eq!(report.model.quirks_inherited_from, None);
        assert_eq!(report.model.transport, None);
        assert_eq!(report.session.transactions_encrypted.expected, None);
        assert_eq!(
            report.session.transactions_encrypted.expected_source,
            "none"
        );
    }
}
