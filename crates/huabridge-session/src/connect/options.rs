//! Timing constants and the connect options.

use std::sync::Arc;
use std::time::Duration;

use huabridge_proto::auth::legacy::LegacyBondPolicy;
use huabridge_proto::crypto::random::{OsRandom, SecureRandom};

use crate::clock::Clock;

use super::SessionIntent;
use super::progress::ProgressSink;

/// Default per-request deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default overall deadline: the per-request budget plus the 60 s on-watch confirmation window
/// the watch's confirmation prompt allows.
pub const DEFAULT_OVERALL_TIMEOUT: Duration = Duration::from_secs(90);

/// Longest wait for one short, best-effort step.
///
/// The account submission gets a 2000 ms reply budget and never closes the link on a timeout, so a
/// watch that ignores the step costs two seconds instead of the whole connection.
pub const SHORT_STEP_TIMEOUT: Duration = Duration::from_secs(2);

/// Command spacing for a real watch: none.
///
/// Live test 2026-11-22 on the Fit 4: the watch refuses commands (`0x000186A4`) about 28–30 s
/// after a connection starts, whatever the request rate (spacing 400 ms only lowered the number
/// of commands that fit). The knob stays for slow-link diagnostics; the fix for long areas is to
/// reconnect and resume, not to slow down.
pub const LIVE_REQUEST_SPACING: Duration = Duration::ZERO;

/// Options for [`connect_with`](super::connect_with).
pub struct ConnectOptions<'a> {
    /// What the caller wants to do.
    pub intent: SessionIntent,
    /// Wall clock, used for the request-id sequence.
    pub clock: &'a dyn Clock,
    /// Per-watch credential scope; `None` reads the global records.
    pub device_address: Option<&'a str>,
    /// Per-request deadline.
    pub timeout: Duration,
    /// Deadline for the whole connection.
    pub overall_timeout: Duration,
    /// Ask `01/16` before negotiating (`WatchConnection.open` always does).
    pub device_status_required: bool,
    /// Phone model string the `01/33` request carries.
    pub phone_model: &'a str,
    /// Randomness for PIN/identity/salts/envelope IVs.
    pub random: Arc<dyn SecureRandom>,
    /// First HiChain request id; defaults to the clock in milliseconds.
    pub request_id_start: Option<u64>,
    /// Whether a legacy bind must run the `01/0f`/`01/0e` exchange.
    pub legacy_bond_policy: LegacyBondPolicy,
    /// Progress receiver.
    pub progress: Option<&'a mut dyn ProgressSink>,
    /// Minimum start-to-start spacing between commands; zero by default (simulator, tests).
    /// Live connections use [`LIVE_REQUEST_SPACING`].
    pub request_spacing: Duration,
    /// Per-connection account submission (`1a/05`), on by default.
    ///
    /// After capability discovery and before the intent's first command, a non-`pair` connection
    /// sends the same `1a/05` the `pair` flow sends, gated on the same capabilities and capped at
    /// [`SHORT_STEP_TIMEOUT`]; a timeout or error is logged and the connection continues.
    /// Every connection sends it, and its absence was the Fit 4's ~26 s connection
    /// cut (`docs/data/fit4-observed.md` quirk 8). `false` is the diagnostic path exposed by the
    /// CLI as `--no-submit-account`. `pair` submits the account itself, so this never adds a second
    /// copy.
    pub submit_account: bool,
    /// Local UTC offset, in seconds east of UTC, for the one `01/05` set-time a legacy `pair`
    /// sends. Defaults to the host's current local offset; tests pin it.
    pub utc_offset_seconds: i32,
}

impl<'a> ConnectOptions<'a> {
    /// The defaults: 10 s requests, a 90 s overall budget, no device scope, OS randomness and no
    /// progress sink.
    #[must_use]
    pub fn new(intent: SessionIntent, clock: &'a dyn Clock) -> Self {
        Self {
            intent,
            clock,
            device_address: None,
            timeout: DEFAULT_TIMEOUT,
            overall_timeout: DEFAULT_OVERALL_TIMEOUT,
            device_status_required: true,
            phone_model: "Mac",
            random: Arc::new(OsRandom),
            request_id_start: None,
            // Only authentication, as the reference client's Classic "normal mode" does: it bonds
            // BLE/AW devices only, and a legacy Classic watch sets the time once instead.
            legacy_bond_policy: LegacyBondPolicy::NotRequired,
            progress: None,
            request_spacing: Duration::ZERO,
            submit_account: true,
            utc_offset_seconds: chrono::Local::now().offset().local_minus_utc(),
        }
    }

    /// Pins the local UTC offset (seconds east of UTC) used by the legacy `pair` set-time step.
    #[must_use]
    pub fn with_utc_offset_seconds(mut self, utc_offset_seconds: i32) -> Self {
        self.utc_offset_seconds = utc_offset_seconds;
        self
    }

    /// Sets the per-connection account submission (see [`Self::submit_account`]). `false` is the
    /// diagnostic path that turns it off.
    #[must_use]
    pub fn with_submit_account(mut self, submit_account: bool) -> Self {
        self.submit_account = submit_account;
        self
    }

    /// Spaces consecutive commands at least `spacing` apart (see [`LIVE_REQUEST_SPACING`]).
    #[must_use]
    pub fn with_request_spacing(mut self, spacing: Duration) -> Self {
        self.request_spacing = spacing;
        self
    }

    /// Scopes the credentials to one watch address.
    #[must_use]
    pub fn with_device_address(mut self, device_address: &'a str) -> Self {
        self.device_address = Some(device_address);
        self
    }

    /// Overrides the per-request deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides the overall deadline.
    #[must_use]
    pub fn with_overall_timeout(mut self, overall_timeout: Duration) -> Self {
        self.overall_timeout = overall_timeout;
        self
    }

    /// Replaces the OS random source, for deterministic tests.
    #[must_use]
    pub fn with_random(mut self, random: Arc<dyn SecureRandom>) -> Self {
        self.random = random;
        self
    }

    /// Fixes the first HiChain request id.
    #[must_use]
    pub fn with_request_id_start(mut self, request_id_start: u64) -> Self {
        self.request_id_start = Some(request_id_start);
        self
    }

    /// Skips `01/16`, for a watch that does not answer it.
    #[must_use]
    pub fn without_device_status(mut self) -> Self {
        self.device_status_required = false;
        self
    }

    /// Receives progress events.
    #[must_use]
    pub fn with_progress(mut self, progress: &'a mut dyn ProgressSink) -> Self {
        self.progress = Some(progress);
        self
    }
}
