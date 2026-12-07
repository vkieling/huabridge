//! `diagnose --report --draft`: the paste-able promotion helpers.
//!
//! Two artifacts come out of the same redacted [`VerificationReport`]:
//!
//! - a draft registry row in the shape of the `model(...)` calls in
//!   `crates/huabridge-devices/src/registry.rs`, for a row that does not exist yet;
//! - the `docs/devices/verification.md` §9 results template, pre-filled from the report.
//!
//! Only report fields are read. The report never holds the observed Bluetooth name, an address, an
//! account id or a serial, so neither artifact can carry one; the finished text still passes
//! through [`redact_text`] as a last guard.
//!
//! Every value the report cannot answer stays a `<placeholder>` on purpose: a draft that invents a
//! field would be worse than one that asks the reviewer to fill it in.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::{VerificationReport, option_bool, option_text, redact_text};

/// The two draft artifacts.
#[derive(Debug, Clone)]
pub struct Draft {
    /// A `model(...)` call for `crates/huabridge-devices/src/registry.rs`.
    pub registry_row: String,
    /// The `docs/devices/verification.md` §9 template, filled from the report.
    pub results_template: String,
}

/// Builds both artifacts from one report.
#[must_use]
pub fn build(report: &VerificationReport) -> Draft {
    Draft {
        registry_row: redact_text(&registry_row(report)),
        results_template: redact_text(&results_template(report)),
    }
}

/// The draft as a JSON object for `--json`.
#[must_use]
pub fn to_json(draft: &Draft) -> Value {
    json!({
        "registryRow": &draft.registry_row,
        "resultsTemplate": &draft.results_template,
    })
}

/// Renders the draft after the human report.
#[must_use]
pub fn render_human(draft: &Draft) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Draft registry row:");
    let _ = write!(out, "{}", draft.registry_row);
    let _ = writeln!(
        out,
        "Results template (docs/devices/verification.md §9, filled from the report):"
    );
    let _ = write!(out, "{}", draft.results_template);
    out
}

/// The `model(...)` call, with the observations that decide its arguments.
fn registry_row(report: &VerificationReport) -> String {
    let id = draft_id(report);
    let display = display_name(report);
    let pattern = name_pattern(report);
    let family = coordinator_family(report);
    let auth_hint = auth_hint(report);
    let sdp = sdp_label(report);
    let transport = option_text(report.model.transport);
    let transactions = transactions(report);
    let transactions_note = match transactions {
        Some(false) => format!(
            "// transactions_encrypted: false — add \"{id}\" to PLAINTEXT_TRANSACTION_MODELS;\n\
             // the registry default is true."
        ),
        Some(true) => "// transactions_encrypted: true — the registry default; no\n\
                        // PLAINTEXT_TRANSACTION_MODELS entry."
            .to_owned(),
        None => "// transactions_encrypted: unknown — no session observed the envelope;\n\
                 // record it before relying on this row."
            .to_owned(),
    };

    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Draft registry row, not compiled and not in the registry: review every field,\n\
         // then add it to crates/huabridge-devices/src/registry.rs."
    );
    let _ = writeln!(
        out,
        "// Observed: transport={transport}, sdp={sdp}, \
         transactionsEncrypted={}.",
        option_bool(transactions)
    );
    let _ = writeln!(out, "{transactions_note}");
    let _ = writeln!(out, "model(");
    let _ = writeln!(out, "    \"{id}\",");
    let _ = writeln!(out, "    \"{display}\",");
    let _ = writeln!(out, "    &[\"{pattern}\"],");
    let _ = writeln!(out, "    CoordinatorFamily::{family},");
    let _ = writeln!(out, "    AuthHint::{auth_hint},");
    let _ = writeln!(
        out,
        "    \"devices/huawei/<coordinator>/<Model>Coordinator.java\","
    );
    let _ = writeln!(out, "),");
    let _ = writeln!(
        out,
        "// support: Support::Unverified (the model(...) constructor sets it); flip the tier\n\
         // only after docs/devices/verification.md §8 is green."
    );
    out
}

/// The §9 results template, with every report field filled in.
fn results_template(report: &VerificationReport) -> String {
    let display = display_name(report);
    let id = &report.model.id;
    let firmware = report
        .session
        .versions
        .as_ref()
        .and_then(|versions| versions.software_version.as_deref())
        .unwrap_or("<softwareVersion>");
    let transport = report.model.transport.unwrap_or("<classic|le>");
    let sdp = match report.model.expected_sdp {
        "unknown" => "<huawei|honor|none>",
        sdp => sdp,
    };
    let link_parameters = report.session.link_parameters.as_ref().map_or_else(
        || "supportType=<n>, authVersion=<n>, authMode=<n>".to_owned(),
        |link| {
            format!(
                "supportType={}, authVersion={}, authMode={}",
                link.device_support_type, link.authentication_version, link.authentication_mode
            )
        },
    );
    let encryption = &report.session.transactions_encrypted;
    let capabilities = report.session.capabilities.as_ref().map_or_else(
        || "services=<n>, commands=<n>, expandedBits=<n>".to_owned(),
        |capabilities| {
            format!(
                "services={}, commands={}, expandedBits={}",
                capabilities.service_count,
                capabilities.command_count,
                capabilities.expanded_capability_count
            )
        },
    );
    let steps = steps_line(report);

    let mut out = String::new();
    let _ = writeln!(out, "### Model verification: {display} (`{id}`)");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- Date / region / firmware: <YYYY-MM-DD> / <region> / {firmware}"
    );
    let _ = writeln!(
        out,
        "- Registry row: support={}, family={},",
        report.model.support, report.model.family
    );
    let _ = writeln!(out, "  quirksSource={}", quirks_source(report));
    let _ = writeln!(
        out,
        "- Registry row: transport={transport}, SDP={sdp}, source=<source file>"
    );
    let _ = writeln!(
        out,
        "- The reference client: isTransactionCrypted={}, \
         supportsHiChainPake=<yes|no|absent>",
        option_bool(encryption.expected)
    );
    let _ = writeln!(
        out,
        "- SDP: expectedRecordFound={}, rfcommChannelPresent={}",
        report.sdp.expected_record_found, report.sdp.rfcomm_channel_present
    );
    let _ = writeln!(
        out,
        "- Session: status={}, intent={},",
        report.session.status,
        option_text(report.session.pairing_intent.as_deref())
    );
    let _ = writeln!(
        out,
        "  authPath={}",
        option_text(report.session.authentication_path.as_deref())
    );
    let _ = writeln!(out, "- LinkParams: {link_parameters}");
    let _ = writeln!(
        out,
        "- Encryption: observed={}, negotiatedMethod={},",
        option_bool(encryption.observed),
        option_text(encryption.negotiated_method)
    );
    let _ = writeln!(
        out,
        "  expected={} (profile)",
        option_bool(encryption.expected)
    );
    let _ = writeln!(out, "- Capabilities: {capabilities}");
    let _ = writeln!(out, "- Steps: {steps}");
    let _ = writeln!(
        out,
        "- Account submission: {}",
        option_text(report.session.account_response.as_deref())
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "| Area | Result | Records | Gate / note |");
    let _ = writeln!(out, "|---|---|---|---|");
    for area in [
        "capabilities",
        "device",
        "activity",
        "sleep",
        "workouts",
        "alarms",
        "watchfaces",
        "apps",
        "music",
        "contacts",
        "p2p",
        "files",
    ] {
        if area == "capabilities" {
            let _ = writeln!(out, "| {area} | <ok|skipped|error> | — | |");
        } else {
            let _ = writeln!(out, "| {area} | | | |");
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**Deviations and quirks.** <none, or a table: observation → Quirks flag → \
         architecture row → test/sim case>"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**Follow-ups.** <open questions, unsupported areas, files re-check>"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**Verdict.** <stays untested | stays experimental | promote to verified> — \
         <one sentence why every §8 condition holds>"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**Privacy check.** Report pasted from `diagnose --report`; no address, account id, \
         serial, key, nonce, device name or health value; no trace, `samples/`, PacketLogger \
         capture or credential file attached."
    );
    out
}

/// The registry display name, or the placeholder for an unknown model.
fn display_name(report: &VerificationReport) -> &str {
    report
        .model
        .display_name
        .as_deref()
        .unwrap_or("<display name>")
}

/// A proposed registry id: the lower-case, dash-separated display name.
fn draft_id(report: &VerificationReport) -> String {
    if report.model.id != huabridge_devices::registry::UNKNOWN_ID {
        return report.model.id.clone();
    }
    let Some(display) = report.model.display_name.as_deref() else {
        return "<model-id>".to_owned();
    };
    let mut id = String::with_capacity(display.len());
    let mut separator = false;
    for character in display.chars() {
        if character.is_ascii_alphanumeric() {
            id.push(character.to_ascii_lowercase());
            separator = false;
        } else if !separator && !id.is_empty() {
            id.push('-');
            separator = true;
        }
    }
    while id.ends_with('-') {
        id.pop();
    }
    id
}

/// A proposed name pattern: the lower-case display name with the trailing dash the registry uses.
fn name_pattern(report: &VerificationReport) -> String {
    report.model.display_name.as_deref().map_or_else(
        || "<name pattern>-".to_owned(),
        |display| format!("{}-", display.to_ascii_lowercase()),
    )
}

/// The observed SDP service, falling back to the registry's expectation.
fn sdp_label(report: &VerificationReport) -> &'static str {
    if report.sdp.huawei_record_found {
        "huawei"
    } else if report.sdp.honor_record_found {
        "honor"
    } else {
        report.model.expected_sdp
    }
}

/// The coordinator family the observed transport and SDP service select.
fn coordinator_family(report: &VerificationReport) -> &'static str {
    if report.model.transport == Some("le") {
        return "Le";
    }
    match sdp_label(report) {
        "huawei" => "HuaweiBr",
        "honor" => "HonorBr",
        _ => "<CoordinatorFamily>",
    }
}

/// `HiChainClassic` only when LinkParams support type 4 and the report's path agree.
fn auth_hint(report: &VerificationReport) -> &'static str {
    let support_type = report
        .session
        .link_parameters
        .as_ref()
        .map(|link| link.device_support_type);
    if support_type == Some(4) && report.session.authentication_path.as_deref() == Some("hiChain") {
        "HiChainClassic"
    } else {
        "Unknown"
    }
}

/// The encryption the session observed, never the profile's expectation.
fn transactions(report: &VerificationReport) -> Option<bool> {
    report.session.transactions_encrypted.observed
}

/// `observed`, or `inherited from <id>`.
fn quirks_source(report: &VerificationReport) -> String {
    match (
        report.model.quirks_source,
        report.model.quirks_inherited_from.as_deref(),
    ) {
        ("inherited", Some(from)) => format!("inherited from {from}"),
        (source, _) => source.to_owned(),
    }
}

/// The report's `Steps:` line, or the template's instruction when no session ran.
fn steps_line(report: &VerificationReport) -> String {
    if report.session.steps.is_empty() {
        return "<copy the Steps line from --report>".to_owned();
    }
    report
        .session
        .steps
        .iter()
        .map(|step| format!("{}={}", step.step, step.result))
        .collect::<Vec<_>>()
        .join(", ")
}
