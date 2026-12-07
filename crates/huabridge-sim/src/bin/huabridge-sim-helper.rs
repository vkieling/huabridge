//! `huabridge-sim-helper`: the simulator behind the same NDJSON protocol as the macOS Bluetooth
//! helper (`docs/helper-protocol.md`).
//!
//! In its default mode it plays a virtual Watch Fit 4 (`--model` selects another model): `hello`
//! on start, then one `result` per
//! request with `open`, `write`, `close`, `paired_devices`, `scan`, `services` and `diagnose`
//! answered from the simulator instead of IOBluetooth. `write` feeds the bytes to
//! [`huabridge_sim::engine::SimWatch`] and returns whatever the engine produced as `data` events,
//! chunked for the `slow-link` scenario.
//!
//! `huabridge-sim-helper export --out <dir>` instead writes the conformance suites described in
//! `docs/sim.md` (one per area, in the fixture format).
//!
//! Flags: `--model <name>` (every name in [`huabridge_sim::SimModel::ALL`]), `--scenario <name>`,
//! `--seed <u64>`, `--now <epoch-seconds|RFC3339>`, `--sim-files <dir>`, `--help`.
#![forbid(unsafe_code)]
// The helper writes NDJSON to stdout by contract; the workspace denies the print lints.
#![expect(
    clippy::print_stdout,
    reason = "the helper writes its NDJSON protocol to stdout"
)]

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread::sleep;

use chrono::{DateTime, Utc};

use huabridge_sim::engine::{DEFAULT_NOW_EPOCH, DEFAULT_SEED, SimConfig, SimWatch};
use huabridge_sim::replay::{PRIVACY_NOTICE, ReplayStore};
use huabridge_sim::scenario::SIM_ADDRESS;
use huabridge_sim::transport::SIM_MTU;
use huabridge_sim::{Scenario, SimModel, export};
use huabridge_transport::swift_helper::protocol::{
    self, ClosedEvent, ClosedReason, DataEvent, DeviceInfo, ErrorCode, Event, HUAWEI_SERVICE_UUID,
    HelloEvent, HelperError, PROTOCOL_VERSION, Request, RequestKind, ResultEvent, ServiceInfo,
    WireDeviceKind,
};

/// Platform string the simulator reports in `hello`.
const PLATFORM: &str = "huabridge-sim";
/// RFCOMM channel the simulated service record advertises.
const SIM_CHANNEL: u8 = 16;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let export_mode = args.first().is_some_and(|argument| argument == "export");
    if export_mode {
        args.remove(0);
    }
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        print!("{}", usage());
        return Ok(());
    }
    let mut flags = Flags::default();
    let mut out: Option<PathBuf> = None;
    let mut replay_directory: Option<PathBuf> = None;
    let mut arguments = args.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--model" => {
                let value = next_value(&mut arguments, "--model")?;
                flags.model =
                    SimModel::from_name(&value).ok_or_else(|| format!("unknown model: {value}"))?;
            }
            "--scenario" => {
                let value = next_value(&mut arguments, "--scenario")?;
                flags.scenario = Scenario::from_name(&value)
                    .ok_or_else(|| format!("unknown scenario: {value}"))?;
            }
            "--seed" => {
                let value = next_value(&mut arguments, "--seed")?;
                flags.seed = value.parse().map_err(|_| "--seed needs a number")?;
            }
            "--now" => {
                let value = next_value(&mut arguments, "--now")?;
                flags.now = parse_now(&value)?;
            }
            "--sim-files" => {
                replay_directory = Some(PathBuf::from(next_value(&mut arguments, "--sim-files")?));
            }
            "--out" => out = Some(PathBuf::from(next_value(&mut arguments, "--out")?)),
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }

    if export_mode {
        if replay_directory.is_some() {
            return Err("export does not take --sim-files".into());
        }
        let out = out.ok_or("export needs --out <dir>")?;
        let config = flags.config();
        let report = export::write(&config, &out)?;
        let _ = writeln!(
            io::stderr(),
            "exported {} files ({} cases) to {}",
            report.files.len(),
            report.cases,
            out.display()
        );
        return Ok(());
    }

    if let Some(directory) = replay_directory {
        flags.replay = Some(Arc::new(ReplayStore::load(directory)?));
        // The user asked for their own data; say once that it must stay private, and nothing else.
        let _ = writeln!(io::stderr(), "{PRIVACY_NOTICE}");
    }

    run_helper(flags)
}

fn usage() -> String {
    let models: Vec<&str> = SimModel::ALL.iter().map(|model| model.name()).collect();
    let default = SimModel::default().name();
    let mut text = format!(
        "huabridge-sim-helper: virtual Huawei watch behind the NDJSON helper protocol\n\n\
         usage: huabridge-sim-helper [--model <name>] [--scenario <name>] [--seed <u64>] [--now <epoch|RFC3339>]\n\
         \x20      huabridge-sim-helper [--model <name>] [--scenario <name>] [--seed <u64>] [--now <epoch|RFC3339>] --sim-files <dir>\n\
         \x20      huabridge-sim-helper export --out <dir> [--model <name>] [--scenario <name>] [--seed <u64>] [--now <epoch|RFC3339>]\n\n\
         --model selects the simulated watch:\n\
         \x20 {}\n\
         {default} is the default, the verified development watch; the Fit family variants reuse\n\
         the Fit 4 protocol under their own experimental identity, and MagicWatch 2 plays\n\
         plaintext transactions with a smaller capability set.\n\
         --sim-files serves one fetch run's raw/ files (meta.json plus raw/*.bin, or raw/ itself)\n\
         instead of the generated files. That data is private: never share or commit it.\n\n\
         scenarios:\n",
        models.join(", ")
    );
    for scenario in huabridge_sim::scenario::ALL {
        text.push_str(&format!(
            "  {:<12} {}\n",
            scenario.name(),
            scenario.description()
        ));
    }
    text
}

fn next_value(
    arguments: &mut impl Iterator<Item = String>,
    flag: &str,
) -> Result<String, Box<dyn Error>> {
    arguments
        .next()
        .ok_or_else(|| format!("{flag} needs a value").into())
}

fn parse_now(value: &str) -> Result<DateTime<Utc>, Box<dyn Error>> {
    if let Ok(seconds) = value.parse::<i64>() {
        return DateTime::from_timestamp(seconds, 0)
            .ok_or_else(|| format!("--now is out of range: {value}").into());
    }
    Ok(DateTime::parse_from_rfc3339(value)
        .map_err(|_| "--now needs epoch seconds or an RFC 3339 timestamp")?
        .with_timezone(&Utc))
}

/// Command-line configuration shared by both modes.
#[derive(Debug, Clone)]
struct Flags {
    model: SimModel,
    scenario: Scenario,
    seed: u64,
    now: DateTime<Utc>,
    replay: Option<Arc<ReplayStore>>,
}

impl Default for Flags {
    fn default() -> Self {
        Self {
            model: SimModel::WatchFit4,
            scenario: Scenario::Default,
            seed: DEFAULT_SEED,
            now: DateTime::from_timestamp(DEFAULT_NOW_EPOCH, 0).unwrap_or_default(),
            replay: None,
        }
    }
}

impl Flags {
    fn config(&self) -> SimConfig {
        let config = SimConfig::for_scenario(self.scenario)
            .with_model(self.model)
            .with_seed(self.seed)
            .with_now(self.now);
        match &self.replay {
            Some(replay) => config.with_replay(Arc::clone(replay)),
            None => config,
        }
    }
}

fn run_helper(flags: Flags) -> Result<(), Box<dyn Error>> {
    let mut helper = Helper { flags, watch: None };
    helper.emit(&Event::Hello(HelloEvent {
        version: PROTOCOL_VERSION,
        platform: PLATFORM.to_owned(),
    }))?;

    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match protocol::decode_request(&line) {
            Ok(request) => helper.handle(request)?,
            Err(_) => helper.bad_request()?,
        }
    }
    // stdin EOF closes the channel and exits with status 0 (`docs/helper-protocol.md`).
    Ok(())
}

struct Helper {
    flags: Flags,
    watch: Option<SimWatch>,
}

impl Helper {
    fn handle(&mut self, request: Request) -> Result<(), Box<dyn Error>> {
        let id = request.id;
        match request.kind {
            RequestKind::Diagnose { address: _ } => {
                let mut result = ok_result(id);
                result.diagnosis = Some(diagnosis());
                self.emit(&Event::Result(result))
            }
            RequestKind::PairedDevices | RequestKind::Scan { .. } => {
                let mut result = ok_result(id);
                result.devices = Some(vec![self.device()]);
                self.emit(&Event::Result(result))
            }
            RequestKind::Services {
                address: _,
                timeout_ms: _,
            } => {
                let mut result = ok_result(id);
                result.services = Some(vec![ServiceInfo {
                    uuid: HUAWEI_SERVICE_UUID.to_owned(),
                    name: Some("Huawei Service".to_owned()),
                    rfcomm_channel: Some(SIM_CHANNEL),
                }]);
                self.emit(&Event::Result(result))
            }
            RequestKind::Bond {
                address: _,
                timeout_ms: _,
            } => {
                let mut result = ok_result(id);
                result.bonded = Some(true);
                // The simulated watch is always bonded with this machine.
                result.already_paired = Some(true);
                self.emit(&Event::Result(result))
            }
            RequestKind::Open {
                address: _,
                uuid: _,
                channel: _,
                timeout_ms: _,
            } => {
                self.watch = Some(SimWatch::new(self.flags.config()));
                let mut result = ok_result(id);
                result.mtu = Some(SIM_MTU);
                self.emit(&Event::Result(result))
            }
            RequestKind::Write {
                bytes,
                timeout_ms: _,
            } => {
                let Some(watch) = self.watch.as_mut() else {
                    return self.fail(id, ErrorCode::NotOpen, "no channel is open");
                };
                let outcome = watch.receive(bytes.as_slice());
                self.emit(&Event::Result(ok_result(id)))?;
                match outcome {
                    Ok(outcome) => {
                        self.emit_data(&outcome.bytes)?;
                        if outcome.closed {
                            self.watch = None;
                            self.emit(&Event::Closed(ClosedEvent {
                                reason: ClosedReason::Remote,
                            }))?;
                        }
                        Ok(())
                    }
                    Err(_) => {
                        self.watch = None;
                        self.emit(&Event::Closed(ClosedEvent {
                            reason: ClosedReason::Error,
                        }))?;
                        Ok(())
                    }
                }
            }
            RequestKind::Close => {
                self.watch = None;
                self.emit(&Event::Result(ok_result(id)))?;
                self.emit(&Event::Closed(ClosedEvent {
                    reason: ClosedReason::Local,
                }))
            }
        }
    }

    /// Splits one engine reply batch into `data` events, with the slow-link scenario's delay.
    fn emit_data(&self, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
        let Some((chunk_size, delay)) = self.flags.scenario.helper_chunks() else {
            if !bytes.is_empty() {
                self.emit(&Event::Data(DataEvent {
                    bytes: protocol::Payload::new(bytes.to_vec()),
                }))?;
            }
            return Ok(());
        };
        let chunk_size = chunk_size.max(1);
        let chunks: Vec<&[u8]> = bytes.chunks(chunk_size).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            if index > 0 {
                sleep(delay);
            }
            self.emit(&Event::Data(DataEvent {
                bytes: protocol::Payload::new(chunk.to_vec()),
            }))?;
        }
        Ok(())
    }

    fn device(&self) -> DeviceInfo {
        DeviceInfo {
            address: SIM_ADDRESS.to_owned(),
            name: Some(
                self.flags
                    .model
                    .device_name_for(self.flags.scenario)
                    .to_owned(),
            ),
            kind: WireDeviceKind::Classic,
        }
    }

    fn fail(&self, id: u64, code: ErrorCode, message: &str) -> Result<(), Box<dyn Error>> {
        self.emit(&Event::Result(ResultEvent {
            id,
            ok: false,
            error: Some(HelperError {
                code,
                message: Some(message.to_owned()),
            }),
            diagnosis: None,
            devices: None,
            services: None,
            mtu: None,
            bonded: None,
            already_paired: None,
            timing: None,
        }))
    }

    /// Answers a line whose request or id could not be read, as the protocol requires.
    fn bad_request(&self) -> Result<(), Box<dyn Error>> {
        self.fail(0, ErrorCode::BadRequest, "unattributable request line")
    }

    fn emit(&self, event: &Event) -> Result<(), Box<dyn Error>> {
        let line = protocol::encode_line(event)?;
        let mut stdout = io::stdout().lock();
        stdout.write_all(line.as_bytes())?;
        stdout.flush()?;
        Ok(())
    }
}

fn ok_result(id: u64) -> ResultEvent {
    ResultEvent {
        id,
        ok: true,
        error: None,
        diagnosis: None,
        devices: None,
        services: None,
        mtu: None,
        bonded: None,
        already_paired: None,
        timing: None,
    }
}

/// Radio-free diagnosis, all values synthetic and obviously fake.
fn diagnosis() -> serde_json::Map<String, serde_json::Value> {
    let mut diagnosis = serde_json::Map::new();
    diagnosis.insert(
        "bluetoothAuthorization".to_owned(),
        serde_json::Value::from("allowedAlways"),
    );
    diagnosis.insert(
        "controllerPowered".to_owned(),
        serde_json::Value::from(true),
    );
    diagnosis.insert("pairedDeviceCount".to_owned(), serde_json::Value::from(1));
    diagnosis.insert(
        "foundInPairedDevices".to_owned(),
        serde_json::Value::from(true),
    );
    diagnosis.insert("isPaired".to_owned(), serde_json::Value::from(true));
    diagnosis.insert("isConnected".to_owned(), serde_json::Value::from(false));
    diagnosis.insert(
        "classOfDevice".to_owned(),
        serde_json::Value::from("0x000000"),
    );
    diagnosis.insert("cachedServiceCount".to_owned(), serde_json::Value::from(1));
    diagnosis.insert(
        "cachedServiceNames".to_owned(),
        serde_json::Value::from(vec!["Huawei Service"]),
    );
    diagnosis.insert(
        "cachedHuaweiRecord".to_owned(),
        serde_json::Value::from(true),
    );
    diagnosis.insert(
        "cachedHuaweiRFCOMMChannel".to_owned(),
        serde_json::Value::from(SIM_CHANNEL),
    );
    diagnosis.insert("deviceObject".to_owned(), serde_json::Value::from(true));
    diagnosis
}
