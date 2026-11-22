//! `huawei-fit` command-line interface.
//!
//! Phase 0a declares the clap surface only; lane P implements parity with the Swift CLI
//! (`macos/Sources/HuaweiFitCLI/CommandLine.swift`) plus the `--sim` switch. Until then every
//! command reports that it is unimplemented and exits with status 2, so no command can pretend
//! to have talked to a watch.
#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]
// The CLI is the one place allowed to write to stdout/stderr; the workspace denies the lints.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Top-level command line.
#[derive(Debug, Parser)]
#[command(
    name = "huawei-fit",
    version,
    about = "Read Huawei watch data over Bluetooth",
    long_about = "Read-only access to a Huawei watch, with a local store and an offline simulator."
)]
struct Cli {
    /// Emit JSON instead of a human summary.
    #[arg(long, global = true)]
    json: bool,

    /// Print progress messages on stderr.
    #[arg(long, global = true)]
    verbose: bool,

    /// Use the offline simulator instead of Bluetooth.
    #[arg(long, global = true)]
    sim: bool,

    /// Command to run.
    #[command(subcommand)]
    command: Command,
}

/// Available commands.
#[derive(Debug, Subcommand)]
enum Command {
    /// Report platform and Bluetooth controller state without connecting.
    Doctor,
    /// List Bluetooth devices already paired with this machine.
    Devices,
    /// Run a bounded Bluetooth inquiry.
    Scan {
        /// Inquiry duration in seconds.
        #[arg(long, default_value_t = 15)]
        timeout: u64,
    },
    /// Query SDP records for a watch without opening the data channel.
    Services {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: String,
    },
    /// Send one link-parameters query and print the redacted reply.
    Probe {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: String,
    },
    /// Show local state and stored-credential status.
    Diagnose {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: String,
    },
    /// Authenticate, bind or reconnect, and submit the account id.
    Pair {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: String,
        /// Acknowledge that pairing changes the watch's trust state.
        #[arg(long = "confirm-same-account-pair")]
        confirm_same_account_pair: bool,
    },
    /// Read one data area.
    Fetch {
        /// Area name: capabilities, device, activity, sleep, workouts, alarms, watchfaces,
        /// apps, music, contacts, files, p2p or all.
        area: String,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
        /// Start of the window: YYYY-MM-DD, ISO 8601 or a day offset such as 7d.
        #[arg(long)]
        since: Option<String>,
        /// End of the window: YYYY-MM-DD, ISO 8601 or a day offset.
        #[arg(long)]
        until: Option<String>,
    },
    /// Inspect or migrate stored watch credentials.
    Credentials {
        /// `status` or `migrate`.
        action: String,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
    /// Inspect the configured Huawei account (masked).
    Account,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    ExitCode::from(report_unimplemented(&cli))
}

/// Phase 0a: name the command and refuse to run it.
fn report_unimplemented(cli: &Cli) -> u8 {
    let name = match &cli.command {
        Command::Doctor => "doctor".to_owned(),
        Command::Devices => "devices".to_owned(),
        Command::Scan { .. } => "scan".to_owned(),
        Command::Services { .. } => "services".to_owned(),
        Command::Probe { .. } => "probe".to_owned(),
        Command::Diagnose { .. } => "diagnose".to_owned(),
        Command::Pair { .. } => "pair".to_owned(),
        Command::Fetch { area, .. } => format!("fetch {area}"),
        Command::Credentials { action, .. } => format!("credentials {action}"),
        Command::Account => "account".to_owned(),
    };
    eprintln!("huawei-fit {name}: not implemented yet (Phase 0a skeleton; lane P adds behaviour)");
    2
}

impl Command {
    /// Area name when this is a `fetch` command; test-only helper.
    #[cfg(test)]
    fn area_name(&self) -> Option<&str> {
        match self {
            Command::Fetch { area, .. } => Some(area.as_str()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_swift_command_is_declared() {
        for arguments in [
            vec!["huawei-fit", "doctor"],
            vec!["huawei-fit", "devices"],
            vec!["huawei-fit", "scan"],
            vec!["huawei-fit", "services", "--device", "AA:BB:CC:DD:EE:FF"],
            vec!["huawei-fit", "probe", "--device", "AA:BB:CC:DD:EE:FF"],
            vec!["huawei-fit", "diagnose", "--device", "AA:BB:CC:DD:EE:FF"],
            vec![
                "huawei-fit",
                "pair",
                "--device",
                "AA:BB:CC:DD:EE:FF",
                "--confirm-same-account-pair",
            ],
            vec!["huawei-fit", "fetch", "activity", "--since", "7d"],
            vec!["huawei-fit", "credentials", "status"],
            vec!["huawei-fit", "account"],
        ] {
            Cli::try_parse_from(arguments).expect("command parses");
        }
    }

    #[test]
    fn unimplemented_commands_exit_with_status_two() {
        let cli = Cli::try_parse_from(["huawei-fit", "doctor"]).expect("command parses");
        assert_eq!(report_unimplemented(&cli), 2);
    }

    #[test]
    fn every_area_name_is_accepted_by_fetch() {
        for area in huawei_proto::policy::Area::ALL {
            let cli =
                Cli::try_parse_from(["huawei-fit", "fetch", area.name()]).expect("area parses");
            assert_eq!(cli.command.area_name(), Some(area.name()));
        }
    }
}
