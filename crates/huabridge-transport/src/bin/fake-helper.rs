//! Test-only stand-in for the Swift `huabridge-bt-helper`.
//!
//! Speaks `docs/helper-protocol.md` on stdio and can be told through its arguments to misbehave,
//! so the Rust client's handshake, correlation, data routing and error paths are exercised
//! offline. It never touches Bluetooth and returns only obviously fake devices and addresses.
//!
//! Flags: `--no-hello`, `--version <n>`, `--malformed-line`, `--fail-open`, `--crash-after-open`,
//! `--close-after-open`, `--hang-open <ms>`, `--slow-data <ms>`, `--no-echo`, `--no-close-event`,
//! `--permission-denied`, `--not-found` and `--write-timing <command_us>:<fragment_us>:<fragments>`.
//!
//! `--write-timing` models the opt-in metrics the macOS helper attaches to a successful `write`
//! result; it exists so the client's parsing and aggregation are tested without a watch.
//!
//! `--hang-open` models an IOBluetooth open that completes late: the helper holds the `open` request
//! while its channel is already connected, so a host that gave up on it must terminate the process
//! before that open can be reported and hold the RFCOMM channel.
#![forbid(unsafe_code)]

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use huabridge_transport::swift_helper::protocol::{
    self, ClosedEvent, ClosedReason, DataEvent, DeviceInfo, ErrorCode, Event, HUAWEI_SERVICE_UUID,
    HelloEvent, HelperError, PROTOCOL_VERSION, Request, RequestKind, ResultEvent, ServiceInfo,
    WireDeviceKind, WriteTiming,
};

const FAKE_ADDRESS: &str = "AA:BB:CC:DD:EE:FF";
const FAKE_DEVICE_NAME: &str = "HUAWEI WATCH FIT 4";
const FAKE_MTU: u16 = 244;

fn main() -> ExitCode {
    let flags = match Flags::parse(std::env::args().skip(1)) {
        Ok(flags) => flags,
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            return ExitCode::from(2);
        }
    };
    match run(flags) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::from(2)
        }
    }
}

struct Flags {
    hello: bool,
    version: u32,
    malformed_line: bool,
    fail_open: bool,
    crash_after_open: bool,
    close_after_open: bool,
    hang_open: Option<Duration>,
    slow_data: Option<Duration>,
    echo: bool,
    close_event: bool,
    permission_denied: bool,
    not_found: bool,
    write_timing: Option<WriteTiming>,
}

impl Default for Flags {
    fn default() -> Self {
        Self {
            hello: true,
            version: PROTOCOL_VERSION,
            malformed_line: false,
            fail_open: false,
            crash_after_open: false,
            close_after_open: false,
            hang_open: None,
            slow_data: None,
            echo: true,
            close_event: true,
            permission_denied: false,
            not_found: false,
            write_timing: None,
        }
    }
}

impl Flags {
    fn parse<I: Iterator<Item = String>>(mut args: I) -> Result<Self, String> {
        let mut flags = Self::default();
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--no-hello" => flags.hello = false,
                "--version" => {
                    let value = args
                        .next()
                        .ok_or_else(|| "--version needs a number".to_owned())?;
                    flags.version = value
                        .parse()
                        .map_err(|_| "--version needs a number".to_owned())?;
                }
                "--malformed-line" => flags.malformed_line = true,
                "--fail-open" => flags.fail_open = true,
                "--crash-after-open" => flags.crash_after_open = true,
                "--close-after-open" => flags.close_after_open = true,
                "--hang-open" => {
                    let value = args
                        .next()
                        .ok_or_else(|| "--hang-open needs milliseconds".to_owned())?;
                    let millis: u64 = value
                        .parse()
                        .map_err(|_| "--hang-open needs milliseconds".to_owned())?;
                    flags.hang_open = Some(Duration::from_millis(millis));
                }
                "--slow-data" => {
                    let value = args
                        .next()
                        .ok_or_else(|| "--slow-data needs milliseconds".to_owned())?;
                    let millis: u64 = value
                        .parse()
                        .map_err(|_| "--slow-data needs milliseconds".to_owned())?;
                    flags.slow_data = Some(Duration::from_millis(millis));
                }
                "--no-echo" => flags.echo = false,
                "--no-close-event" => flags.close_event = false,
                "--permission-denied" => flags.permission_denied = true,
                "--not-found" => flags.not_found = true,
                "--write-timing" => {
                    let value = args.next().ok_or_else(|| {
                        "--write-timing needs command_us:fragment_us:fragments".to_owned()
                    })?;
                    let (command, rest) = value.split_once(':').ok_or_else(|| {
                        "--write-timing needs command_us:fragment_us:fragments".to_owned()
                    })?;
                    let (fragment, fragments) = rest.split_once(':').ok_or_else(|| {
                        "--write-timing needs command_us:fragment_us:fragments".to_owned()
                    })?;
                    flags.write_timing =
                        Some(WriteTiming {
                            command_us: Some(command.parse().map_err(|_| {
                                "--write-timing command_us is not a number".to_owned()
                            })?),
                            fragment_us: Some(fragment.parse().map_err(|_| {
                                "--write-timing fragment_us is not a number".to_owned()
                            })?),
                            fragments: Some(fragments.parse().map_err(|_| {
                                "--write-timing fragments is not a number".to_owned()
                            })?),
                        });
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(flags)
    }
}

fn run(flags: Flags) -> Result<(), Box<dyn Error>> {
    let mut helper = FakeHelper { flags, open: false };

    if helper.flags.hello {
        helper.emit(&Event::Hello(HelloEvent {
            version: helper.flags.version,
            platform: "macos".to_owned(),
        }))?;
    }
    if helper.flags.malformed_line {
        helper.emit_raw("this is not a helper event\n")?;
    }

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
    Ok(())
}

struct FakeHelper {
    flags: Flags,
    open: bool,
}

impl FakeHelper {
    fn handle(&mut self, request: Request) -> Result<(), Box<dyn Error>> {
        let id = request.id;
        match request.kind {
            RequestKind::Diagnose { address: _ } => {
                let mut result = ok_result(id);
                result.diagnosis = Some(diagnosis());
                self.emit(&Event::Result(result))
            }
            RequestKind::PairedDevices => {
                if self.flags.permission_denied {
                    return self.fail(id, ErrorCode::PermissionDenied, "fake permission denial");
                }
                let mut result = ok_result(id);
                result.devices = Some(fake_devices());
                self.emit(&Event::Result(result))
            }
            RequestKind::Scan { timeout_ms: _ } => {
                if self.flags.permission_denied {
                    return self.fail(id, ErrorCode::PermissionDenied, "fake permission denial");
                }
                let mut result = ok_result(id);
                result.devices = Some(fake_devices());
                self.emit(&Event::Result(result))
            }
            RequestKind::Services {
                address: _,
                timeout_ms: _,
            } => {
                if self.flags.not_found {
                    return self.fail(id, ErrorCode::NotFound, "fake device not found");
                }
                let mut result = ok_result(id);
                result.services = Some(fake_services());
                self.emit(&Event::Result(result))
            }
            RequestKind::Bond {
                address: _,
                timeout_ms: _,
            } => {
                // The fake helper owns no radio, so every device is already bonded here.
                let mut result = ok_result(id);
                result.bonded = Some(true);
                result.already_paired = Some(true);
                self.emit(&Event::Result(result))
            }
            RequestKind::Open {
                address: _,
                uuid: _,
                channel: _,
                timeout_ms: _,
            } => {
                if self.flags.fail_open {
                    return self.fail(id, ErrorCode::OpenFailed, "fake open failure");
                }
                if let Some(delay) = self.flags.hang_open {
                    // The channel is connected but the result is held back, like an IOBluetooth
                    // callback that arrives after the host's deadline.
                    self.open = true;
                    sleep(delay);
                }
                let mut result = ok_result(id);
                result.mtu = Some(FAKE_MTU);
                self.open = true;
                self.emit(&Event::Result(result))?;
                if self.flags.crash_after_open {
                    std::process::exit(3);
                }
                if self.flags.close_after_open {
                    self.open = false;
                    self.emit(&Event::Closed(ClosedEvent {
                        reason: ClosedReason::Remote,
                    }))?;
                }
                Ok(())
            }
            RequestKind::Write {
                bytes,
                timeout_ms: _,
            } => {
                if !self.open {
                    return self.fail(id, ErrorCode::NotOpen, "no channel is open");
                }
                let mut result = ok_result(id);
                result.timing = self.flags.write_timing;
                self.emit(&Event::Result(result))?;
                if !self.flags.echo {
                    return Ok(());
                }
                if let Some(delay) = self.flags.slow_data {
                    sleep(delay);
                }
                self.emit(&Event::Data(DataEvent { bytes }))
            }
            RequestKind::Close => {
                // Idempotent: a close with no channel still succeeds and reports a local close.
                self.open = false;
                self.emit(&Event::Result(ok_result(id)))?;
                if self.flags.close_event {
                    self.emit(&Event::Closed(ClosedEvent {
                        reason: ClosedReason::Local,
                    }))?;
                }
                Ok(())
            }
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

    /// Answers a line whose request (or id) could not be read, as the protocol requires.
    fn bad_request(&self) -> Result<(), Box<dyn Error>> {
        self.fail(0, ErrorCode::BadRequest, "unattributable request line")
    }

    fn emit(&self, event: &Event) -> Result<(), Box<dyn Error>> {
        let line = protocol::encode_line(event)?;
        self.emit_raw(&line)
    }

    fn emit_raw(&self, line: &str) -> Result<(), Box<dyn Error>> {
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

fn fake_devices() -> Vec<DeviceInfo> {
    vec![DeviceInfo {
        address: FAKE_ADDRESS.to_owned(),
        name: Some(FAKE_DEVICE_NAME.to_owned()),
        kind: WireDeviceKind::Classic,
    }]
}

fn fake_services() -> Vec<ServiceInfo> {
    vec![ServiceInfo {
        uuid: HUAWEI_SERVICE_UUID.to_owned(),
        name: Some("Huawei Service".to_owned()),
        rfcomm_channel: Some(5),
    }]
}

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
    diagnosis.insert("deviceObject".to_owned(), serde_json::Value::from(true));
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
        serde_json::Value::from(5),
    );
    diagnosis
}
