//! Output helpers: the emit split, the failure text and the usage block.
//!
//! Command output keeps the Swift key names
//! (camelCase) so the two CLIs can be diffed; the summary never prints a value.

use huabridge_config::env::{HUABRIDGE_TRACE, HUABRIDGE_USER_ID};
use serde_json::{Map, Value};

/// A command failed with the CLI error shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// The arguments are wrong; the usage block is printed after the message.
    Usage(String),
    /// The command ran and failed.
    Failure(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) | Self::Failure(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CliError {}

impl From<std::io::Error> for CliError {
    fn from(error: std::io::Error) -> Self {
        Self::Failure(error.to_string())
    }
}

impl CliError {
    /// A usage error, printed with the usage block.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }

    /// A runtime failure, printed without the usage block.
    pub fn failure(message: impl Into<String>) -> Self {
        Self::Failure(message.into())
    }

    /// True for a usage error.
    #[must_use]
    pub const fn is_usage(&self) -> bool {
        matches!(self, Self::Usage(_))
    }
}

/// Prints `object` as pretty, key-sorted JSON when `json` is set, else runs `human`.
///
/// JSON goes to stdout; the human closure writes whatever it
/// wants (always stdout in this CLI).
pub fn emit(object: &Map<String, Value>, json: bool, human: impl FnOnce()) {
    if !json {
        human();
        return;
    }
    match serde_json::to_string_pretty(&Value::Object(object.clone())) {
        Ok(text) => println!("{text}"),
        Err(error) => {
            eprintln!("Could not encode JSON output: {error}");
            human();
        }
    }
}

/// Prints a failure the way `CLI.printFailure` does.
///
/// With `--json` the error is a `{"error": …}` object on stdout; otherwise the message goes to
/// stderr and a usage error is followed by the usage block.
pub fn print_failure(error: &CliError, json: bool) {
    if json {
        let mut object = Map::new();
        object.insert("error".to_owned(), Value::String(error.to_string()));
        if let Ok(text) = serde_json::to_string_pretty(&Value::Object(object)) {
            println!("{text}");
            return;
        }
    }
    eprintln!("Error: {error}");
    if error.is_usage() {
        eprint!("{}", usage());
    }
}

/// The usage block, adapted from `CLI.printUsage`.
///
/// The safety paragraphs for `probe`, `pair`, `diagnose` and `fetch` stay separate from the `--sim`
/// switch and are shared by every front end.
#[must_use]
pub fn usage() -> String {
    let scenarios = huabridge_sim::scenario::ALL
        .iter()
        .map(|scenario| scenario.name())
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "\
HuaBridge — an unofficial desktop and CLI companion for Huawei watches

Usage:
  huabridge-cli account status [--json]
  huabridge-cli credentials status [--device address] [--json]
  huabridge-cli diagnose --device <address> [--json]
  huabridge-cli diagnose --device <address> --report [--draft] [--json]
  huabridge-cli diagnose --device <address> --evidence <dir> [--keep-raw] [--since date] [--until date] [--json]
  huabridge-cli fetch <area> --device <address> [--since date] [--until date] [--out dir] [--json]
         areas: capabilities device activity sleep workouts alarms watchfaces apps music contacts files p2p all
  huabridge-cli pair --device <address> --confirm-same-account-pair [--timeout seconds]
  huabridge-cli doctor
  huabridge-cli devices [--json]
  huabridge-cli scan [--timeout seconds] [--json]
  huabridge-cli services --device <address> [--timeout seconds] [--json]
  huabridge-cli probe --device <address> [--timeout seconds] [--capture path] [--json]
  huabridge-cli music upload <file> --device <address> --confirm-upload [--title title] [--artist artist] [--json]
  huabridge-cli music delete --device <address> --track-id <id> [--track-id <id>] [--playlist-id <id>] [--yes] [--json]

Offline:
  --sim <scenario>       use the virtual Watch Fit 4 (default: default)
  --sim-files <dir>      serve the raw files of one samples/<run> directory

  Scenarios: {scenarios}

probe sends one unencrypted DeviceConfig/LinkParams (service 0x01, command 0x01)
request only. It does not authenticate, sync, pair through an API, or reset the watch.
The Huawei user ID is read from {HUABRIDGE_USER_ID} (environment, else the nearest .env, else the app's ~/.config/huabridge/account.json); it is only shown masked.
pair authenticates (first bind, resume or reconnect) and sends the account ID; no time/settings/sync/reset.
diagnose reads only Bluetooth state the OS already has. {HUABRIDGE_TRACE}=1 prints a redacted wire trace.
diagnose --report also queries SDP and, with a verified credential, reads capabilities and product
versions on one read-only session; it never binds. Its output is safe to paste into an issue.
diagnose --report --draft adds a draft registry row and the docs/devices/verification.md §9 results
template.
diagnose --evidence writes the privacy-safe evidence bundle for the stress/sleep/account gaps on one
read-only connection; --keep-raw adds verbatim health files under <dir>/raw, which are private.
fetch reads health data with the stored credential (never binds) and writes samples under --out.
music upload writes one audio file to the watch's music storage; nothing else is written.
music delete sends only the 25/08 deletes named by --track-id/--playlist-id; without --yes it lists them and does not connect.
Dates accept YYYY-MM-DD, ISO 8601, or a day offset such as 7d.
Cancel any unexpected pairing/transfer/reset prompt.
",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn usage_names_every_command_and_the_sim_switch() {
        let text = usage();
        for command in [
            "account status",
            "credentials status",
            "diagnose",
            "fetch <area>",
            "pair",
            "doctor",
            "devices",
            "scan",
            "services",
            "probe",
            "music upload",
            "music delete",
        ] {
            assert!(text.contains(command), "missing {command}");
        }
        assert!(text.contains("--sim <scenario>"));
        assert!(text.contains(&format!("{HUABRIDGE_TRACE}=1")));
    }

    #[test]
    fn emit_prefers_json_and_falls_back_to_the_human_form() {
        let mut object = Map::new();
        object.insert("configured".to_owned(), json!(true));
        let mut human_called = false;
        emit(&object, true, || human_called = true);
        assert!(!human_called, "the human form must not run with --json");

        let mut human_called = false;
        emit(&object, false, || human_called = true);
        assert!(human_called, "the human form must run without --json");
    }
}
