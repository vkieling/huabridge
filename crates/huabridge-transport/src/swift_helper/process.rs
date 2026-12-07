//! Helper child process, stdin/stdout plumbing and event routing.
//!
//! The Swift `huabridge-bt-helper` owns IOBluetooth; this module owns its lifetime and the
//! NDJSON client side of `docs/helper-protocol.md`. One [`SwiftHelper`] is one child process and
//! one open channel at a time. [`SwiftHelperTransport`] is the byte link used by the session
//! layer, [`SwiftHelperDiscovery`] the device/SDP view used by the CLI and the desktop app.
//!
//! Diagnostics never include addresses or payload bytes: trace fields are byte counts and event
//! kinds only, and the helper's stderr is kept in a bounded tail that is returned to the caller
//! rather than printed.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};
use tracing::debug;

use crate::swift_helper::protocol::{
    self, DeviceInfo, ErrorCode, Event, HUAWEI_SERVICE_UUID, HelloEvent, HelperError,
    PROTOCOL_VERSION, Payload, Request, RequestKind, ResultEvent, ServiceInfo, WriteTiming,
};
use crate::{DeviceKind, DeviceRef, Discovery, ServiceRecord, Transport, TransportError};

/// Name of the helper executable inside the app bundle or next to the CLI.
pub const HELPER_BINARY: &str = "huabridge-bt-helper";

/// Environment variable that overrides helper discovery.
pub const HELPER_ENV: &str = huabridge_config::env::HUABRIDGE_BT_HELPER;

/// Default time the helper gets to print its `hello` event.
pub const DEFAULT_HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// Default time a request other than scan/open gets to produce its `result`.
pub const DEFAULT_RESULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Extra time a scan/open request gets on top of the deadline it passes to the helper.
const REQUEST_TIMEOUT_MARGIN: Duration = Duration::from_secs(5);

/// Deadline the helper gets for an explicit bond, on top of [`REQUEST_TIMEOUT_MARGIN`].
///
/// The helper's own default is 30 s: bonding waits for the user to confirm on the watch.
const BOND_TIMEOUT: Duration = Duration::from_secs(30);

/// Time `close()` waits for the helper's `closed` event after the `result`.
const CLOSE_EVENT_TIMEOUT: Duration = Duration::from_secs(2);

/// Time a terminated helper gets to exit before the transport stops waiting for it.
///
/// A helper that ignores `SIGKILL` cannot happen on macOS; the timeout only keeps a wedged child
/// from blocking a `fetch` run. The child is killed again by `kill_on_drop` if it ever outlives this
/// wait.
const TERMINATE_TIMEOUT: Duration = Duration::from_secs(3);

/// How much helper stderr is kept for diagnostics.
const STDERR_TAIL_LIMIT: usize = 4096;

/// Options for [`SwiftHelper::spawn_with`].
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// How long to wait for the `hello` event.
    pub hello_timeout: Duration,
}

impl Default for SpawnOptions {
    fn default() -> Self {
        Self {
            hello_timeout: DEFAULT_HELLO_TIMEOUT,
        }
    }
}

/// How to open the RFCOMM channel behind a [`SwiftHelperTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenOptions {
    /// Device address, exactly as the helper should resolve it.
    pub address: String,
    /// Service UUID. Defaults to the Huawei RFCOMM service.
    pub uuid: String,
    /// Explicit channel, skipping SDP channel discovery.
    pub channel: Option<u8>,
    /// Deadline for SDP and RFCOMM opening, passed to the helper.
    pub timeout: Duration,
    /// Extra time the host waits beyond [`OpenOptions::timeout`] before it gives up.
    ///
    /// [`REQUEST_TIMEOUT_MARGIN`] covers a helper that reports its own deadline late. Tests shorten
    /// it so a timed-out open does not cost five seconds.
    pub host_margin: Duration,
}

impl OpenOptions {
    /// Options for the Huawei service on `address`.
    pub fn new(address: impl Into<String>, timeout: Duration) -> Self {
        Self {
            address: address.into(),
            uuid: HUAWEI_SERVICE_UUID.to_owned(),
            channel: None,
            timeout,
            host_margin: REQUEST_TIMEOUT_MARGIN,
        }
    }

    /// Overrides the extra time the host waits after the helper's own deadline.
    #[must_use]
    pub fn with_host_margin(mut self, margin: Duration) -> Self {
        self.host_margin = margin;
        self
    }
}

/// Resolves the helper path: `HUABRIDGE_BT_HELPER`, then beside the current executable, then
/// `Contents/MacOS/` of the enclosing `.app` bundle.
///
/// The helper itself is built by `macos/scripts/build-helper.sh` and bundled by the CLI and
/// desktop packaging scripts.
pub fn resolve_helper_path() -> Result<PathBuf, TransportError> {
    let override_path = huabridge_config::env::var(HELPER_ENV);
    let current_exe = std::env::current_exe().map_err(|error| {
        TransportError::Failed(format!("cannot locate this executable: {error}"))
    })?;
    resolve_helper_path_from(override_path.as_deref(), &current_exe)
}

fn resolve_helper_path_from(
    override_path: Option<&OsStr>,
    current_exe: &Path,
) -> Result<PathBuf, TransportError> {
    if let Some(path) = override_path {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(TransportError::NotFound(format!(
            "{HELPER_ENV} does not point at a file"
        )));
    }

    if let Some(directory) = current_exe.parent() {
        let candidate = directory.join(HELPER_BINARY);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    for ancestor in current_exe.ancestors() {
        if ancestor
            .extension()
            .is_some_and(|extension| extension == "app")
        {
            let candidate = ancestor.join("Contents").join("MacOS").join(HELPER_BINARY);
            if candidate.is_file() {
                return Ok(candidate);
            }
            break;
        }
    }

    Err(TransportError::NotFound(format!(
        "{HELPER_BINARY} was not found next to the executable; set {HELPER_ENV} to its path"
    )))
}

/// Shared state between the child, its reader tasks, the transport and discovery.
struct Client {
    stdin: tokio::sync::Mutex<ChildStdin>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<ResultEvent>>>,
    data: Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>,
    closed: Mutex<Option<oneshot::Sender<()>>>,
    hello: Mutex<Option<oneshot::Sender<HelloEvent>>>,
    fault: Mutex<Option<TransportError>>,
    stderr_tail: Mutex<Vec<u8>>,
    write_timing: Mutex<WriteTimingTotals>,
}

/// Bounded aggregate of the optional helper write timings for one connection.
///
/// The helper attaches [`WriteTiming`] to a successful `write` result only when
/// `HUABRIDGE_UPLOAD_TIMING=1` is set in its environment. This covers **every successful write**
/// on the connection (auth, setup, data and metadata), not just `28/06`; the Rust side records the
/// same all-write scope in [`RustWriteAwaitTotals`]. This client keeps the sums and the maximum and
/// logs them once when the channel closes, so a per-fragment trace stays quiet.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct WriteTimingTotals {
    /// Successful write results that carried timing (one sample per write).
    samples: u64,
    /// Sum of the helper's handling-to-completion durations, in microseconds.
    command_us: u64,
    /// Longest single handling-to-completion duration, in microseconds.
    command_max_us: u64,
    /// Sum of the first-fragment-to-last-completion durations, in microseconds.
    fragment_us: u64,
    /// Sum of the RFCOMM fragments those writes were split into.
    fragments: u64,
}

impl WriteTimingTotals {
    /// Adds one helper timing object; absent fields are left out, never treated as zero.
    fn record(&mut self, timing: &WriteTiming) {
        if timing.is_empty() {
            return;
        }
        self.samples = self.samples.saturating_add(1);
        if let Some(command) = timing.command_us {
            self.command_us = self.command_us.saturating_add(command);
            self.command_max_us = self.command_max_us.max(command);
        }
        if let Some(fragment) = timing.fragment_us {
            self.fragment_us = self.fragment_us.saturating_add(fragment);
        }
        if let Some(fragments) = timing.fragments {
            self.fragments = self.fragments.saturating_add(u64::from(fragments));
        }
    }

    /// Milliseconds of a microsecond sum, for the one summary line.
    fn millis(micros: u64) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "microseconds are shown as a millisecond float"
        )]
        {
            micros as f64 / 1_000.0
        }
    }
}

/// All-write Rust await totals for one transport, matching the helper's all-write scope.
///
/// One sample is one [`Transport::write`] call, whether it succeeded or failed. The successful
/// total is the one comparable with the helper's successful-write `command_us`/`fragment_us`
/// samples; failed writes never carry helper timings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct RustWriteAwaitTotals {
    /// Every `write` call made through this transport.
    writes: u64,
    /// Calls whose helper result was `ok: true`.
    ok: u64,
    /// Calls that failed or timed out; never part of `ok_total_us`.
    failed: u64,
    /// Sum of the successful `write` awaits, in microseconds.
    ok_total_us: u64,
    /// Longest successful `write` await, in microseconds.
    ok_max_us: u64,
}

impl RustWriteAwaitTotals {
    /// Adds one finished write await.
    fn record(&mut self, elapsed: Duration, ok: bool) {
        self.writes = self.writes.saturating_add(1);
        if !ok {
            self.failed = self.failed.saturating_add(1);
            return;
        }
        let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        self.ok = self.ok.saturating_add(1);
        self.ok_total_us = self.ok_total_us.saturating_add(micros);
        self.ok_max_us = self.ok_max_us.max(micros);
    }
}

impl Client {
    fn new(stdin: ChildStdin) -> Self {
        Self {
            stdin: tokio::sync::Mutex::new(stdin),
            next_id: AtomicU64::new(0),
            pending: Mutex::new(HashMap::new()),
            data: Mutex::new(None),
            closed: Mutex::new(None),
            hello: Mutex::new(None),
            fault: Mutex::new(None),
            stderr_tail: Mutex::new(Vec::new()),
            write_timing: Mutex::new(WriteTimingTotals::default()),
        }
    }

    async fn stdin(&self) -> tokio::sync::MutexGuard<'_, ChildStdin> {
        self.stdin.lock().await
    }

    fn current_fault(&self) -> Option<TransportError> {
        lock(&self.fault).clone()
    }

    /// The optional helper write timings seen on this connection.
    fn write_timing_totals(&self) -> WriteTimingTotals {
        *lock(&self.write_timing)
    }

    /// Records one helper write timing object, if the helper sent one.
    fn record_write_timing(&self, timing: &WriteTiming) {
        lock(&self.write_timing).record(timing);
    }

    /// Records the first fault and wakes every waiter. Later faults do not overwrite the first
    /// one, so the caller sees the cause that actually stopped the helper.
    fn fail(&self, error: TransportError) {
        {
            let mut fault = lock(&self.fault);
            if fault.is_none() {
                *fault = Some(error);
            }
        }
        lock(&self.pending).clear();
        lock(&self.data).take();
        if let Some(sender) = lock(&self.closed).take() {
            let _ = sender.send(());
        }
        lock(&self.hello).take();
    }

    async fn request(
        &self,
        kind: RequestKind,
        timeout: Duration,
    ) -> Result<ResultEvent, TransportError> {
        if let Some(fault) = self.current_fault() {
            return Err(fault);
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = oneshot::channel();
        lock(&self.pending).insert(id, sender);

        let request = Request { id, kind };
        let line = match protocol::encode_line(&request) {
            Ok(line) => line,
            Err(error) => {
                lock(&self.pending).remove(&id);
                return Err(TransportError::Failed(format!(
                    "cannot encode a helper request: {error}"
                )));
            }
        };

        {
            let mut stdin = self.stdin().await;
            if let Err(error) = stdin.write_all(line.as_bytes()).await {
                lock(&self.pending).remove(&id);
                let error = TransportError::Failed(format!(
                    "cannot write to the Bluetooth helper: {error}"
                ));
                self.fail(error.clone());
                return Err(error);
            }
            if let Err(error) = stdin.flush().await {
                lock(&self.pending).remove(&id);
                let error =
                    TransportError::Failed(format!("cannot flush the Bluetooth helper: {error}"));
                self.fail(error.clone());
                return Err(error);
            }
        }
        debug!(
            request = request.kind.kind_name(),
            request_id = id,
            "helper request"
        );

        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) if result.ok => Ok(result),
            Ok(Ok(result)) => Err(map_helper_error(result.error.as_ref())),
            Ok(Err(_)) => Err(self
                .current_fault()
                .unwrap_or_else(|| TransportError::Failed("helper exited".to_owned()))),
            Err(_) => {
                lock(&self.pending).remove(&id);
                Err(TransportError::Timeout)
            }
        }
    }
}

impl RequestKind {
    /// Short name used in trace output; never includes addresses or payloads.
    fn kind_name(&self) -> &'static str {
        match self {
            Self::Diagnose { .. } => "diagnose",
            Self::PairedDevices => "paired_devices",
            Self::Scan { .. } => "scan",
            Self::Services { .. } => "services",
            Self::Bond { .. } => "bond",
            Self::Open { .. } => "open",
            Self::Write { .. } => "write",
            Self::Close => "close",
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Translates a helper error into the transport error the session layer understands.
fn map_helper_error(error: Option<&HelperError>) -> TransportError {
    let code = error.map(|error| error.code.clone());
    let message = error
        .and_then(|error| error.message.clone())
        .unwrap_or_default();
    let fallback = || {
        if message.is_empty() {
            "helper request failed".to_owned()
        } else {
            message.clone()
        }
    };
    match code {
        Some(ErrorCode::PermissionDenied) => TransportError::PermissionDenied,
        Some(ErrorCode::NotFound) => TransportError::NotFound(message),
        Some(ErrorCode::Timeout) => TransportError::Timeout,
        Some(ErrorCode::SdpFailed) => TransportError::SdpFailed(message),
        Some(ErrorCode::NotOpen) => TransportError::Closed,
        Some(ErrorCode::Busy) => TransportError::Busy,
        Some(ErrorCode::OpenFailed) | Some(ErrorCode::Io) | Some(ErrorCode::BadRequest) => {
            TransportError::Failed(fallback())
        }
        // No caller acts on a pairing failure differently from any other pre-session failure; the
        // helper's message (with the IOReturn) is what the CLI shows the user.
        Some(ErrorCode::PairingFailed) => TransportError::Failed(fallback()),
        Some(ErrorCode::Unknown) | None => TransportError::Failed(fallback()),
    }
}

async fn read_events(client: Arc<Client>, stdout: ChildStdout) {
    let mut lines = BufReader::new(stdout).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                if let Err(error) = handle_line(&client, &line) {
                    client.fail(error);
                    break;
                }
            }
            Ok(None) => break,
            Err(error) => {
                client.fail(TransportError::Failed(format!(
                    "cannot read from the Bluetooth helper: {error}"
                )));
                break;
            }
        }
    }
    client.fail(TransportError::Failed(
        "the Bluetooth helper exited".to_owned(),
    ));
}

fn handle_line(client: &Client, line: &str) -> Result<(), TransportError> {
    let event = protocol::decode_event(line).map_err(|error| {
        TransportError::Failed(format!("Bluetooth helper protocol error: {error}"))
    })?;
    match event {
        Event::Hello(hello) => {
            if let Some(sender) = lock(&client.hello).take() {
                let _ = sender.send(hello);
            }
        }
        Event::Result(result) => {
            if result.ok
                && let Some(timing) = result.timing
            {
                client.record_write_timing(&timing);
            }
            if let Some(sender) = lock(&client.pending).remove(&result.id) {
                let _ = sender.send(result);
            }
        }
        Event::Data(data) => {
            debug!(bytes = data.bytes.len(), "helper data");
            let sender = lock(&client.data).clone();
            if let Some(sender) = sender {
                let _ = sender.send(data.bytes.into_vec());
            }
        }
        Event::Closed(closed) => {
            debug!(?closed, "helper reported the channel closed");
            lock(&client.data).take();
            if let Some(sender) = lock(&client.closed).take() {
                let _ = sender.send(());
            }
        }
        Event::Error(error) => {
            debug!(code = ?error.code, "helper reported an error");
            return Err(map_helper_error(Some(&HelperError {
                code: error.code,
                message: None,
            })));
        }
    }
    Ok(())
}

async fn drain_stderr(client: Arc<Client>, stderr: ChildStderr) {
    let mut reader = BufReader::new(stderr);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer).await {
            Ok(0) => break,
            Ok(_) => {
                let mut tail = lock(&client.stderr_tail);
                tail.extend_from_slice(&buffer);
                let excess = tail.len().saturating_sub(STDERR_TAIL_LIMIT);
                if excess > 0 {
                    tail.drain(..excess);
                }
            }
            Err(_) => break,
        }
    }
}

/// The child process behind one helper, shared by the handle and its transport.
///
/// The process exists exactly as long as one session does. [`Self::terminate`] kills it and waits
/// for the exit; the `kill_on_drop` flag on the [`Command`] is the last-resort fallback for a value
/// dropped without an async shutdown.
struct HelperProcess {
    child: tokio::sync::Mutex<Option<Child>>,
    pid: Option<u32>,
    terminated: AtomicBool,
}

impl HelperProcess {
    fn new(child: Child) -> Self {
        Self {
            pid: child.id(),
            child: tokio::sync::Mutex::new(Some(child)),
            terminated: AtomicBool::new(false),
        }
    }

    /// Kills the child without waiting; idempotent.
    fn start_kill(&self) {
        if self.terminated.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut child) = self.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.start_kill();
        }
    }

    /// Kills the child and waits for it to exit; idempotent.
    async fn terminate(&self) {
        let mut slot = self.child.lock().await;
        let Some(mut child) = slot.take() else {
            return;
        };
        if !self.terminated.swap(true, Ordering::SeqCst) {
            let _ = child.start_kill();
        }
        let _ = tokio::time::timeout(TERMINATE_TIMEOUT, child.wait()).await;
    }
}

impl Drop for HelperProcess {
    fn drop(&mut self) {
        // `kill_on_drop` also kills the child when the `Child` value drops; this makes the intent
        // explicit and covers a lingering handle whose transport was already gone.
        if !self.terminated.load(Ordering::SeqCst)
            && let Ok(mut child) = self.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.start_kill();
        }
    }
}

/// One live helper per device address, held weakly so the registry never keeps a process alive.
///
/// A helper the host gave up on can still complete its `open` in IOBluetooth and hold the RFCOMM
/// channel, which makes every later open fail with `0x38f`. `LiveOpener` used to keep one helper per
/// area alive until the CLI exited, so an earlier area's stray could grab the channel from a later
/// area's helper (2026-11-23 `bluetoothd` log). The guard below closes such a stray before a new
/// open for the same device, and every transport now terminates its own child when the session
/// closes.
static LIVE_HELPERS: OnceLock<Mutex<Vec<LiveHelper>>> = OnceLock::new();

struct LiveHelper {
    address: String,
    process: Weak<HelperProcess>,
}

fn live_helpers() -> &'static Mutex<Vec<LiveHelper>> {
    LIVE_HELPERS.get_or_init(|| Mutex::new(Vec::new()))
}

fn register_helper(address: &str, process: &Arc<HelperProcess>) {
    let mut live = lock(live_helpers());
    live.retain(|entry| entry.process.upgrade().is_some());
    live.push(LiveHelper {
        address: address_digits(address),
        process: Arc::downgrade(process),
    });
}

/// Closes every other live helper this process holds for `address`.
///
/// Port rule from the 2026-11-23 live run: one helper per device at a time. A helper whose `open`
/// was abandoned by an earlier area must not outlive it, because IOBluetooth may still complete that
/// open and keep the RFCOMM channel busy for the next area.
async fn close_stray_helpers(address: &str, current: &Arc<HelperProcess>) {
    let wanted = address_digits(address);
    let strays: Vec<Arc<HelperProcess>> = {
        let mut live = lock(live_helpers());
        let mut strays = Vec::new();
        live.retain(|entry| {
            let Some(process) = entry.process.upgrade() else {
                return false;
            };
            if entry.address != wanted || Arc::ptr_eq(&process, current) {
                return true;
            }
            strays.push(process);
            false
        });
        strays
    };
    for stray in strays {
        debug!("closing a stray helper for the same device");
        stray.terminate().await;
    }
}

/// One running `huabridge-bt-helper` child process.
///
/// The child is killed when this value and every transport opened on it are gone. Transports and
/// discovery handles keep the pipes alive as long as they are used, but they stop working once the
/// helper is gone. A helper that opened a channel is owned by that channel's transport: closing or
/// dropping the transport closes the channel, terminates the child and waits for it to exit.
pub struct SwiftHelper {
    client: Arc<Client>,
    process: Arc<HelperProcess>,
}

impl SwiftHelper {
    /// Starts `path` and waits for a compatible `hello` event.
    pub async fn spawn(path: impl AsRef<Path>) -> Result<Self, TransportError> {
        Self::spawn_with(path, SpawnOptions::default()).await
    }

    /// Starts `path` with explicit handshake timing; tests use a short hello timeout.
    pub async fn spawn_with(
        path: impl AsRef<Path>,
        options: SpawnOptions,
    ) -> Result<Self, TransportError> {
        let mut command = Command::new(path.as_ref());
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(|error| {
            TransportError::Failed(format!("cannot start the Bluetooth helper: {error}"))
        })?;

        let stdin = child.stdin.take().ok_or_else(|| {
            TransportError::Failed("the Bluetooth helper has no stdin pipe".to_owned())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            TransportError::Failed("the Bluetooth helper has no stdout pipe".to_owned())
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            TransportError::Failed("the Bluetooth helper has no stderr pipe".to_owned())
        })?;

        let client = Arc::new(Client::new(stdin));
        let process = Arc::new(HelperProcess::new(child));
        let (hello_sender, hello_receiver) = oneshot::channel();
        *lock(&client.hello) = Some(hello_sender);
        tokio::spawn(read_events(Arc::clone(&client), stdout));
        tokio::spawn(drain_stderr(Arc::clone(&client), stderr));

        let hello = match tokio::time::timeout(options.hello_timeout, hello_receiver).await {
            Ok(Ok(hello)) => hello,
            Ok(Err(_)) => {
                let error = client
                    .current_fault()
                    .unwrap_or_else(|| TransportError::Failed("helper exited".to_owned()));
                process.terminate().await;
                return Err(error);
            }
            Err(_) => {
                let error = TransportError::Timeout;
                client.fail(error.clone());
                process.terminate().await;
                return Err(error);
            }
        };

        if hello.version != PROTOCOL_VERSION {
            let error = TransportError::Unsupported(format!(
                "helper protocol version {}, expected {PROTOCOL_VERSION}",
                hello.version
            ));
            client.fail(error.clone());
            process.terminate().await;
            return Err(error);
        }

        debug!(
            version = hello.version,
            platform = hello.platform.as_str(),
            "helper ready"
        );
        Ok(Self { client, process })
    }

    /// Resolves the helper path and spawns it.
    pub async fn spawn_resolved() -> Result<Self, TransportError> {
        Self::spawn(resolve_helper_path()?).await
    }

    /// Process id of the child, for diagnostics and tests.
    pub fn pid(&self) -> Option<u32> {
        self.process.pid
    }

    /// Last [`STDERR_TAIL_LIMIT`] bytes the helper wrote to stderr, lossily decoded.
    pub fn stderr_tail(&self) -> String {
        String::from_utf8_lossy(&lock(&self.client.stderr_tail)).into_owned()
    }

    /// Discovery handle over the same child.
    pub fn discovery(&self) -> SwiftHelperDiscovery {
        SwiftHelperDiscovery {
            client: Arc::clone(&self.client),
        }
    }

    /// Opens the RFCOMM channel and returns the byte transport.
    ///
    /// Any other live helper this process still holds for the same device is terminated first, and
    /// a failed or timed-out open terminates this helper instead of leaving a pending
    /// `openRFCOMMChannelAsync` that could complete later and hold the channel.
    ///
    /// # Errors
    ///
    /// Every [`TransportError`] the helper reports for `open`.
    pub async fn open(&self, options: OpenOptions) -> Result<SwiftHelperTransport, TransportError> {
        if self.process.terminated.load(Ordering::SeqCst) {
            return Err(TransportError::Closed);
        }
        close_stray_helpers(&options.address, &self.process).await;
        let address = options.address.clone();
        match SwiftHelperTransport::open_with(&self.client, &self.process, options).await {
            Ok(transport) => {
                register_helper(&address, &self.process);
                Ok(transport)
            }
            Err(error) => {
                // The host has given up on this open: no helper may complete it afterwards. A
                // `Busy` helper is the exception, because the channel it already holds is the one
                // the caller is still using.
                if error != TransportError::Busy {
                    self.process.terminate().await;
                }
                Err(error)
            }
        }
    }

    /// Terminates the child and waits for it to exit.
    ///
    /// Idempotent. Use it after a discovery request, when no transport holds the process; a live
    /// transport's channel is taken down with the kill, so its own `close` is the graceful path.
    pub async fn shutdown(self) {
        self.process.terminate().await;
    }
}

/// Byte transport over an open helper channel.
///
/// The transport owns its child process: the process exists for exactly the lifetime of the channel.
/// [`Transport::close`] closes the channel, terminates the child and waits for its exit; dropping the
/// transport kills the child as a fallback.
pub struct SwiftHelperTransport {
    client: Arc<Client>,
    process: Arc<HelperProcess>,
    data: mpsc::UnboundedReceiver<Vec<u8>>,
    closed: Option<oneshot::Receiver<()>>,
    mtu: u16,
    closed_locally: bool,
    /// Opt-in: record the Rust await of every `write` so it matches the helper's all-write scope.
    timing_enabled: bool,
    /// All-write Rust await totals, bounded to counts and sums.
    rust_write_await: RustWriteAwaitTotals,
}

impl SwiftHelperTransport {
    /// Opens the channel on an existing helper.
    ///
    /// Uses [`SwiftHelper::open`], so the stray-helper guard and the terminate-on-failure rule
    /// apply here too.
    pub async fn open(helper: &SwiftHelper, options: OpenOptions) -> Result<Self, TransportError> {
        helper.open(options).await
    }

    async fn open_with(
        client: &Arc<Client>,
        process: &Arc<HelperProcess>,
        options: OpenOptions,
    ) -> Result<Self, TransportError> {
        let (data_sender, data_receiver) = mpsc::unbounded_channel();
        let (closed_sender, closed_receiver) = oneshot::channel();
        {
            let mut slot = lock(&client.data);
            if slot.is_some() {
                return Err(TransportError::Busy);
            }
            *slot = Some(data_sender);
        }
        *lock(&client.closed) = Some(closed_sender);

        let timeout = options.timeout.saturating_add(options.host_margin);
        let result = client
            .request(
                RequestKind::Open {
                    address: options.address,
                    uuid: options.uuid,
                    channel: options.channel,
                    timeout_ms: Some(duration_millis(options.timeout)),
                },
                timeout,
            )
            .await;

        let result = match result {
            Ok(result) => result,
            Err(error) => {
                lock(&client.data).take();
                lock(&client.closed).take();
                return Err(error);
            }
        };

        let mtu = match result.mtu {
            Some(mtu) if mtu > 0 => mtu,
            Some(_) => {
                lock(&client.data).take();
                lock(&client.closed).take();
                return Err(TransportError::Failed(
                    "the helper reported a zero-byte MTU".to_owned(),
                ));
            }
            None => {
                lock(&client.data).take();
                lock(&client.closed).take();
                return Err(TransportError::Failed(
                    "the helper opened no channel and returned no MTU".to_owned(),
                ));
            }
        };
        debug!(mtu, "helper channel opened");

        Ok(Self {
            client: Arc::clone(client),
            process: Arc::clone(process),
            data: data_receiver,
            closed: Some(closed_receiver),
            mtu,
            closed_locally: false,
            timing_enabled: protocol::upload_timing_enabled(),
            rust_write_await: RustWriteAwaitTotals::default(),
        })
    }

    /// The negotiated RFCOMM MTU.
    pub fn mtu(&self) -> u16 {
        self.mtu
    }
}

impl Transport for SwiftHelperTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.closed_locally {
            return Err(TransportError::Closed);
        }
        debug!(bytes = bytes.len(), "helper write");
        let started = self.timing_enabled.then(Instant::now);
        let result = self
            .client
            .request(
                RequestKind::Write {
                    bytes: Payload::new(bytes.to_vec()),
                    timeout_ms: None,
                },
                DEFAULT_RESULT_TIMEOUT,
            )
            .await;
        if let Some(started) = started {
            self.rust_write_await
                .record(started.elapsed(), result.is_ok());
        }
        result.map(|_| debug!("helper write acknowledged"))
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if self.closed_locally {
            return None;
        }
        self.data.recv().await
    }

    async fn close(&mut self) {
        if self.closed_locally {
            return;
        }
        self.closed_locally = true;
        let _ = self
            .client
            .request(RequestKind::Close, DEFAULT_RESULT_TIMEOUT)
            .await;
        if let Some(closed) = self.closed.take() {
            let _ = tokio::time::timeout(CLOSE_EVENT_TIMEOUT, closed).await;
        }
        if self.timing_enabled {
            // Both sides cover ALL successful writes on this connection: auth, upload setup, every
            // `28/06` frame and metadata. This is deliberately not matched to the session summary's
            // `chunk_send_total`, which covers `28/06` only. Compare `rust_ok_await_total_ms` with
            // `helper_command_total_ms`; the sample counts show whether either side skipped writes.
            let helper = self.client.write_timing_totals();
            let rust = self.rust_write_await;
            debug!(
                target: protocol::UPLOAD_TIMING_TARGET,
                helper_samples = helper.samples,
                helper_command_total_ms = WriteTimingTotals::millis(helper.command_us),
                helper_command_max_ms = WriteTimingTotals::millis(helper.command_max_us),
                helper_fragment_total_ms = WriteTimingTotals::millis(helper.fragment_us),
                helper_fragments = helper.fragments,
                rust_writes = rust.writes,
                rust_ok = rust.ok,
                rust_failed = rust.failed,
                rust_ok_await_total_ms = WriteTimingTotals::millis(rust.ok_total_us),
                rust_ok_await_max_ms = WriteTimingTotals::millis(rust.ok_max_us),
                "write timing"
            );
        }
        // One helper serves one area. The child must not outlive its channel: a helper left running
        // can complete an abandoned open later and hold the RFCOMM channel for the next area
        // (2026-11-23 live run).
        self.process.terminate().await;
    }
}

impl Drop for SwiftHelperTransport {
    fn drop(&mut self) {
        // Fallback for a transport dropped without `close`: kill the child so nothing keeps the
        // RFCOMM channel after the session is gone.
        self.process.start_kill();
    }
}

/// Discovery view over a running helper.
pub struct SwiftHelperDiscovery {
    client: Arc<Client>,
}

impl SwiftHelperDiscovery {
    /// Radio-free diagnostics for `address`: exactly the fields the helper's `diagnose` reports.
    ///
    /// The helper only reads state macOS already holds, so this never opens RFCOMM or scans.
    pub async fn diagnose(
        &self,
        address: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, TransportError> {
        let result = self
            .client
            .request(
                RequestKind::Diagnose {
                    address: address.to_owned(),
                },
                DEFAULT_RESULT_TIMEOUT,
            )
            .await?;
        result
            .diagnosis
            .ok_or_else(|| TransportError::Failed("the helper returned no diagnosis".to_owned()))
    }
}

impl Discovery for SwiftHelperDiscovery {
    async fn paired_devices(&self) -> Result<Vec<DeviceRef>, TransportError> {
        let result = self
            .client
            .request(RequestKind::PairedDevices, DEFAULT_RESULT_TIMEOUT)
            .await?;
        result
            .devices
            .map(device_refs)
            .ok_or_else(|| TransportError::Failed("the helper returned no device list".to_owned()))
    }

    async fn scan(&self, timeout: Duration) -> Result<Vec<DeviceRef>, TransportError> {
        let result = self
            .client
            .request(
                RequestKind::Scan {
                    timeout_ms: Some(duration_millis(timeout)),
                },
                timeout.saturating_add(REQUEST_TIMEOUT_MARGIN),
            )
            .await?;
        result
            .devices
            .map(device_refs)
            .ok_or_else(|| TransportError::Failed("the helper returned no device list".to_owned()))
    }

    async fn services(&self, address: &str) -> Result<Vec<ServiceRecord>, TransportError> {
        let result = self
            .client
            .request(
                RequestKind::Services {
                    address: address.to_owned(),
                    timeout_ms: None,
                },
                DEFAULT_RESULT_TIMEOUT,
            )
            .await?;
        result
            .services
            .map(service_records)
            .ok_or_else(|| TransportError::Failed("the helper returned no services".to_owned()))
    }

    async fn bond(&self, address: &str) -> Result<bool, TransportError> {
        let result = self
            .client
            .request(
                RequestKind::Bond {
                    address: address.to_owned(),
                    // The helper's own default (30 s) is the deadline it passes to IOBluetooth.
                    timeout_ms: None,
                },
                BOND_TIMEOUT.saturating_add(REQUEST_TIMEOUT_MARGIN),
            )
            .await?;
        result
            .already_paired
            .ok_or_else(|| TransportError::Failed("the helper returned no bond result".to_owned()))
    }
}

fn device_refs(devices: Vec<DeviceInfo>) -> Vec<DeviceRef> {
    deduplicate_devices(
        devices
            .into_iter()
            .map(|device| DeviceRef {
                address: device.address,
                name: device.name,
                kind: match device.kind {
                    protocol::WireDeviceKind::Classic => DeviceKind::Classic,
                    protocol::WireDeviceKind::Le => DeviceKind::Le,
                },
            })
            .collect(),
    )
}

/// Collapses the macOS duplicate device objects for one dual-mode watch.
///
/// The 2026-11-22 live run saw `IOBluetoothDevice.pairedDevices()` return the Fit 4 twice, with
/// the same address and name, because macOS keeps one object per transport family. The helper
/// forwards that list verbatim, so the client deduplicates for the CLI and the desktop app. The
/// first occurrence wins, the incoming order is kept, and two entries are the same device when
/// their upper-case hex digits match (`aa-bb-…` and `AA:BB:…` compare equal). A later entry never
/// contributes its name, so differing names are not merged.
fn deduplicate_devices(devices: Vec<DeviceRef>) -> Vec<DeviceRef> {
    let mut seen = HashSet::with_capacity(devices.len());
    let mut unique = Vec::with_capacity(devices.len());
    for device in devices {
        if seen.insert(address_digits(&device.address)) {
            unique.push(device);
        }
    }
    unique
}

/// Upper-case hex digits of an address, the comparison rule of the Swift helper and the CLI.
fn address_digits(address: &str) -> String {
    address
        .chars()
        .filter(char::is_ascii_hexdigit)
        .flat_map(char::to_uppercase)
        .collect()
}

fn service_records(services: Vec<ServiceInfo>) -> Vec<ServiceRecord> {
    services
        .into_iter()
        .map(|service| ServiceRecord {
            uuid: service.uuid,
            name: service.name,
            rfcomm_channel: service.rfcomm_channel,
        })
        .collect()
}

fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn executable_in(directory: &Path) -> PathBuf {
        directory.join("bin").join("huabridge-cli")
    }

    #[test]
    fn helper_override_wins_when_it_is_a_file() {
        let root = tempfile::tempdir().expect("temp dir");
        let helper = root.path().join("custom-helper");
        fs::write(&helper, b"#!/bin/sh\n").expect("write helper");
        let exe = executable_in(root.path());

        let resolved =
            resolve_helper_path_from(Some(helper.as_os_str()), &exe).expect("override resolves");
        assert_eq!(resolved, helper);
    }

    #[test]
    fn helper_override_that_is_missing_is_reported() {
        let root = tempfile::tempdir().expect("temp dir");
        let missing = root.path().join("missing-helper");
        let exe = executable_in(root.path());

        assert!(matches!(
            resolve_helper_path_from(Some(missing.as_os_str()), &exe),
            Err(TransportError::NotFound(_))
        ));
    }

    #[test]
    fn helper_beside_the_executable_is_found() {
        let root = tempfile::tempdir().expect("temp dir");
        let exe = executable_in(root.path());
        fs::create_dir_all(exe.parent().expect("exe parent")).expect("create bin");
        let helper = exe.parent().expect("exe parent").join(HELPER_BINARY);
        fs::write(&helper, b"#!/bin/sh\n").expect("write helper");

        assert_eq!(
            resolve_helper_path_from(None, &exe).expect("sibling resolves"),
            helper
        );
    }

    #[test]
    fn helper_inside_an_app_bundle_is_found() {
        let root = tempfile::tempdir().expect("temp dir");
        let macos = root.path().join("HuaBridge.app/Contents/MacOS");
        fs::create_dir_all(&macos).expect("create bundle");
        let exe = macos.join("huabridge-cli");
        fs::write(&exe, b"#!/bin/sh\n").expect("write exe");
        let helper = macos.join(HELPER_BINARY);
        fs::write(&helper, b"#!/bin/sh\n").expect("write helper");
        // Remove the sibling candidate so the bundle lookup is what succeeds.
        fs::remove_file(&helper).expect("remove sibling");
        let nested = macos.join("resources/bin/huabridge-cli");
        fs::create_dir_all(nested.parent().expect("nested parent")).expect("create nested");
        fs::write(&nested, b"#!/bin/sh\n").expect("write nested exe");
        let bundled = macos.join(HELPER_BINARY);
        fs::write(&bundled, b"#!/bin/sh\n").expect("write bundled helper");

        assert_eq!(
            resolve_helper_path_from(None, &nested).expect("bundle helper resolves"),
            bundled
        );
    }

    #[test]
    fn a_missing_helper_is_reported() {
        let root = tempfile::tempdir().expect("temp dir");
        let exe = executable_in(root.path());
        assert!(matches!(
            resolve_helper_path_from(None, &exe),
            Err(TransportError::NotFound(_))
        ));
    }

    #[test]
    fn helper_codes_map_to_transport_errors() {
        let error = |code| HelperError {
            code,
            message: Some("detail".to_owned()),
        };
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::PermissionDenied))),
            TransportError::PermissionDenied
        );
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::NotFound))),
            TransportError::NotFound("detail".to_owned())
        );
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::Timeout))),
            TransportError::Timeout
        );
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::SdpFailed))),
            TransportError::SdpFailed("detail".to_owned())
        );
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::NotOpen))),
            TransportError::Closed
        );
        assert_eq!(
            map_helper_error(Some(&error(ErrorCode::Busy))),
            TransportError::Busy
        );
        for code in [ErrorCode::OpenFailed, ErrorCode::Io, ErrorCode::BadRequest] {
            assert_eq!(
                map_helper_error(Some(&error(code))),
                TransportError::Failed("detail".to_owned())
            );
        }
    }

    /// A failed bond keeps the helper's message: the IOReturn hex is the only diagnostic the user
    /// can act on ("accept the confirmation on the watch"). Dropping it would leave a bare
    /// "transport failed".
    #[test]
    fn a_pairing_failure_keeps_the_helper_message() {
        let message = "macOS Bluetooth pairing failed with IOReturn 0x00000004.".to_owned();
        let error = HelperError {
            code: ErrorCode::PairingFailed,
            message: Some(message.clone()),
        };
        assert_eq!(
            map_helper_error(Some(&error)),
            TransportError::Failed(message)
        );
    }

    #[test]
    fn helper_write_timings_are_summed_without_per_frame_output() {
        let mut totals = WriteTimingTotals::default();
        // A normal helper result, an empty timing object and two measured writes.
        totals.record(&WriteTiming::default());
        totals.record(&WriteTiming {
            command_us: Some(1_500),
            fragment_us: Some(1_200),
            fragments: Some(2),
        });
        totals.record(&WriteTiming {
            command_us: Some(500),
            fragment_us: Some(400),
            fragments: Some(1),
        });
        assert_eq!(
            totals,
            WriteTimingTotals {
                samples: 2,
                command_us: 2_000,
                command_max_us: 1_500,
                fragment_us: 1_600,
                fragments: 3,
            }
        );
        // The summary is a single line of durations and counts; no payload or name is carried.
        assert!((WriteTimingTotals::millis(totals.command_us) - 2.0).abs() < f64::EPSILON);
        assert!((WriteTimingTotals::millis(totals.fragment_us) - 1.6).abs() < f64::EPSILON);
    }

    #[test]
    fn rust_write_awaits_keep_successes_separate_from_failures() {
        let mut totals = RustWriteAwaitTotals::default();
        totals.record(Duration::from_micros(1_500), true);
        totals.record(Duration::from_micros(500), true);
        totals.record(Duration::from_micros(900), false);
        assert_eq!(
            totals,
            RustWriteAwaitTotals {
                writes: 3,
                ok: 2,
                failed: 1,
                ok_total_us: 2_000,
                ok_max_us: 1_500,
            }
        );
        // The successful total is the only value comparable with helper command samples.
        assert!((WriteTimingTotals::millis(totals.ok_total_us) - 2.0).abs() < f64::EPSILON);
    }

    fn device(address: &str, name: Option<&str>, kind: DeviceKind) -> DeviceRef {
        DeviceRef {
            address: address.to_owned(),
            name: name.map(str::to_owned),
            kind,
        }
    }

    #[test]
    fn duplicate_device_objects_are_collapsed_to_the_first() {
        let devices = vec![
            device(
                "AA:BB:CC:DD:EE:FF",
                Some("HUAWEI WATCH FIT 4-E4E"),
                DeviceKind::Classic,
            ),
            device(
                "AA:BB:CC:DD:EE:FF",
                Some("HUAWEI WATCH FIT 4-E4E"),
                DeviceKind::Classic,
            ),
        ];
        assert_eq!(
            deduplicate_devices(devices.clone()),
            vec![devices[0].clone()]
        );
    }

    #[test]
    fn addresses_compare_on_their_hex_digits() {
        let devices = vec![
            device("aa-bb-cc-dd-ee-ff", Some("first"), DeviceKind::Classic),
            device("AA:BB:CC:DD:EE:FF", Some("second"), DeviceKind::Classic),
        ];
        assert_eq!(
            deduplicate_devices(devices),
            vec![device(
                "aa-bb-cc-dd-ee-ff",
                Some("first"),
                DeviceKind::Classic
            )]
        );
    }

    #[test]
    fn deduplication_keeps_the_incoming_order() {
        let first = device("AA:BB:CC:DD:EE:FF", Some("first"), DeviceKind::Classic);
        let second = device("11:22:33:44:55:66", Some("second"), DeviceKind::Le);
        let third = device("77:88:99:AA:BB:CC", Some("third"), DeviceKind::Classic);
        let devices = vec![
            first.clone(),
            second.clone(),
            first.clone(),
            third.clone(),
            second.clone(),
        ];
        assert_eq!(deduplicate_devices(devices), vec![first, second, third]);
    }

    #[test]
    fn a_duplicate_with_a_different_name_keeps_the_first_name() {
        let devices = vec![
            device("AA:BB:CC:DD:EE:FF", Some("first name"), DeviceKind::Classic),
            device("AA:BB:CC:DD:EE:FF", Some("second name"), DeviceKind::Le),
        ];
        assert_eq!(
            deduplicate_devices(devices),
            vec![device(
                "AA:BB:CC:DD:EE:FF",
                Some("first name"),
                DeviceKind::Classic
            )]
        );
    }
}
