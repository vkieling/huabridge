//! The `SessionOpener` the desktop sync runs on: the simulator in demo mode, the Swift helper in
//! live mode.
//!
//! `huabridge_session::fetch` opens one authenticated, read-only session per area; this module gives
//! it one fresh link per call, exactly like the CLI. In demo mode the link is a
//! [`huabridge_sim::SimTransport`] restricted to `Intent::Fetch(area)`; live mode spawns
//! `huabridge-bt-helper` and opens the Huawei RFCOMM channel (`docs/helper-protocol.md`). Live mode is
//! never exercised by the offline tests.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::policy::Area;
use huabridge_session::account::Account;
use huabridge_session::clock::SystemClock;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, ProgressEvent, SessionIntent, connect_with,
};
use huabridge_session::credentials::CredentialStore;
use huabridge_session::fetch::SessionOpener;
use huabridge_session::music_upload::UploadSessions;
use huabridge_sim::SimModel;
use huabridge_sim::transport::SimTransport;
use huabridge_transport::swift_helper::process::{OpenOptions, SwiftHelper, SwiftHelperTransport};
use huabridge_transport::{Transport, TransportError};

use crate::demo::{DemoWorkspace, demo_profile};

/// Deadline the desktop gives one area connection.
pub const LIVE_TIMEOUT: Duration = Duration::from_secs(12);

/// Which link the app uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The in-process simulator with a throwaway store.
    Demo,
    /// The macOS Bluetooth helper against a real watch.
    Live,
}

/// Everything a session needs that does not change between areas.
pub struct SessionSetup {
    /// Link mode.
    pub mode: Mode,
    /// Watch address (`AA:BB:CC:DD:EE:FF` in demo mode).
    pub device_address: String,
    /// Model profile.
    pub profile: DeviceProfile,
    /// Simulator model; [`SimModel::WatchFit4`] on the live path, where it is unused.
    pub sim_model: SimModel,
    /// Account the credential is scoped to.
    pub account: Account,
    /// Credential storage.
    pub credentials: Arc<dyn CredentialStore>,
    /// Simulated clock; demo mode dates its dataset against it.
    pub demo_now: Option<DateTime<Utc>>,
}

impl SessionSetup {
    /// Demo setup for the workspace's synthetic watch.
    ///
    /// # Errors
    ///
    /// [`crate::error::CommandError`] when the synthetic account id is rejected.
    pub fn demo(workspace: &DemoWorkspace) -> crate::error::CommandResult<Self> {
        Ok(Self {
            mode: Mode::Demo,
            device_address: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            profile: demo_profile(workspace.model()),
            sim_model: workspace.model(),
            account: workspace.account()?,
            credentials: workspace.credential_store(),
            demo_now: Some(workspace.now()),
        })
    }

    /// Live setup for the chosen watch.
    #[must_use]
    pub fn live(
        device_address: impl Into<String>,
        profile: DeviceProfile,
        account: Account,
        credentials: Arc<dyn CredentialStore>,
    ) -> Self {
        Self {
            mode: Mode::Live,
            device_address: device_address.into(),
            profile,
            sim_model: SimModel::WatchFit4,
            account,
            credentials,
            demo_now: None,
        }
    }
}

/// A connect progress line kept until the sync loop publishes it.
#[derive(Debug, Clone)]
pub struct ConnectTrace {
    /// Area the session was opened for.
    pub area: Area,
    /// The session's own progress event.
    pub event: ProgressEvent,
}

/// One authenticated read-only session per area.
pub struct WatchOpener {
    setup: SessionSetup,
    traces: Vec<ConnectTrace>,
    credential_rejected: bool,
    /// Demo-mode watch handles, kept only so a test can inspect the commands each area served.
    demo_handles: Vec<(Area, huabridge_sim::transport::SimWatchHandle)>,
}

impl WatchOpener {
    /// Builds an opener over an existing setup.
    #[must_use]
    pub fn new(setup: SessionSetup) -> Self {
        Self {
            setup,
            traces: Vec::new(),
            credential_rejected: false,
            demo_handles: Vec::new(),
        }
    }

    /// Drains the connect progress lines collected since the last call.
    pub fn take_traces(&mut self) -> Vec<ConnectTrace> {
        std::mem::take(&mut self.traces)
    }

    /// Drains the demo connections' served command headers, one entry per area.
    ///
    /// Live mode returns nothing: the helper's wire never exposes this to the app. Demo mode uses it
    /// in tests to prove an incremental sync really asked the simulator for fewer records than the
    /// previous run.
    pub fn take_demo_requests(&mut self) -> Vec<(Area, Vec<(u8, u8)>)> {
        std::mem::take(&mut self.demo_handles)
            .into_iter()
            .map(|(area, handle)| (area, handle.served_commands()))
            .collect()
    }

    /// Whether any connection this run opened found the stored credential rejected.
    ///
    /// The failure is typed here before `fetch` folds it into an area message, so the shell can say
    /// "pairing needs attention" without matching the error's prose.
    pub fn take_credential_rejected(&mut self) -> bool {
        std::mem::take(&mut self.credential_rejected)
    }

    /// Opens the area connection on the simulator.
    async fn open_demo(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let mut config =
            huabridge_sim::engine::SimConfig::for_scenario(huabridge_sim::Scenario::Default)
                .with_model(self.setup.sim_model)
                .with_intent(huabridge_proto::policy::Intent::Fetch(area));
        if let Some(now) = self.setup.demo_now {
            config = config.with_now(now);
        }
        let (transport, _watch) = SimTransport::start(config)?;
        self.demo_handles.push((area, _watch.clone()));
        self.connect(transport, SessionIntent::Fetch(area), area)
            .await
    }

    /// Opens the area connection over the Bluetooth helper.
    async fn open_live(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let transport = open_helper_transport(&self.setup.device_address, LIVE_TIMEOUT).await?;
        self.connect(transport, SessionIntent::Fetch(area), area)
            .await
    }

    /// Opens one upload session: the simulator restricted to `Intent::UploadMusic`, or the helper.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] from the transport, the credential check or the handshake.
    pub async fn open_upload(&mut self) -> Result<AuthenticatedSession, ConnectError> {
        match self.setup.mode {
            Mode::Demo => {
                let mut config = huabridge_sim::engine::SimConfig::for_scenario(
                    huabridge_sim::Scenario::Default,
                )
                .with_model(self.setup.sim_model)
                .with_intent(huabridge_proto::policy::Intent::UploadMusic);
                if let Some(now) = self.setup.demo_now {
                    config = config.with_now(now);
                }
                let (transport, _watch) = SimTransport::start(config)?;
                self.connect(transport, SessionIntent::UploadMusic, Area::Music)
                    .await
            }
            Mode::Live => {
                let transport =
                    open_helper_transport(&self.setup.device_address, LIVE_TIMEOUT).await?;
                self.connect(transport, SessionIntent::UploadMusic, Area::Music)
                    .await
            }
        }
    }

    /// Opens one music delete session: the simulator restricted to `Intent::MusicManage`, or the
    /// helper.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] from the transport, the credential check or the handshake.
    pub async fn open_manage(&mut self) -> Result<AuthenticatedSession, ConnectError> {
        match self.setup.mode {
            Mode::Demo => {
                let mut config = huabridge_sim::engine::SimConfig::for_scenario(
                    huabridge_sim::Scenario::Default,
                )
                .with_model(self.setup.sim_model)
                .with_intent(huabridge_proto::policy::Intent::MusicManage);
                if let Some(now) = self.setup.demo_now {
                    config = config.with_now(now);
                }
                let (transport, _watch) = SimTransport::start(config)?;
                self.connect(transport, SessionIntent::MusicManage, Area::Music)
                    .await
            }
            Mode::Live => {
                let transport =
                    open_helper_transport(&self.setup.device_address, LIVE_TIMEOUT).await?;
                self.connect(transport, SessionIntent::MusicManage, Area::Music)
                    .await
            }
        }
    }

    /// Opens one watchface manage session: the simulator restricted to
    /// `Intent::WatchfaceManage`, or the helper.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] from the transport, the credential check or the handshake.
    pub async fn open_watchface_manage(&mut self) -> Result<AuthenticatedSession, ConnectError> {
        match self.setup.mode {
            Mode::Demo => {
                let mut config = huabridge_sim::engine::SimConfig::for_scenario(
                    huabridge_sim::Scenario::Default,
                )
                .with_model(self.setup.sim_model)
                .with_intent(huabridge_proto::policy::Intent::WatchfaceManage);
                if let Some(now) = self.setup.demo_now {
                    config = config.with_now(now);
                }
                let (transport, _watch) = SimTransport::start(config)?;
                self.connect(transport, SessionIntent::WatchfaceManage, Area::Watchfaces)
                    .await
            }
            Mode::Live => {
                let transport =
                    open_helper_transport(&self.setup.device_address, LIVE_TIMEOUT).await?;
                self.connect(transport, SessionIntent::WatchfaceManage, Area::Watchfaces)
                    .await
            }
        }
    }

    /// Opens one event-alarm update session: the simulator restricted to
    /// `Intent::AlarmManage`, or the helper.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] from the transport, the credential check or the handshake.
    pub async fn open_alarm_manage(&mut self) -> Result<AuthenticatedSession, ConnectError> {
        match self.setup.mode {
            Mode::Demo => {
                let mut config = huabridge_sim::engine::SimConfig::for_scenario(
                    huabridge_sim::Scenario::Default,
                )
                .with_model(self.setup.sim_model)
                .with_intent(huabridge_proto::policy::Intent::AlarmManage);
                if let Some(now) = self.setup.demo_now {
                    config = config.with_now(now);
                }
                let (transport, _watch) = SimTransport::start(config)?;
                self.connect(transport, SessionIntent::AlarmManage, Area::Alarms)
                    .await
            }
            Mode::Live => {
                let transport =
                    open_helper_transport(&self.setup.device_address, LIVE_TIMEOUT).await?;
                self.connect(transport, SessionIntent::AlarmManage, Area::Alarms)
                    .await
            }
        }
    }

    /// Runs the shared connect sequence and keeps its progress lines.
    async fn connect<T: Transport + 'static>(
        &mut self,
        transport: T,
        intent: SessionIntent,
        area: Area,
    ) -> Result<AuthenticatedSession, ConnectError> {
        let mut progress = Vec::new();
        let spacing = match self.setup.mode {
            Mode::Live => huabridge_session::LIVE_REQUEST_SPACING,
            Mode::Demo => Duration::ZERO,
        };
        let options = ConnectOptions::new(intent, &SystemClock)
            .with_device_address(&self.setup.device_address)
            .with_request_spacing(spacing)
            .with_progress(&mut progress);
        let result = connect_with(
            transport,
            &self.setup.profile,
            self.setup.credentials.as_ref(),
            &self.setup.account,
            options,
        )
        .await;
        if matches!(&result, Err(ConnectError::StoredCredentialRejected { .. })) {
            self.credential_rejected = true;
        }
        self.traces.extend(
            progress
                .into_iter()
                .map(|event| ConnectTrace { area, event }),
        );
        result
    }
}

/// The upload's connections over a [`WatchOpener`]: one fresh session per connection.
///
/// The live default is one connection; the resume path exists for a watch that keeps partial
/// uploads (`docs/data/music-upload.md`). `open_upload` is the same path the first connection
/// used, so a reconnect never binds and submits the account once, like every other connection.
pub struct OpenerUpload<'a> {
    opener: &'a mut WatchOpener,
    session: AuthenticatedSession,
}

impl<'a> OpenerUpload<'a> {
    /// Wraps the session the caller already opened.
    #[must_use]
    pub fn new(opener: &'a mut WatchOpener, session: AuthenticatedSession) -> Self {
        Self { opener, session }
    }
}

impl UploadSessions for OpenerUpload<'_> {
    fn session(&mut self) -> &mut AuthenticatedSession {
        &mut self.session
    }

    async fn connect(&mut self) -> Result<(), ConnectError> {
        self.session = self.opener.open_upload().await?;
        Ok(())
    }
}

impl SessionOpener for WatchOpener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        match self.setup.mode {
            Mode::Demo => self.open_demo(area).await,
            Mode::Live => self.open_live(area).await,
        }
    }
}

/// A helper child kept alive for as long as its transport.
struct HelperTransport {
    transport: SwiftHelperTransport,
    _helper: SwiftHelper,
}

impl Transport for HelperTransport {
    fn write<'a>(
        &'a mut self,
        bytes: &'a [u8],
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'a {
        self.transport.write(bytes)
    }

    fn read<'a>(&'a mut self) -> impl Future<Output = Option<Vec<u8>>> + Send + 'a {
        self.transport.read()
    }

    fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a {
        self.transport.close()
    }
}

/// Spawns the Swift helper and opens the Huawei channel to one watch.
///
/// Used by both sync and pairing so the two flows never diverge in how they open the link.
///
/// # Errors
///
/// [`ConnectError::Transport`] when the helper cannot be found, started or opened.
pub async fn open_helper_transport(
    address: &str,
    timeout: Duration,
) -> Result<impl Transport + 'static, ConnectError> {
    let helper = SwiftHelper::spawn_resolved()
        .await
        .map_err(ConnectError::Transport)?;
    let transport = helper
        .open(OpenOptions::new(address, timeout))
        .await
        .map_err(ConnectError::Transport)?;
    Ok(HelperTransport {
        transport,
        _helper: helper,
    })
}
