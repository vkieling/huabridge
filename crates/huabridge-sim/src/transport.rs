//! In-process transport that drives the engine.
//!
//! [`SimTransport::start`] puts one [`SimWatch`] on the watch end of a [`MemoryLink`] and hands
//! the client end back as a [`Transport`], so `huabridge-session`, the CLI's `--sim` mode and the
//! desktop app reach the virtual watch exactly like a Bluetooth link. [`SimWatchHandle`] exposes
//! the engine's post-mortem state (handshake, session key length, policy violations) without
//! sharing the watch itself.
//!
//! [`SimDiscovery`] is the matching radio-free device list: one synthetic watch at
//! `AA:BB:CC:DD:EE:FF` with the documented RFCOMM channel. Its model defaults to the Fit 4 and
//! can be changed with [`SimDiscovery::for_model`].

use std::sync::{Arc, Mutex, MutexGuard};

use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use huabridge_transport::memory::MemoryLink;
use huabridge_transport::swift_helper::protocol::HUAWEI_SERVICE_UUID;
use huabridge_transport::{
    DeviceKind, DeviceRef, Discovery, ServiceRecord, Transport, TransportError,
};

use crate::engine::{SimConfig, SimWatch, Violation};
use crate::{PeerState, Scenario, SimModel};

/// Address the virtual watch reports. Obviously fake (privacy rules).
pub const SIM_ADDRESS: &str = crate::scenario::SIM_ADDRESS;
/// RFCOMM channel the development Fit 4 used (`docs/fit4-connection-flow.md`).
pub const SIM_RFCOMM_CHANNEL: u8 = 16;
/// MTU the virtual helper channel reports.
pub const SIM_MTU: u16 = 244;

/// State of a running virtual watch.
///
/// Cloning the handle is cheap; every call locks the engine briefly and never across an await.
#[derive(Clone)]
pub struct SimWatchHandle {
    watch: Arc<Mutex<SimWatch>>,
}

impl SimWatchHandle {
    /// Locks the engine, recovering from a poisoned mutex.
    fn lock(&self) -> MutexGuard<'_, SimWatch> {
        self.watch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Scenario the watch plays.
    #[must_use]
    pub fn scenario(&self) -> Scenario {
        self.lock().scenario()
    }

    /// Model the watch plays.
    #[must_use]
    pub fn model(&self) -> SimModel {
        self.lock().model()
    }

    /// True when a sealed request arrived on the plaintext-transaction model.
    #[must_use]
    pub fn sealed_on_plaintext_model(&self) -> bool {
        self.lock().sealed_on_plaintext_model()
    }

    /// Name the virtual watch advertises.
    #[must_use]
    pub fn device_name(&self) -> &'static str {
        self.lock().device_name()
    }

    /// Current handshake state.
    #[must_use]
    pub fn state(&self) -> PeerState {
        self.lock().state()
    }

    /// Length of the session key once the handshake completed.
    #[must_use]
    pub fn session_key_len(&self) -> Option<usize> {
        self.lock().session_key_len()
    }

    /// True when the transaction envelope is open.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.lock().is_encrypted()
    }

    /// Commands served so far.
    #[must_use]
    pub fn commands_served(&self) -> u32 {
        self.lock().commands_served()
    }

    /// Post-authentication commands the watch answered, in arrival order.
    #[must_use]
    pub fn served_commands(&self) -> Vec<(u8, u8)> {
        self.lock().served_commands().to_vec()
    }

    /// True when this connection received the `1a/05` account submission.
    #[must_use]
    pub fn account_submitted(&self) -> bool {
        self.lock().account_submitted()
    }

    /// True when this connection received the one `01/05` set-time a legacy `pair` sends.
    #[must_use]
    pub fn time_set(&self) -> bool {
        self.lock().time_set()
    }

    /// Pushes this connection appended to the `1a/05` reply batch.
    #[must_use]
    pub fn account_pushes_sent(&self) -> u32 {
        self.lock().account_pushes_sent()
    }

    /// DataSync pushes this connection sent with its handshake replies.
    #[must_use]
    pub fn auth_pushes_sent(&self) -> u32 {
        self.lock().auth_pushes_sent()
    }

    /// Arbitrary unsolicited pushes this connection sent with request replies.
    #[must_use]
    pub fn injected_pushes_sent(&self) -> u32 {
        self.lock().injected_pushes_sent()
    }

    /// Commands the policy refused; expected to stay empty.
    #[must_use]
    pub fn violations(&self) -> Vec<Violation> {
        self.lock().violations().to_vec()
    }

    /// The last music file the virtual watch accepted, if any.
    #[must_use]
    pub fn uploaded_music(&self) -> Option<crate::areas::other::UploadedMusic> {
        self.lock().uploaded_music().cloned()
    }

    /// The library this connection holds after any `25/08` deletes.
    #[must_use]
    pub fn music_library(&self) -> crate::areas::other::MusicLibraryModel {
        self.lock().music_library().clone()
    }

    /// The installed faces this connection holds after any `27/03` operations.
    #[must_use]
    pub fn watchfaces(&self) -> Vec<crate::areas::other::Watchface> {
        self.lock().watchfaces().to_vec()
    }

    /// The event alarms this connection holds after any `08/01` writes.
    #[must_use]
    pub fn event_alarms(&self) -> Vec<crate::areas::other::EventAlarmModel> {
        self.lock().event_alarms().to_vec()
    }

    /// Whether the engine closed the link.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.lock().is_closed()
    }

    /// PIN the watch displays in the binding scenarios.
    #[must_use]
    pub fn pin(&self) -> Vec<u8> {
        self.lock().pin().to_vec()
    }

    /// Verified `authToken` the bound scenarios accept.
    #[must_use]
    pub fn stored_token(&self) -> [u8; 32] {
        *self.lock().stored_token()
    }
}

/// Client end of an in-process virtual watch.
pub struct SimTransport {
    link: MemoryLink,
    task: JoinHandle<()>,
}

impl SimTransport {
    /// Starts a virtual watch on a fresh [`MemoryLink`].
    ///
    /// # Errors
    ///
    /// [`TransportError::Failed`] when called outside a Tokio runtime.
    pub fn start(config: SimConfig) -> Result<(Self, SimWatchHandle), TransportError> {
        let runtime = Handle::try_current().map_err(|_| {
            TransportError::Failed("SimTransport::start needs a Tokio runtime".to_owned())
        })?;
        let (client, watch_link) = MemoryLink::pair_with(config.scenario.link_config());
        let watch = Arc::new(Mutex::new(SimWatch::new(config)));
        let task = runtime.spawn(run(watch_link, Arc::clone(&watch)));
        Ok((Self { link: client, task }, SimWatchHandle { watch }))
    }
}

impl Drop for SimTransport {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Transport for SimTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        self.link.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        self.link.read().await
    }

    async fn close(&mut self) {
        self.task.abort();
        self.link.close().await;
    }
}

/// Drives the engine until either side closes the link.
async fn run(mut link: MemoryLink, watch: Arc<Mutex<SimWatch>>) {
    loop {
        let Some(chunk) = link.read().await else {
            break;
        };
        let outcome = {
            let mut watch = watch
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            watch.receive(&chunk)
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(_) => break,
        };
        if !outcome.bytes.is_empty() && link.write(&outcome.bytes).await.is_err() {
            break;
        }
        if outcome.closed {
            break;
        }
    }
    link.close().await;
}

/// Radio-free device list with one synthetic watch.
#[derive(Debug, Clone)]
pub struct SimDiscovery {
    scenario: Scenario,
    model: SimModel,
}

impl SimDiscovery {
    /// Discovery for the healthy Fit 4.
    #[must_use]
    pub fn new() -> Self {
        Self {
            scenario: Scenario::Default,
            model: SimModel::WatchFit4,
        }
    }

    /// Discovery that advertises the name of `scenario`.
    #[must_use]
    pub fn for_scenario(scenario: Scenario) -> Self {
        Self {
            scenario,
            model: SimModel::WatchFit4,
        }
    }

    /// Discovery for `model`, advertising the name of `scenario`.
    #[must_use]
    pub fn for_model(model: SimModel, scenario: Scenario) -> Self {
        Self { scenario, model }
    }

    /// The one synthetic device.
    fn device(&self) -> DeviceRef {
        DeviceRef {
            address: SIM_ADDRESS.to_owned(),
            name: Some(self.model.device_name_for(self.scenario).to_owned()),
            kind: DeviceKind::Classic,
        }
    }
}

impl Default for SimDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl Discovery for SimDiscovery {
    fn paired_devices(
        &self,
    ) -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send {
        std::future::ready(Ok(vec![self.device()]))
    }

    fn scan(
        &self,
        _timeout: std::time::Duration,
    ) -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send {
        std::future::ready(Ok(vec![self.device()]))
    }

    fn services<'a>(
        &'a self,
        address: &'a str,
    ) -> impl Future<Output = Result<Vec<ServiceRecord>, TransportError>> + Send + 'a {
        let records = if address.eq_ignore_ascii_case(SIM_ADDRESS) {
            vec![ServiceRecord {
                uuid: HUAWEI_SERVICE_UUID.to_owned(),
                name: Some("Huawei Service".to_owned()),
                rfcomm_channel: Some(SIM_RFCOMM_CHANNEL),
            }]
        } else {
            Vec::new()
        };
        std::future::ready(Ok(records))
    }

    /// The virtual watch is always bonded with the host, so nothing touches a radio.
    fn bond<'a>(
        &'a self,
        _address: &'a str,
    ) -> impl Future<Output = Result<bool, TransportError>> + Send + 'a {
        std::future::ready(Ok(true))
    }
}
