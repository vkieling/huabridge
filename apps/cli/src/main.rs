//! `huabridge-fit` command-line interface.
//!
//! Commands, options, output shapes and safety prompts follow the documented CLI contract;
//! `fetch`, `pair`, `probe`, `services` and `diagnose` talk to a watch only through
//! `huabridge_session` and `huabridge_transport`, so the simulator and the live transport run the same
//! code path.
//!
//! The CLI is the one place allowed to write to stdout/stderr; the workspace denies the lints.
#![forbid(unsafe_code)]
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "the CLI is the one front end that writes command output to stdout/stderr"
)]

mod backend;
mod commands;
mod evidence;
mod output;
mod report;
mod samples;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::backend::{Backend, ConnectSwitches, DEFAULT_TIMEOUT, load_replay, normalize_address};
use crate::output::CliError;
use huabridge_sim::Scenario;
use huabridge_sim::SimModel;
use huabridge_sim::transport::SIM_ADDRESS;

/// Top-level command line.
#[derive(Debug, Parser)]
#[command(
    name = "huabridge-fit",
    version,
    long_version = concat!(
        env!("CARGO_PKG_VERSION"),
        "\nLicense: AGPL-3.0-or-later",
        "\nUnofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts.",
        "\nSource code: https://github.com/vkieling/huabridge"
    ),
    about = "An unofficial desktop and CLI companion for Huawei watches",
    long_about = "Read-only access to a Huawei watch, with a local store and an offline simulator.",
    after_help = "License: AGPL-3.0-or-later\n\
                  Unofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts.\n\
                  Source code: https://github.com/vkieling/huabridge",
    disable_help_subcommand = true
)]
struct Cli {
    /// Emit JSON instead of a human summary.
    #[arg(long, global = true)]
    json: bool,

    /// Print progress messages on stderr.
    #[arg(long, global = true)]
    verbose: bool,

    /// Use the offline simulator instead of Bluetooth.
    #[arg(
        long,
        global = true,
        value_name = "SCENARIO",
        num_args = 0..=1,
        default_missing_value = "default"
    )]
    sim: Option<String>,

    /// Watch model the simulator plays: watch-fit-4 (default), fit3, fit4pro, fit5, fit5pro or
    /// magicwatch2.
    #[arg(long = "sim-model", global = true, value_name = "MODEL")]
    sim_model: Option<String>,

    /// Serve the raw files of one samples/<run> directory from the simulator.
    #[arg(long = "sim-files", global = true, value_name = "DIR")]
    sim_files: Option<PathBuf>,

    /// Inject an unsolicited watch push (hex SERVICE/COMMAND) into the simulated music reads.
    ///
    /// Repeatable. Diagnostics only: it models `34/01` or a DataSync `37/02` arriving around the
    /// pre-upload `25/04`/`25/05` reads and requires `--sim`.
    #[arg(long = "sim-push", global = true, value_name = "SERVICE/COMMAND")]
    sim_push: Vec<String>,

    /// Per-request deadline in seconds (greater than 0, at most 120).
    #[arg(long, global = true, value_name = "SECONDS")]
    timeout: Option<f64>,

    /// Diagnostics only: leave the `1a/05` account submission off this connection.
    #[arg(long = "no-submit-account", global = true)]
    no_submit_account: bool,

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
    Scan,
    /// Query SDP records for a watch without opening the data channel.
    Services {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
    /// Send one link-parameters query and print the redacted reply.
    Probe {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
        /// Write the raw reply bytes to a new file; never overwrites.
        #[arg(long, value_name = "PATH")]
        capture: Option<PathBuf>,
    },
    /// Show local state and stored-credential status.
    Diagnose {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
        /// Print the verification report; with a verified credential it opens one read-only session.
        #[arg(long, conflicts_with = "evidence")]
        report: bool,
        /// Write the diagnostic evidence bundle (one read-only connection) to this directory.
        #[arg(long, value_name = "DIR")]
        evidence: Option<PathBuf>,
        /// Also write verbatim files to <DIR>/raw (0600 in 0700); never share or commit them.
        #[arg(long = "keep-raw", requires = "evidence")]
        keep_raw: bool,
        /// Evidence window start: YYYY-MM-DD, ISO 8601 or a day offset (default 30d).
        #[arg(long, requires = "evidence")]
        since: Option<String>,
        /// Evidence window end: YYYY-MM-DD, ISO 8601 or a day offset (default now).
        #[arg(long, requires = "evidence")]
        until: Option<String>,
    },
    /// Authenticate, bind or reconnect, and submit the account id.
    Pair {
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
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
        /// Sample root directory.
        #[arg(long, value_name = "DIR", default_value = commands::DEFAULT_SAMPLE_ROOT)]
        out: PathBuf,
        /// Cap on indexed records (positive, at most 100000).
        #[arg(
            long = "max-records",
            value_name = "COUNT",
            default_value_t = commands::DEFAULT_MAX_RECORDS,
            value_parser = clap::value_parser!(u64).range(1..=100_000)
        )]
        max_records: u64,
        /// Fetch workout summaries without the sample series.
        #[arg(long = "no-workout-samples")]
        no_workout_samples: bool,
        /// Include ECG waveform floats in the JSON result.
        #[arg(long = "ecg-samples")]
        ecg_samples: bool,
    },
    /// Inspect stored watch credentials.
    Credentials {
        /// Only `status` is supported.
        action: String,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
    /// Upload one audio file to the watch's music storage.
    Music {
        #[command(subcommand)]
        command: MusicCommand,
    },
    /// Activate or delete an installed watchface (`27/03`).
    Watchfaces {
        #[command(subcommand)]
        command: WatchfacesCommand,
    },
    /// Inspect the configured Huawei account (masked).
    Account {
        /// Only `status` is supported.
        action: String,
    },
}

/// Music subcommands.
#[derive(Debug, Subcommand)]
enum MusicCommand {
    /// Send one audio file to the watch (`28/02`–`28/08`, `25/09`).
    Upload {
        /// Audio file to upload; the name the watch stores is this file's name.
        file: PathBuf,
        /// Track title; defaults to the file name without its extension.
        #[arg(long)]
        title: Option<String>,
        /// Track artist; defaults to "Unknown artist".
        #[arg(long)]
        artist: Option<String>,
        /// Acknowledge that this writes to the watch's music storage.
        #[arg(long = "confirm-upload")]
        confirm_upload: bool,
        /// Acknowledge that this model is experimental and uses a verified model's behaviour.
        #[arg(long = "experimental-ok")]
        experimental_ok: bool,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
    /// Delete selected songs and playlists from the watch (`25/08`).
    Delete {
        /// Music id from `fetch music` (the `25/05` tag `04` index); repeatable.
        #[arg(long = "track-id", value_name = "ID")]
        track_ids: Vec<u16>,
        /// Playlist id from `fetch music` (the `25/06` tag `03` id); repeatable.
        #[arg(long = "playlist-id", value_name = "ID")]
        playlist_ids: Vec<u16>,
        /// Actually send the delete operations; without it nothing connects.
        #[arg(long)]
        yes: bool,
        /// Acknowledge that this model is experimental and uses a verified model's behaviour.
        #[arg(long = "experimental-ok")]
        experimental_ok: bool,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
}

/// Watchface subcommands.
#[derive(Debug, Subcommand)]
enum WatchfacesCommand {
    /// Make an installed face the watch's active face.
    Activate {
        /// File name from `fetch watchfaces`, or its display name.
        name: String,
        /// Acknowledge that this model is experimental and uses a verified model's behaviour.
        #[arg(long = "experimental-ok")]
        experimental_ok: bool,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
    /// Delete an installed face that was not shipped with the watch.
    Delete {
        /// File name from `fetch watchfaces`, or its display name.
        name: String,
        /// Acknowledge that this removes the face from the watch; it cannot be undone here.
        #[arg(long)]
        confirm: bool,
        /// Acknowledge that this model is experimental and uses a verified model's behaviour.
        #[arg(long = "experimental-ok")]
        experimental_ok: bool,
        /// Bluetooth address, for example AA:BB:CC:DD:EE:FF.
        #[arg(long)]
        device: Option<String>,
    },
}

/// Parsed global options for one run.
struct RunOptions {
    json: bool,
    verbose: bool,
    sim: Option<Scenario>,
    sim_model: SimModel,
    replay: Option<std::sync::Arc<huabridge_sim::replay::ReplayStore>>,
    sim_pushes: Vec<(u8, u8)>,
    timeout: Duration,
    switches: ConnectSwitches,
}

impl RunOptions {
    /// The selected backend. `--sim` defaults the address to the virtual watch's.
    ///
    /// `requires_device` is false for `doctor`, `devices` and `scan`, which never name a watch.
    fn backend(
        &self,
        command: &str,
        device: Option<&str>,
        requires_device: bool,
    ) -> Result<Backend, CliError> {
        let timeout = self.timeout;
        if let Some(scenario) = self.sim {
            let address = normalize_address(device.unwrap_or(SIM_ADDRESS));
            return Backend::for_sim(
                self.sim_model,
                scenario,
                self.replay.clone(),
                address,
                timeout,
                self.switches,
                self.sim_pushes.clone(),
            );
        }
        if requires_device && device.is_none() {
            return Err(CliError::usage(format!(
                "{command} requires --device <Bluetooth-address>"
            )));
        }
        if !cfg!(any(target_os = "macos", target_os = "linux")) {
            return Err(CliError::failure(
                "Bluetooth is not yet supported on this platform; use --sim <scenario>",
            ));
        }
        Backend::for_live(
            normalize_address(device.unwrap_or_default()),
            timeout,
            self.switches,
        )
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_trace();
    let json = cli.json;
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Error: the async runtime could not start: {error}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(run(cli)) {
        Ok(status) => status,
        Err(error) => {
            output::print_failure(&error, json);
            ExitCode::from(1)
        }
    }
}

/// Runs one command and returns its exit status.
///
/// Every command but `fetch` uses [`ExitCode::SUCCESS`] on success. `fetch` exits non-zero when
/// every requested area failed, so a script cannot read a summary as a successful sync.
async fn run(cli: Cli) -> Result<ExitCode, CliError> {
    let options = run_options(&cli)?;
    let done = ExitCode::SUCCESS;
    match cli.command {
        Command::Account { action } => {
            if action != "status" {
                return Err(CliError::usage(
                    "account supports only status; set the ID in App settings or HUABRIDGE_USER_ID in .env",
                ));
            }
            commands::account_status(options.json).map(|()| done)
        }
        Command::Credentials { action, device } => {
            commands::credentials(&action, device.as_deref(), options.json).map(|()| done)
        }
        Command::Doctor => {
            let backend = options.backend("doctor", None, false)?;
            commands::doctor(&backend, options.json)
                .await
                .map(|()| done)
        }
        Command::Devices => {
            let backend = options.backend("devices", None, false)?;
            commands::devices(&backend, options.json)
                .await
                .map(|()| done)
        }
        Command::Scan => {
            let backend = options.backend("scan", None, false)?;
            commands::scan(&backend, options.timeout, options.json)
                .await
                .map(|()| done)
        }
        Command::Services { device } => {
            let backend = options.backend("services", device.as_deref(), true)?;
            commands::services(&backend, options.verbose, options.json)
                .await
                .map(|()| done)
        }
        Command::Probe { device, capture } => {
            let backend = options.backend("probe", device.as_deref(), true)?;
            commands::probe(&backend, capture.as_deref(), options.json, options.verbose)
                .await
                .map(|()| done)
        }
        Command::Diagnose {
            device,
            report,
            evidence,
            keep_raw,
            since,
            until,
        } => {
            let mut backend = options.backend("diagnose", device.as_deref(), true)?;
            if let Some(directory) = evidence {
                let args = commands::EvidenceArgs {
                    directory,
                    keep_raw,
                    since,
                    until,
                };
                commands::evidence(&mut backend, &args, options.json).await
            } else {
                commands::diagnose(&mut backend, options.json, report)
                    .await
                    .map(|()| done)
            }
        }
        Command::Pair {
            device,
            confirm_same_account_pair,
        } => {
            let mut backend = options.backend("pair", device.as_deref(), true)?;
            commands::pair(&mut backend, confirm_same_account_pair)
                .await
                .map(|()| done)
        }
        Command::Fetch {
            area,
            device,
            since,
            until,
            out,
            max_records,
            no_workout_samples,
            ecg_samples,
        } => {
            let mut backend = options.backend("fetch", device.as_deref(), true)?;
            let args = commands::FetchArgs {
                area,
                since,
                until,
                out,
                max_records,
                no_workout_samples,
                ecg_samples,
            };
            commands::fetch(&mut backend, &args, options.json).await
        }
        Command::Music { command } => match command {
            MusicCommand::Upload {
                file,
                title,
                artist,
                confirm_upload,
                experimental_ok,
                device,
            } => {
                let mut backend = options.backend("music upload", device.as_deref(), true)?;
                let args = commands::MusicUploadArgs {
                    file,
                    title,
                    artist,
                    confirm_upload,
                    experimental_ok,
                };
                commands::music_upload(&mut backend, &args, options.json)
                    .await
                    .map(|()| done)
            }
            MusicCommand::Delete {
                track_ids,
                playlist_ids,
                yes,
                experimental_ok,
                device,
            } => {
                let mut backend = options.backend("music delete", device.as_deref(), true)?;
                let args = commands::MusicDeleteArgs {
                    track_ids,
                    playlist_ids,
                    yes,
                    experimental_ok,
                };
                commands::music_delete(&mut backend, &args, options.json)
                    .await
                    .map(|()| done)
            }
        },
        Command::Watchfaces { command } => match command {
            WatchfacesCommand::Activate {
                name,
                experimental_ok,
                device,
            } => {
                let mut backend =
                    options.backend("watchfaces activate", device.as_deref(), true)?;
                let args = commands::WatchfaceManageArgs {
                    name,
                    operation: huabridge_proto::codec::watchface::WatchfaceOperation::Activate,
                    confirm: true,
                    experimental_ok,
                };
                commands::watchface_manage(&mut backend, &args, options.json)
                    .await
                    .map(|()| done)
            }
            WatchfacesCommand::Delete {
                name,
                confirm,
                experimental_ok,
                device,
            } => {
                let mut backend = options.backend("watchfaces delete", device.as_deref(), true)?;
                let args = commands::WatchfaceManageArgs {
                    name,
                    operation: huabridge_proto::codec::watchface::WatchfaceOperation::Delete,
                    confirm,
                    experimental_ok,
                };
                commands::watchface_manage(&mut backend, &args, options.json)
                    .await
                    .map(|()| done)
            }
        },
    }
}

/// Builds the global options, validating `--sim` and `--sim-files`.
fn run_options(cli: &Cli) -> Result<RunOptions, CliError> {
    let sim = match &cli.sim {
        Some(name) => Some(Backend::scenario_from_name(name)?),
        None if cli.sim_files.is_some() => Some(Scenario::Default),
        None => None,
    };
    let sim_model = match &cli.sim_model {
        Some(name) => {
            let model = SimModel::from_name(name).ok_or_else(|| {
                CliError::usage(format!(
                    "Unknown simulator model {name}; use watch-fit-4, fit3, fit4pro, fit5, fit5pro \
                     or magicwatch2"
                ))
            })?;
            if sim.is_none() {
                return Err(CliError::usage("--sim-model requires --sim or --sim-files"));
            }
            model
        }
        None => SimModel::WatchFit4,
    };
    let replay = match &cli.sim_files {
        Some(directory) => Some(load_replay(directory)?),
        None => None,
    };
    let sim_pushes = cli
        .sim_push
        .iter()
        .map(|value| parse_sim_push(value))
        .collect::<Result<Vec<_>, _>>()?;
    if !sim_pushes.is_empty() && sim.is_none() {
        return Err(CliError::usage("--sim-push requires --sim or --sim-files"));
    }
    let timeout = match cli.timeout {
        Some(seconds) if seconds > 0.0 && seconds <= 120.0 => Duration::from_secs_f64(seconds),
        Some(_) => {
            return Err(CliError::usage(
                "--timeout requires a number greater than 0 and at most 120 seconds",
            ));
        }
        None => DEFAULT_TIMEOUT,
    };
    let switches = ConnectSwitches {
        submit_account: !cli.no_submit_account,
    };
    Ok(RunOptions {
        json: cli.json,
        verbose: cli.verbose,
        sim,
        sim_model,
        replay,
        sim_pushes,
        timeout,
        switches,
    })
}

/// Parses one `--sim-push SERVICE/COMMAND` value: two hex bytes separated by `/`.
fn parse_sim_push(value: &str) -> Result<(u8, u8), CliError> {
    let Some((service, command)) = value.split_once('/') else {
        return Err(CliError::usage(
            "--sim-push needs SERVICE/COMMAND, for example 34/01 or 37/02",
        ));
    };
    let parse = |part: &str| {
        u8::from_str_radix(part.trim(), 16).map_err(|_| {
            CliError::usage("--sim-push needs two hex bytes, for example 34/01 or 37/02")
        })
    };
    Ok((parse(service)?, parse(command)?))
}

/// Install the requested diagnostic filters.
///
/// Three independent switches: `HUABRIDGE_TRACE=1` installs the full redacted wire trace
/// (per-frame/per-write debug output), `HUABRIDGE_UPLOAD_TIMING=1` installs **only** the upload
/// timing target and `HUABRIDGE_SYNC_TIMING=1` installs **only** the sync timing target. A
/// timing-only run therefore does not enable the per-frame output whose stdio/IPC cost it is
/// trying to measure. Any combination keeps every selected target.
///
/// A `huabridge_config` directive is always installed, so the one-line notice for a pre-rename
/// environment variable or a first-run data migration reaches stderr without turning any
/// diagnostic on.
fn init_trace() {
    let mut directives = vec!["huabridge_config=info".to_owned()];
    if let Some(filter) = trace_filter(
        huabridge_proto::trace::enabled(),
        upload_timing_enabled(),
        sync_timing_enabled(),
    ) {
        directives.push(filter);
    }
    use tracing_subscriber::filter::EnvFilter;
    let filter = EnvFilter::new(directives.join(","));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .try_init();
}

/// The filter directives for the optional diagnostics, or `None` when all are off.
///
/// Kept pure so tests can prove that a timing-only run cannot contain the per-frame modules, and
/// that enabling one timing switch never drops another switch's target.
fn trace_filter(trace: bool, upload_timing: bool, sync_timing: bool) -> Option<String> {
    if !trace && !upload_timing && !sync_timing {
        return None;
    }
    let mut directives = Vec::new();
    if upload_timing {
        directives.push(format!(
            "{}=debug",
            huabridge_session::music_upload::UPLOAD_TIMING_TARGET
        ));
    }
    if sync_timing {
        directives.push(format!(
            "{}=debug",
            huabridge_session::fetch::SYNC_TIMING_TARGET
        ));
    }
    if trace {
        directives.push(
            "huabridge_proto::trace=debug,huabridge_session::channel=debug,\
             huabridge_session::connect=debug,huabridge_session::music_upload=debug,\
             huabridge_session::music_manage=debug,huabridge_session::watchface_manage=debug,\
             huabridge_transport::swift_helper=debug"
                .to_owned(),
        );
    }
    Some(directives.join(","))
}

/// Reads `HUABRIDGE_UPLOAD_TIMING` at the front end, the same rule the session uses.
fn upload_timing_enabled() -> bool {
    huabridge_session::music_upload::upload_timing_enabled()
}

/// Reads `HUABRIDGE_SYNC_TIMING` at the front end, the same rule the session uses.
fn sync_timing_enabled() -> bool {
    huabridge_session::fetch::sync_timing_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(arguments)
    }

    #[test]
    fn every_command_is_declared() {
        for arguments in [
            vec!["huabridge-fit", "doctor"],
            vec!["huabridge-fit", "devices"],
            vec!["huabridge-fit", "scan"],
            vec!["huabridge-fit", "services", "--device", "AA:BB:CC:DD:EE:FF"],
            vec!["huabridge-fit", "probe", "--device", "AA:BB:CC:DD:EE:FF"],
            vec!["huabridge-fit", "diagnose", "--device", "AA:BB:CC:DD:EE:FF"],
            vec![
                "huabridge-fit",
                "pair",
                "--device",
                "AA:BB:CC:DD:EE:FF",
                "--confirm-same-account-pair",
            ],
            vec!["huabridge-fit", "fetch", "activity", "--since", "7d"],
            vec!["huabridge-fit", "credentials", "status"],
            vec!["huabridge-fit", "account", "status"],
        ] {
            parse(&arguments).expect("command parses");
        }
    }

    #[test]
    fn music_upload_takes_a_file_and_the_write_confirmation() {
        let cli = parse(&[
            "huabridge-fit",
            "music",
            "upload",
            "/tmp/glass_harbour.mp3",
            "--title",
            "Glass Harbour",
            "--artist",
            "Neon Ferry",
            "--confirm-upload",
            "--device",
            "AA:BB:CC:DD:EE:FF",
        ])
        .expect("music upload parses");
        match cli.command {
            Command::Music {
                command:
                    MusicCommand::Upload {
                        file,
                        title,
                        artist,
                        confirm_upload,
                        device,
                        ..
                    },
            } => {
                assert_eq!(file, std::path::PathBuf::from("/tmp/glass_harbour.mp3"));
                assert_eq!(title.as_deref(), Some("Glass Harbour"));
                assert_eq!(artist.as_deref(), Some("Neon Ferry"));
                assert!(confirm_upload);
                assert_eq!(device.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
            }
            other => panic!("expected music upload, got {other:?}"),
        }
    }

    #[test]
    fn music_delete_takes_repeatable_ids_and_the_yes_flag() {
        let cli = parse(&[
            "huabridge-fit",
            "music",
            "delete",
            "--track-id",
            "7",
            "--track-id",
            "9",
            "--playlist-id",
            "3",
            "--yes",
            "--device",
            "AA:BB:CC:DD:EE:FF",
        ])
        .expect("music delete parses");
        match cli.command {
            Command::Music {
                command:
                    MusicCommand::Delete {
                        track_ids,
                        playlist_ids,
                        yes,
                        device,
                        ..
                    },
            } => {
                assert_eq!(track_ids, vec![7, 9]);
                assert_eq!(playlist_ids, vec![3]);
                assert!(yes);
                assert_eq!(device.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
            }
            other => panic!("expected music delete, got {other:?}"),
        }
        // The dry run parses too; the command refuses an empty selection itself.
        parse(&["huabridge-fit", "music", "delete"]).expect("empty selection parses");
        // A music id is a u16.
        assert!(parse(&["huabridge-fit", "music", "delete", "--track-id", "70000"]).is_err());
    }

    #[test]
    fn watchfaces_take_a_name_and_delete_needs_its_confirmation() {
        let cli = parse(&[
            "huabridge-fit",
            "watchfaces",
            "activate",
            "face002",
            "--device",
            "AA:BB:CC:DD:EE:FF",
        ])
        .expect("watchfaces activate parses");
        match cli.command {
            Command::Watchfaces {
                command: WatchfacesCommand::Activate { name, device, .. },
            } => {
                assert_eq!(name, "face002");
                assert_eq!(device.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
            }
            other => panic!("expected watchfaces activate, got {other:?}"),
        }

        let cli = parse(&["huabridge-fit", "watchfaces", "delete", "face002"]).expect("parses");
        match cli.command {
            Command::Watchfaces {
                command: WatchfacesCommand::Delete { name, confirm, .. },
            } => {
                assert_eq!(name, "face002");
                assert!(!confirm, "delete without --confirm is a dry refusal");
            }
            other => panic!("expected watchfaces delete, got {other:?}"),
        }

        parse(&[
            "huabridge-fit",
            "watchfaces",
            "delete",
            "face002",
            "--confirm",
        ])
        .expect("watchfaces delete with --confirm parses");
    }

    #[test]
    fn every_watch_write_takes_the_experimental_acknowledgement() {
        let cases = [
            vec![
                "huabridge-fit",
                "music",
                "upload",
                "track.mp3",
                "--experimental-ok",
            ],
            vec![
                "huabridge-fit",
                "music",
                "delete",
                "--yes",
                "--experimental-ok",
            ],
            vec![
                "huabridge-fit",
                "watchfaces",
                "activate",
                "face002",
                "--experimental-ok",
            ],
            vec![
                "huabridge-fit",
                "watchfaces",
                "delete",
                "face002",
                "--confirm",
                "--experimental-ok",
            ],
        ];
        for arguments in cases {
            let cli = parse(&arguments).expect("experimental flag parses");
            match cli.command {
                Command::Music {
                    command:
                        MusicCommand::Upload {
                            experimental_ok, ..
                        },
                }
                | Command::Music {
                    command:
                        MusicCommand::Delete {
                            experimental_ok, ..
                        },
                }
                | Command::Watchfaces {
                    command:
                        WatchfacesCommand::Activate {
                            experimental_ok, ..
                        },
                }
                | Command::Watchfaces {
                    command:
                        WatchfacesCommand::Delete {
                            experimental_ok, ..
                        },
                } => assert!(experimental_ok, "{arguments:?}"),
                other => panic!("unexpected command {other:?}"),
            }
        }
    }

    #[test]
    fn fetch_accepts_every_area_name_and_the_documented_switches() {
        for area in huabridge_proto::policy::Area::ALL {
            let cli = parse(&["huabridge-fit", "fetch", area.name()]).expect("area parses");
            assert!(matches!(cli.command, Command::Fetch { .. }));
        }
        parse(&["huabridge-fit", "fetch", "all"]).expect("all parses");
        parse(&[
            "huabridge-fit",
            "fetch",
            "all",
            "--since",
            "30d",
            "--until",
            "2026-11-01",
            "--max-records",
            "50",
            "--no-workout-samples",
            "--ecg-samples",
            "--out",
            "/tmp/samples",
            "--json",
        ])
        .expect("switches parse");
    }

    #[test]
    fn max_records_is_bounded() {
        assert!(parse(&["huabridge-fit", "fetch", "activity", "--max-records", "0"]).is_err());
        assert!(
            parse(&[
                "huabridge-fit",
                "fetch",
                "activity",
                "--max-records",
                "100001"
            ])
            .is_err()
        );
    }

    #[test]
    fn sim_takes_an_optional_scenario_and_sim_files_implies_the_simulator() {
        let cli = parse(&["huabridge-fit", "doctor", "--sim"]).expect("bare --sim");
        let options = run_options(&cli).expect("options");
        assert_eq!(options.sim, Some(Scenario::Default));

        let cli = parse(&["huabridge-fit", "doctor", "--sim", "first-bind"]).expect("scenario");
        let options = run_options(&cli).expect("options");
        assert_eq!(options.sim, Some(Scenario::FirstBind));

        let cli = parse(&["huabridge-fit", "doctor", "--sim", "nope"]).expect("parses");
        assert!(run_options(&cli).is_err());
    }

    #[test]
    fn the_simulator_can_run_every_command_without_a_device_option() {
        for command in ["doctor", "devices", "scan"] {
            let cli = parse(&["huabridge-fit", command, "--sim", "default"]).expect("parses");
            let options = run_options(&cli).expect("options");
            options
                .backend(command, None, false)
                .expect("sim needs no address");
        }
        // Without --sim the same commands do not need an address either. On a platform without a
        // live transport the only error left is that live Bluetooth is unsupported, never a missing
        // --device.
        let cli = parse(&["huabridge-fit", "doctor"]).expect("parses");
        let options = run_options(&cli).expect("options");
        if let Err(error) = options.backend("doctor", None, false) {
            assert!(
                error.to_string().contains("Bluetooth is not yet supported"),
                "a missing --device must not be the error: {error}"
            );
        }
    }

    #[test]
    fn sim_push_takes_two_hex_bytes_and_requires_the_simulator() {
        assert_eq!(parse_sim_push("34/01").expect("hex"), (0x34, 0x01));
        assert_eq!(parse_sim_push("37/02").expect("hex"), (0x37, 0x02));
        assert!(parse_sim_push("34").is_err());
        assert!(parse_sim_push("34/").is_err());
        assert!(parse_sim_push("zz/01").is_err());

        let cli = parse(&["huabridge-fit", "doctor", "--sim-push", "34/01"]).expect("parses");
        assert!(run_options(&cli).is_err(), "the switch needs --sim");

        let cli = parse(&[
            "huabridge-fit",
            "doctor",
            "--sim",
            "--sim-push",
            "34/01",
            "--sim-push",
            "37/02",
        ])
        .expect("parses");
        assert_eq!(
            run_options(&cli).expect("options").sim_pushes,
            vec![(0x34, 0x01), (0x37, 0x02)]
        );
    }

    #[test]
    fn timeout_is_validated() {
        let cli = parse(&["huabridge-fit", "doctor", "--timeout", "0"]).expect("parses");
        assert!(run_options(&cli).is_err());
        let cli = parse(&["huabridge-fit", "doctor", "--timeout", "121"]).expect("parses");
        assert!(run_options(&cli).is_err());
        let cli = parse(&["huabridge-fit", "doctor", "--timeout", "35"]).expect("parses");
        assert_eq!(run_options(&cli).expect("options").timeout.as_secs(), 35);
    }

    #[test]
    fn the_account_submission_switch_is_explicit_and_per_invocation() {
        let cli = parse(&["huabridge-fit", "diagnose", "--device", "AA:BB:CC:DD:EE:FF"])
            .expect("plain diagnose parses");
        let options = run_options(&cli).expect("options");
        assert_eq!(options.switches, ConnectSwitches::default());
        assert!(options.switches.submit_account, "the default stays on");

        let cli = parse(&[
            "huabridge-fit",
            "diagnose",
            "--device",
            "AA:BB:CC:DD:EE:FF",
            "--no-submit-account",
        ])
        .expect("the diagnostic switch parses");
        let options = run_options(&cli).expect("options");
        assert!(!options.switches.submit_account);
    }

    #[test]
    fn timing_only_installs_no_per_frame_trace_modules() {
        assert_eq!(trace_filter(false, false, false), None);

        let upload = trace_filter(false, true, false).expect("upload timing filter");
        assert_eq!(upload, "huabridge_upload_timing=debug");
        assert!(!upload.contains("huabridge_proto::trace"));
        assert!(!upload.contains("huabridge_session::channel"));
        assert!(!upload.contains("huabridge_transport::swift_helper"));

        let sync = trace_filter(false, false, true).expect("sync timing filter");
        assert_eq!(sync, "huabridge_sync_timing=debug");
        assert!(!sync.contains("huabridge_proto::trace"));
        assert!(!sync.contains("huabridge_session::channel"));
        assert!(!sync.contains("huabridge_transport::swift_helper"));

        let both = trace_filter(false, true, true).expect("both timing filters");
        assert_eq!(
            both,
            "huabridge_upload_timing=debug,huabridge_sync_timing=debug"
        );
        assert!(!both.contains("huabridge_proto::trace"));
    }

    #[test]
    fn the_wire_trace_stays_separately_optional() {
        let trace = trace_filter(true, false, false).expect("trace filter");
        assert!(trace.contains("huabridge_proto::trace=debug"));
        assert!(trace.contains("huabridge_transport::swift_helper=debug"));
        assert!(!trace.contains("huabridge_upload_timing"));
        assert!(!trace.contains("huabridge_sync_timing"));

        let with_upload = trace_filter(true, true, false).expect("trace and upload timing");
        assert!(with_upload.starts_with("huabridge_upload_timing=debug,"));
        assert!(with_upload.contains("huabridge_proto::trace=debug"));

        let with_sync = trace_filter(true, false, true).expect("trace and sync timing");
        assert!(with_sync.starts_with("huabridge_sync_timing=debug,"));
        assert!(with_sync.contains("huabridge_proto::trace=debug"));

        let all = trace_filter(true, true, true).expect("every switch");
        assert!(all.starts_with(
            "huabridge_upload_timing=debug,huabridge_sync_timing=debug,huabridge_proto::trace=debug"
        ));
        assert!(all.contains("huabridge_transport::swift_helper=debug"));
    }

    #[test]
    fn the_live_music_upload_accepts_the_documented_device_placeholder() {
        let cli = parse(&[
            "huabridge-fit",
            "music",
            "upload",
            "track.mp3",
            "--device",
            "AA:BB:CC:DD:EE:FF",
            "--confirm-upload",
        ])
        .expect("music upload with --device parses");
        match cli.command {
            Command::Music {
                command: MusicCommand::Upload { device, .. },
            } => assert_eq!(device.as_deref(), Some("AA:BB:CC:DD:EE:FF")),
            other => panic!("expected music upload, got {other:?}"),
        }
    }
}
