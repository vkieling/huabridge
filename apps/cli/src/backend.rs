//! Transport selection: the macOS Swift Bluetooth helper, the offline simulator, or neither.
//!
//! One [`Backend`] is the command's view of the watch. It owns the credential file, the chosen
//! address and the model profile, and it builds the [`SessionOpener`] `fetch` needs. The helper
//! and the simulator both speak the same `Transport`/`Discovery` traits, so every command body is
//! written once.
//!
//! The live paths are the Rust port of `WatchConnection.open` / `BluetoothClient`
//! (`macos/Sources/HuaweiFitCLI/WatchConnection.swift`,
//! `macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift`) behind `huabridge_transport`'s helper
//! client. The `--sim` paths use `huabridge_sim` (`docs/sim.md`).

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};

use huabridge_devices::profile::DeviceProfile;
use huabridge_devices::registry::Registry;
use huabridge_proto::policy::DataSyncReply;
use huabridge_session::LIVE_REQUEST_SPACING;
use huabridge_session::account::Account;
use huabridge_session::clock::SystemClock;
use huabridge_session::connect::{
    AuthenticatedSession, BindConsent, ConnectError, ConnectOptions, PAIR_RECOVERY_PAUSE,
    PairAttemptFuture, PairConnect, ProgressEvent, ProgressSink, SessionIntent, boxed_pair_attempt,
    connect_with, pair_recovering,
};
use huabridge_session::fetch::SessionOpener;
use huabridge_sim::Scenario;
use huabridge_sim::SimModel;
use huabridge_sim::engine::SimConfig;
use huabridge_sim::replay::ReplayStore;
use huabridge_sim::transport::{SIM_ADDRESS, SimDiscovery, SimTransport, SimWatchHandle};
use huabridge_store::credential_file::FileCredentialStore;
use huabridge_transport::swift_helper::process::{OpenOptions, SwiftHelper, SwiftHelperDiscovery};
use huabridge_transport::{
    DeviceRef, Discovery, DynTransport, ServiceRecord, Transport, TransportError,
};

use crate::output::CliError;

/// The Huawei RFCOMM service UUID (`BluetoothClient.huaweiServiceUUID`).
pub const HUAWEI_SERVICE_UUID: &str = "82FF3820-8411-400C-B85A-55BDB32CF060";

/// Default per-request deadline, the Swift `Options.timeout` default.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(12);

/// The address `diagnose` uses when only the controller state is wanted; obviously fake.
const CONTROLLER_PROBE_ADDRESS: &str = "00:00:00:00:00:00";

/// Per-invocation connection switches.
///
/// These are diagnostics only and come from explicit CLI flags. Nothing here reads the environment,
/// so the desktop app and a packaged build cannot inherit an experiment from a shell profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectSwitches {
    /// `--experiment-configure`.
    pub experiment_configure: bool,
    /// `--experiment-main-device`.
    pub experiment_main_device: bool,
    /// `--experiment-datasync-reply`.
    pub experiment_datasync_reply: DataSyncReply,
    /// `--experiment-gb-init`.
    pub experiment_gb_init: bool,
    /// The per-connection `1a/05` submission; `--no-submit-account` leaves it off.
    pub submit_account: bool,
}

impl Default for ConnectSwitches {
    fn default() -> Self {
        Self {
            experiment_configure: false,
            experiment_main_device: false,
            experiment_datasync_reply: DataSyncReply::Off,
            experiment_gb_init: false,
            submit_account: true,
        }
    }
}

impl ConnectSwitches {
    /// Applies every switch to one connection's options.
    fn apply<'a>(self, options: ConnectOptions<'a>) -> ConnectOptions<'a> {
        options
            .with_experiment_configure(self.experiment_configure)
            .with_experiment_main_device(self.experiment_main_device)
            .with_experiment_datasync_reply(self.experiment_datasync_reply)
            .with_experiment_gb_init(self.experiment_gb_init)
            .with_submit_account(self.submit_account)
    }
}

/// Which transport a command uses.
#[derive(Debug, Clone)]
enum Kind {
    /// `--sim` / `--sim-files`.
    Sim {
        model: SimModel,
        scenario: Scenario,
        replay: Option<Arc<ReplayStore>>,
    },
    /// The macOS Swift helper (`huabridge-bt-helper`).
    Live,
}

/// The command's selected watch, credentials and model profile.
pub struct Backend {
    kind: Kind,
    address: String,
    device_name: String,
    profile: Option<DeviceProfile>,
    store: FileCredentialStore,
    timeout: Duration,
    switches: ConnectSwitches,
}

impl Backend {
    /// Parses a `--sim` scenario name.
    ///
    /// # Errors
    ///
    /// [`CliError::Usage`] naming the accepted scenarios.
    pub fn scenario_from_name(name: &str) -> Result<Scenario, CliError> {
        match name {
            "default" => Ok(Scenario::Default),
            "first-bind" => Ok(Scenario::FirstBind),
            "resume-bind" => Ok(Scenario::ResumeBind),
            "forgotten-step1" => Ok(Scenario::ForgottenStep1),
            "bad-proof" => Ok(Scenario::BadProof),
            "phone-busy" => Ok(Scenario::PhoneBusy),
            "drop-mid-file" => Ok(Scenario::DropMidFile),
            "slow-link" => Ok(Scenario::SlowLink),
            "unknown-model" => Ok(Scenario::UnknownModel),
            other => Err(CliError::usage(format!(
                "Unknown simulator scenario {other}; use default, first-bind, resume-bind, \
                 forgotten-step1, bad-proof, phone-busy, drop-mid-file, slow-link or unknown-model"
            ))),
        }
    }

    /// The simulator backend the `--sim` switch selects.
    ///
    /// # Errors
    ///
    /// [`CliError::Failure`] when the credential file location cannot be resolved.
    pub fn for_sim(
        model: SimModel,
        scenario: Scenario,
        replay: Option<Arc<ReplayStore>>,
        address: String,
        timeout: Duration,
        switches: ConnectSwitches,
    ) -> Result<Self, CliError> {
        let config = SimConfig::for_scenario(scenario).with_model(model);
        let device_name = config.device_name().to_owned();
        // The Fit 4 keeps its verified profile; every other model resolves through the same
        // registry lookup a live watch would use. The experimental Fit family variants therefore
        // get their own experimental rows with inherited `Quirks::WATCH_FIT_4`, and the
        // MagicWatch 2 keeps its `Support::Unverified`, `Quirks::NONE` plaintext-transaction row.
        let profile = match model {
            SimModel::WatchFit4 => DeviceProfile::watch_fit_4(),
            _ => Registry::global()
                .lookup(&device_name)
                .cloned()
                .unwrap_or_else(|| DeviceProfile::unverified(&device_name)),
        };
        Ok(Self {
            kind: Kind::Sim {
                model,
                scenario,
                replay,
            },
            address,
            device_name,
            profile: Some(profile),
            store: credential_store()?,
            timeout,
            switches,
        })
    }

    /// The macOS helper backend.
    ///
    /// # Errors
    ///
    /// [`CliError::Failure`] when the credential file location cannot be resolved.
    pub fn for_live(
        address: String,
        timeout: Duration,
        switches: ConnectSwitches,
    ) -> Result<Self, CliError> {
        Ok(Self {
            kind: Kind::Live,
            address,
            device_name: "Unknown device".to_owned(),
            profile: None,
            store: credential_store()?,
            timeout,
            switches,
        })
    }

    /// True when the simulator is selected.
    #[must_use]
    pub const fn is_sim(&self) -> bool {
        matches!(&self.kind, Kind::Sim { .. })
    }

    /// The address every request is sent to.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The name used in output and `meta.json`: never the address.
    #[must_use]
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// The filesystem credential store every session uses.
    #[must_use]
    pub fn store(&self) -> &FileCredentialStore {
        &self.store
    }

    /// The per-request deadline the command selected.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Resolves the model name and profile before a session opens.
    ///
    /// The simulator advertises a synthetic Fit 4 name that carries no serial, so the profile is
    /// the verified `Quirks::WATCH_FIT_4` row instead of a registry lookup. The live path asks the
    /// helper for the paired device name and looks it up, as `BluetoothClient.resolveDevice` does.
    ///
    /// # Errors
    ///
    /// [`CliError::Failure`] when the device is not visible to macOS or its model is not in the
    /// registry.
    pub async fn prepare_session(&mut self) -> Result<DeviceProfile, CliError> {
        if let Some(profile) = &self.profile {
            return Ok(profile.clone());
        }
        let name = self.live_device_name().await?;
        let Some(profile) = Registry::global().lookup(&name) else {
            return Err(CliError::failure(format!(
                "{name} is not in the model registry; only models with a verified profile can connect"
            )));
        };
        self.device_name = name;
        self.profile = Some(profile.clone());
        Ok(profile.clone())
    }

    /// The registry profile for `diagnose --report`, without refusing an unknown name.
    ///
    /// Unlike [`Backend::prepare_session`], an unrecognised or invisible live name is reported as
    /// `None` so the report can still show the SDP and host facts. The simulator's profile is
    /// already fixed to the Watch Fit 4. A live helper failure is treated as "the name is not
    /// visible" because the radio-free `diagnose` call in the same command already reports a
    /// broken helper.
    pub async fn report_profile(&self) -> Option<DeviceProfile> {
        if let Some(profile) = &self.profile {
            return Some(profile.clone());
        }
        let name = self.live_device_name().await.ok()?;
        Registry::global().lookup(&name).cloned()
    }

    /// The paired name of the live device, or an error when macOS does not know the address.
    async fn live_device_name(&self) -> Result<String, CliError> {
        let helper = SwiftHelper::spawn_resolved()
            .await
            .map_err(|error| helper_error(&error))?;
        let devices = helper
            .discovery()
            .paired_devices()
            .await
            .map_err(|error| helper_error(&error));
        let name = devices.and_then(|devices| {
            find_device(&devices, &self.address)
                .and_then(|device| device.name.clone())
                .ok_or_else(|| {
                    CliError::failure(
                        "No macOS Bluetooth device object is available for this address. \
                         Pair/discoverability may be required; this tool does not pair devices.",
                    )
                })
        });
        // Discovery needs no channel, so the helper is done and must not linger.
        helper.shutdown().await;
        name
    }

    /// Devices already paired with this machine.
    ///
    /// # Errors
    ///
    /// The helper failure on macOS; the simulator never fails.
    pub async fn paired_devices(&self) -> Result<Vec<DeviceRef>, CliError> {
        match &self.kind {
            Kind::Sim {
                model, scenario, ..
            } => Ok(sim_discovery(*model, *scenario)
                .paired_devices()
                .await
                .map_err(|error| helper_error(&error))?),
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved()
                    .await
                    .map_err(|error| helper_error(&error))?;
                let devices = helper
                    .discovery()
                    .paired_devices()
                    .await
                    .map_err(|error| helper_error(&error));
                helper.shutdown().await;
                devices
            }
        }
    }

    /// One bounded inquiry.
    ///
    /// # Errors
    ///
    /// The helper failure on macOS; the simulator never fails.
    pub async fn scan(&self, timeout: Duration) -> Result<Vec<DeviceRef>, CliError> {
        match &self.kind {
            Kind::Sim {
                model, scenario, ..
            } => Ok(sim_discovery(*model, *scenario)
                .scan(timeout)
                .await
                .map_err(|error| helper_error(&error))?),
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved()
                    .await
                    .map_err(|error| helper_error(&error))?;
                let devices = helper
                    .discovery()
                    .scan(timeout)
                    .await
                    .map_err(|error| helper_error(&error));
                helper.shutdown().await;
                devices
            }
        }
    }

    /// SDP records for the configured address.
    ///
    /// # Errors
    ///
    /// The helper failure on macOS; the simulator returns one record for its own address.
    pub async fn services(&self) -> Result<Vec<ServiceRecord>, CliError> {
        match &self.kind {
            Kind::Sim {
                model, scenario, ..
            } => Ok(sim_discovery(*model, *scenario)
                .services(&self.address)
                .await
                .map_err(|error| helper_error(&error))?),
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved()
                    .await
                    .map_err(|error| helper_error(&error))?;
                let services = helper
                    .discovery()
                    .services(&self.address)
                    .await
                    .map_err(|error| helper_error(&error));
                helper.shutdown().await;
                services
            }
        }
    }

    /// Radio-free diagnosis: the helper's `diagnose` result on macOS, a synthetic map offline.
    ///
    /// # Errors
    ///
    /// The helper failure on macOS.
    pub async fn diagnose(&self) -> Result<Map<String, Value>, CliError> {
        match &self.kind {
            Kind::Sim { scenario, .. } => Ok(sim_diagnosis(*scenario)),
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved()
                    .await
                    .map_err(|error| helper_error(&error))?;
                let diagnosis = diagnose(&helper.discovery(), &self.address).await;
                helper.shutdown().await;
                diagnosis
            }
        }
    }

    /// Controller state for `doctor`. No address is involved.
    ///
    /// # Errors
    ///
    /// The helper failure on macOS.
    pub async fn controller(&self) -> Result<(bool, String), CliError> {
        if self.is_sim() {
            return Ok((false, "unavailable".to_owned()));
        }
        let helper = SwiftHelper::spawn_resolved()
            .await
            .map_err(|error| helper_error(&error))?;
        let diagnosis = diagnose(&helper.discovery(), CONTROLLER_PROBE_ADDRESS).await;
        helper.shutdown().await;
        let diagnosis = diagnosis?;
        let powered = diagnosis
            .get("controllerPowered")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok((powered, if powered { "on" } else { "off" }.to_owned()))
    }

    /// Opens the session `pair` uses, recovering once from a rejected stored credential.
    ///
    /// The shared [`pair_recovering`] flow owns the retry. This method owns link creation: each
    /// attempt gets a fresh helper link or virtual watch, so the failed HiChain exchange can never
    /// leak into the first bind. For `--sim`, the retry uses the `first-bind` scenario because a
    /// watch that forgot the pairing is an unbound watch; the real watch is in that state after a
    /// reset, and no simulator scenario models "holds a token it will not accept".
    ///
    /// # Errors
    ///
    /// Every [`ConnectError`] as a [`CliError::Failure`], and the helper spawn failure.
    pub async fn connect_pair(
        &self,
        account: &Account,
        progress: &mut dyn ProgressSink,
        announce: &mut (dyn FnMut(&str) + Send),
    ) -> Result<Connected, CliError> {
        let profile = self
            .profile
            .as_ref()
            .ok_or_else(|| CliError::failure("the model profile was not resolved"))?;
        let spacing = if matches!(self.kind, Kind::Sim { .. }) {
            std::time::Duration::ZERO
        } else {
            LIVE_REQUEST_SPACING
        };
        let address = self.address.clone();
        let timeout = self.timeout;
        let open_kind = self.kind.clone();
        let opens = std::cell::Cell::new(0_u32);
        let mut open = move || {
            let attempt = opens.get() + 1;
            opens.set(attempt);
            let kind = match &open_kind {
                Kind::Sim {
                    model,
                    scenario,
                    replay,
                } => {
                    // A rejected stored pairing means the watch forgot this Mac: model that as the
                    // unbound `first-bind` scenario on the retry.
                    let scenario = if attempt == 1 {
                        *scenario
                    } else {
                        Scenario::FirstBind
                    };
                    Kind::Sim {
                        model: *model,
                        scenario,
                        replay: replay.clone(),
                    }
                }
                Kind::Live => Kind::Live,
            };
            open_pair_link(kind, address.clone(), timeout)
        };
        let mut attempt = CliPairConnect {
            profile,
            store: &self.store,
            account,
            address: &self.address,
            device_name: &self.device_name,
            timeout,
            spacing,
            pause: if matches!(self.kind, Kind::Sim { .. }) {
                Duration::ZERO
            } else {
                PAIR_RECOVERY_PAUSE
            },
            switches: self.switches,
        };
        let session = pair_recovering(
            &mut open,
            &self.store,
            account,
            Some(&self.address),
            progress,
            &mut attempt,
            announce,
        )
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
        Ok(Connected { session })
    }

    /// Opens one byte link without authenticating.
    ///
    /// `probe` is the only caller: it sends exactly one `01/01` request and closes the link. The
    /// transport owns the helper child, so closing or dropping the link terminates it.
    ///
    /// # Errors
    ///
    /// [`CliError::Failure`] when the helper cannot start or the simulator cannot run.
    pub async fn open_link(&self) -> Result<Link, CliError> {
        match &self.kind {
            Kind::Sim {
                model,
                scenario,
                replay,
            } => {
                let (transport, _watch) =
                    SimTransport::start(sim_config(*model, *scenario, replay.as_ref()))
                        .map_err(|error| CliError::failure(error.to_string()))?;
                Ok(Link {
                    transport: huabridge_transport::boxed(transport),
                })
            }
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved()
                    .await
                    .map_err(|error| CliError::failure(error.to_string()))?;
                // The transport keeps the helper process alive; dropping the handle is enough and
                // must not terminate the child now.
                let transport = helper
                    .open(OpenOptions::new(self.address.clone(), self.timeout))
                    .await
                    .map_err(|error| CliError::failure(error.to_string()))?;
                Ok(Link {
                    transport: huabridge_transport::boxed(transport),
                })
            }
        }
    }

    /// Opens one upload session for `music upload`, and one more for every reconnect.
    ///
    /// The session's intent is [`SessionIntent::UploadMusic`], so `huabridge_proto::policy` allows only
    /// the `28`/`25/09` traffic of an upload even though the capabilities read ran on its own
    /// session. On `--sim` the virtual watch is narrowed to `Intent::UploadMusic` as well; each
    /// call starts a fresh virtual watch, which is what a reconnect to a real watch is.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] when the helper cannot start or open the link, or the handshake fails.
    pub async fn open_upload(
        &self,
        account: &Account,
        profile: &DeviceProfile,
    ) -> Result<Connected, ConnectError> {
        let options = self
            .switches
            .apply(ConnectOptions::new(
                SessionIntent::UploadMusic,
                &SystemClock,
            ))
            .with_identity_check(true)
            .with_device_address(&self.address)
            .with_watch_name(&self.device_name)
            .with_timeout(self.timeout)
            .with_overall_timeout(overall_timeout(self.timeout))
            .with_request_spacing(if self.is_sim() {
                Duration::ZERO
            } else {
                LIVE_REQUEST_SPACING
            });
        match &self.kind {
            Kind::Sim {
                model,
                scenario,
                replay,
            } => {
                let config = sim_config(*model, *scenario, replay.as_ref())
                    .with_intent(huabridge_proto::policy::Intent::UploadMusic);
                let (transport, _watch) = SimTransport::start(config)?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved().await?;
                // The transport owns the child; it terminates it when the session closes.
                let transport = helper
                    .open(OpenOptions::new(self.address.clone(), self.timeout))
                    .await?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
        }
    }

    /// Opens one music delete session for `music delete`.
    ///
    /// The session's intent is [`SessionIntent::MusicManage`], so `huabridge_proto::policy` allows only
    /// the `25/08` operation traffic of a delete. The CLI runs the delete on this one connection;
    /// there is no second session and no reconnect. On `--sim` the virtual watch is narrowed to
    /// `Intent::MusicManage` as well.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] when the helper cannot start or open the link, or the handshake fails.
    pub async fn open_manage(
        &self,
        account: &Account,
        profile: &DeviceProfile,
    ) -> Result<Connected, ConnectError> {
        let options = self
            .switches
            .apply(ConnectOptions::new(
                SessionIntent::MusicManage,
                &SystemClock,
            ))
            .with_identity_check(true)
            .with_device_address(&self.address)
            .with_watch_name(&self.device_name)
            .with_timeout(self.timeout)
            .with_overall_timeout(overall_timeout(self.timeout))
            .with_request_spacing(if self.is_sim() {
                Duration::ZERO
            } else {
                LIVE_REQUEST_SPACING
            });
        match &self.kind {
            Kind::Sim {
                model,
                scenario,
                replay,
            } => {
                let config = sim_config(*model, *scenario, replay.as_ref())
                    .with_intent(huabridge_proto::policy::Intent::MusicManage);
                let (transport, _watch) = SimTransport::start(config)?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved().await?;
                // The transport owns the child; it terminates it when the session closes.
                let transport = helper
                    .open(OpenOptions::new(self.address.clone(), self.timeout))
                    .await?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
        }
    }

    /// Opens one watchface manage session for `watchfaces activate|delete`.
    ///
    /// The session's intent is [`SessionIntent::WatchfaceManage`], so `huabridge_proto::policy` allows
    /// only the `27/01`/`27/02`/`27/06` reads and the single `27/03` operation. The operation is
    /// run on this one connection; the list is read before and after it. On `--sim` the virtual
    /// watch is narrowed to `Intent::WatchfaceManage` as well.
    ///
    /// # Errors
    ///
    /// [`ConnectError`] when the helper cannot start or open the link, or the handshake fails.
    pub async fn open_watchface_manage(
        &self,
        account: &Account,
        profile: &DeviceProfile,
    ) -> Result<Connected, ConnectError> {
        let options = self
            .switches
            .apply(ConnectOptions::new(
                SessionIntent::WatchfaceManage,
                &SystemClock,
            ))
            .with_identity_check(true)
            .with_device_address(&self.address)
            .with_watch_name(&self.device_name)
            .with_timeout(self.timeout)
            .with_overall_timeout(overall_timeout(self.timeout))
            .with_request_spacing(if self.is_sim() {
                Duration::ZERO
            } else {
                LIVE_REQUEST_SPACING
            });
        match &self.kind {
            Kind::Sim {
                model,
                scenario,
                replay,
            } => {
                let config = sim_config(*model, *scenario, replay.as_ref())
                    .with_intent(huabridge_proto::policy::Intent::WatchfaceManage);
                let (transport, _watch) = SimTransport::start(config)?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
            Kind::Live => {
                let helper = SwiftHelper::spawn_resolved().await?;
                // The transport owns the child; it terminates it when the session closes.
                let transport = helper
                    .open(OpenOptions::new(self.address.clone(), self.timeout))
                    .await?;
                let session =
                    connect_with(transport, profile, &self.store, account, options).await?;
                Ok(Connected { session })
            }
        }
    }

    /// Builds the per-area opener `fetch` uses.
    ///
    /// # Errors
    ///
    /// [`CliError::Failure`] when the session profile was not prepared.
    pub fn opener(&self, account: Account, profile: DeviceProfile) -> Result<CliOpener, CliError> {
        match &self.kind {
            Kind::Sim {
                model,
                scenario,
                replay,
            } => Ok(CliOpener::Sim(SimOpener {
                profile,
                model: *model,
                scenario: *scenario,
                replay: replay.clone(),
                store: self.store.clone(),
                account,
                device_name: self.device_name.clone(),
                timeout: self.timeout,
                switches: self.switches,
                handles: Vec::new(),
            })),
            Kind::Live => Ok(CliOpener::Live(LiveOpener {
                profile,
                address: self.address.clone(),
                store: self.store.clone(),
                account,
                device_name: self.device_name.clone(),
                timeout: self.timeout,
                switches: self.switches,
            })),
        }
    }
}

/// An authenticated session.
pub struct Connected {
    /// The authenticated session; its transport owns the link, including a live helper child.
    pub session: AuthenticatedSession,
}

/// One pairing link, boxed so `pair_recovering` can retry it.
struct PairTransport {
    transport: DynTransport,
}

impl Transport for PairTransport {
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

/// Opens one fresh pairing link. Dropping the result closes it and its helper.
async fn open_pair_link(
    kind: Kind,
    address: String,
    timeout: Duration,
) -> Result<DynTransport, TransportError> {
    match kind {
        Kind::Sim {
            model,
            scenario,
            replay,
        } => {
            let (transport, _watch) =
                SimTransport::start(sim_config(model, scenario, replay.as_ref()))?;
            Ok(huabridge_transport::boxed(transport))
        }
        Kind::Live => {
            let helper = SwiftHelper::spawn_resolved().await?;
            // The transport keeps the child alive and terminates it on close; the handle is no
            // longer needed once the channel is open.
            let transport = helper.open(OpenOptions::new(address, timeout)).await?;
            Ok(huabridge_transport::boxed(PairTransport {
                transport: huabridge_transport::boxed(transport),
            }))
        }
    }
}

/// The CLI's one confirmed `pair` attempt, shared by the first try and the rebind.
struct CliPairConnect<'a> {
    profile: &'a DeviceProfile,
    store: &'a FileCredentialStore,
    account: &'a Account,
    address: &'a str,
    /// The watch name the main-device experiment's `01/3e` carries.
    device_name: &'a str,
    timeout: Duration,
    spacing: Duration,
    pause: Duration,
    switches: ConnectSwitches,
}

impl PairConnect for CliPairConnect<'_> {
    fn connect<'a>(
        &'a mut self,
        transport: DynTransport,
        progress: &'a mut dyn ProgressSink,
    ) -> PairAttemptFuture<'a> {
        let options = self
            .switches
            .apply(ConnectOptions::new(
                SessionIntent::Pair(BindConsent::Confirmed),
                &SystemClock,
            ))
            .with_device_address(self.address)
            .with_watch_name(self.device_name)
            .with_timeout(self.timeout)
            .with_overall_timeout(overall_timeout(self.timeout))
            .with_request_spacing(self.spacing)
            .with_progress(progress);
        boxed_pair_attempt(connect_with(
            transport,
            self.profile,
            self.store,
            self.account,
            options,
        ))
    }

    fn recovery_pause(&self) -> Duration {
        self.pause
    }
}

/// One open byte link. The transport owns the link, including a live helper child.
pub struct Link {
    /// The transport the channel frames over.
    pub transport: huabridge_transport::DynTransport,
}

/// The per-area `SessionOpener` for either transport.
pub enum CliOpener {
    /// In-process virtual watch.
    Sim(SimOpener),
    /// macOS helper child process.
    Live(LiveOpener),
}

impl CliOpener {
    /// Addresses whose virtual watch saw a policy violation; always empty on the live path.
    ///
    /// The simulator records a host-to-watch command that `huabridge_proto::policy` refused, so a
    /// non-empty list is a bug in the CLI or a reader.
    #[must_use]
    pub fn violations(&self) -> Vec<(u8, u8)> {
        match self {
            Self::Sim(opener) => opener
                .handles
                .iter()
                .flat_map(|handle| {
                    handle
                        .violations()
                        .into_iter()
                        .map(|violation| (violation.service, violation.command))
                })
                .collect(),
            Self::Live(_) => Vec::new(),
        }
    }
}

impl SessionOpener for CliOpener {
    async fn open(
        &mut self,
        area: huabridge_proto::policy::Area,
    ) -> Result<AuthenticatedSession, ConnectError> {
        match self {
            Self::Sim(opener) => opener.open(area).await,
            Self::Live(opener) => opener.open(area).await,
        }
    }
}

/// One virtual watch per area, all on the `--sim` scenario.
pub struct SimOpener {
    profile: DeviceProfile,
    model: SimModel,
    scenario: Scenario,
    replay: Option<Arc<ReplayStore>>,
    store: FileCredentialStore,
    account: Account,
    /// The watch name the main-device experiment's `01/3e` carries.
    device_name: String,
    timeout: Duration,
    switches: ConnectSwitches,
    handles: Vec<SimWatchHandle>,
}

impl SessionOpener for SimOpener {
    async fn open(
        &mut self,
        area: huabridge_proto::policy::Area,
    ) -> Result<AuthenticatedSession, ConnectError> {
        let config = sim_config(self.model, self.scenario, self.replay.as_ref());
        let (transport, watch) = SimTransport::start(config).map_err(ConnectError::Transport)?;
        self.handles.push(watch);
        connect_with(
            transport,
            &self.profile,
            &self.store,
            &self.account,
            self.switches
                .apply(ConnectOptions::new(
                    SessionIntent::Fetch(area),
                    &SystemClock,
                ))
                .with_device_address(SIM_ADDRESS)
                .with_watch_name(&self.device_name)
                .with_timeout(self.timeout)
                .with_overall_timeout(overall_timeout(self.timeout)),
        )
        .await
    }
}

/// One helper child process per area, owned by that area's transport.
pub struct LiveOpener {
    profile: DeviceProfile,
    address: String,
    store: FileCredentialStore,
    account: Account,
    /// The watch name the main-device experiment's `01/3e` carries.
    device_name: String,
    timeout: Duration,
    switches: ConnectSwitches,
}

impl SessionOpener for LiveOpener {
    async fn open(
        &mut self,
        area: huabridge_proto::policy::Area,
    ) -> Result<AuthenticatedSession, ConnectError> {
        let helper = SwiftHelper::spawn_resolved()
            .await
            .map_err(ConnectError::Transport)?;
        // `SwiftHelper::open` terminates the child when the open fails or times out, so a pending
        // open can never be completed later by a helper that stayed alive.
        let transport = helper
            .open(OpenOptions::new(self.address.clone(), self.timeout))
            .await
            .map_err(ConnectError::Transport)?;
        let session = connect_with(
            transport,
            &self.profile,
            &self.store,
            &self.account,
            self.switches
                .apply(ConnectOptions::new(
                    SessionIntent::Fetch(area),
                    &SystemClock,
                ))
                .with_device_address(&self.address)
                .with_watch_name(&self.device_name)
                .with_timeout(self.timeout)
                .with_overall_timeout(overall_timeout(self.timeout))
                .with_request_spacing(LIVE_REQUEST_SPACING),
        )
        .await;
        let session = match session {
            Ok(session) => session,
            Err(error) => {
                // The failed connection dropped its transport, which kills the child; awaiting the
                // exit here keeps a failed area from leaving a process behind.
                helper.shutdown().await;
                return Err(error);
            }
        };
        Ok(session)
    }
}

/// The credential file from `HUABRIDGE_CREDENTIALS_FILE` or `~/.config/huabridge/credentials.json`.
fn credential_store() -> Result<FileCredentialStore, CliError> {
    FileCredentialStore::from_environment().map_err(|error| {
        CliError::failure(format!(
            "the credential file location is unavailable: {error}"
        ))
    })
}

/// The simulator configuration for one scenario and optional replay directory.
fn sim_config(model: SimModel, scenario: Scenario, replay: Option<&Arc<ReplayStore>>) -> SimConfig {
    let config = SimConfig::for_scenario(scenario).with_model(model);
    match replay {
        Some(replay) => config.with_replay(Arc::clone(replay)),
        None => config,
    }
}

/// Simulator discovery for one scenario.
fn sim_discovery(model: SimModel, scenario: Scenario) -> SimDiscovery {
    SimDiscovery::for_model(model, scenario)
}

/// The whole deadline the Swift CLI uses: `max(timeout, 20) + 60` seconds.
fn overall_timeout(timeout: Duration) -> Duration {
    Duration::from_secs(timeout.as_secs().max(20).saturating_add(60))
}

/// Loads `--sim-files` as a replay store.
///
/// # Errors
///
/// [`CliError::Failure`] with the replay loader's message (the path the user typed, no data).
pub fn load_replay(directory: &Path) -> Result<Arc<ReplayStore>, CliError> {
    ReplayStore::load(directory)
        .map(Arc::new)
        .map_err(|error| CliError::failure(error.to_string()))
}

/// The helper's `diagnose` map with the Swift CLI's two added keys.
async fn diagnose(
    discovery: &SwiftHelperDiscovery,
    address: &str,
) -> Result<Map<String, Value>, CliError> {
    discovery
        .diagnose(address)
        .await
        .map_err(|error| helper_error(&error))
}

/// Finds a device by address, comparing only hex digits.
#[must_use]
pub fn find_device<'a>(devices: &'a [DeviceRef], address: &str) -> Option<&'a DeviceRef> {
    let wanted = address_digits(address);
    devices
        .iter()
        .find(|device| address_digits(&device.address) == wanted)
}

/// Upper-case hex digits of an address, so `aa-bb-…` and `AA:BB:…` compare equal.
#[must_use]
pub fn address_digits(address: &str) -> String {
    address
        .chars()
        .filter(char::is_ascii_hexdigit)
        .flat_map(char::to_uppercase)
        .collect()
}

/// Canonical spelling: `-` becomes `:`, everything upper-case (Swift `normalizeAddress`).
#[must_use]
pub fn normalize_address(address: &str) -> String {
    address.replace('-', ":").to_uppercase()
}

/// A helper failure with the transport message, never an address or payload.
fn helper_error(error: &TransportError) -> CliError {
    CliError::failure(error.to_string())
}

/// The simulator's radio-free diagnosis, in the helper's shape.
fn sim_diagnosis(scenario: Scenario) -> Map<String, Value> {
    // The simulator advertises exactly one paired device, whatever the scenario.
    let name = SimConfig::for_scenario(scenario).device_name();
    let mut map = Map::new();
    map.insert(
        "bluetoothAuthorization".to_owned(),
        Value::String("allowedAlways".to_owned()),
    );
    map.insert("controllerPowered".to_owned(), Value::Bool(false));
    map.insert("pairedDeviceCount".to_owned(), Value::from(1));
    map.insert("foundInPairedDevices".to_owned(), Value::Bool(true));
    map.insert("deviceObject".to_owned(), Value::Bool(true));
    map.insert("isPaired".to_owned(), Value::Bool(true));
    map.insert("isConnected".to_owned(), Value::Bool(false));
    map.insert(
        "classOfDevice".to_owned(),
        Value::String("0x000000".to_owned()),
    );
    map.insert("cachedServiceCount".to_owned(), Value::from(1));
    map.insert(
        "cachedServiceNames".to_owned(),
        Value::Array(vec![Value::String(name.to_owned())]),
    );
    map.insert("cachedHuaweiRecord".to_owned(), Value::Bool(true));
    map.insert(
        "cachedHuaweiRFCOMMChannel".to_owned(),
        Value::from(huabridge_sim::transport::SIM_RFCOMM_CHANNEL),
    );
    map
}

/// Converts an aligned progress event to the Swift CLI's `… stage` line.
///
/// Port of the `progress: (String) -> Void` closures in `CommandLine.swift` and
/// `PairingClient.swift`: redacted stage names only.
pub fn describe_progress(event: &ProgressEvent) -> Option<String> {
    match event {
        ProgressEvent::Started(stage) => Some(format!("… {}", stage.as_str())),
        ProgressEvent::Finished(_) => None,
        ProgressEvent::Failed { stage, reason } => {
            Some(format!("… {} failed: {reason}", stage.as_str()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_names_cover_the_documented_table() {
        for (name, scenario) in [
            ("default", Scenario::Default),
            ("first-bind", Scenario::FirstBind),
            ("resume-bind", Scenario::ResumeBind),
            ("forgotten-step1", Scenario::ForgottenStep1),
            ("bad-proof", Scenario::BadProof),
            ("phone-busy", Scenario::PhoneBusy),
            ("drop-mid-file", Scenario::DropMidFile),
            ("slow-link", Scenario::SlowLink),
            ("unknown-model", Scenario::UnknownModel),
        ] {
            assert_eq!(
                Backend::scenario_from_name(name).expect("scenario"),
                scenario
            );
        }
        assert!(Backend::scenario_from_name("nope").is_err());
    }

    #[test]
    fn addresses_compare_on_their_hex_digits() {
        assert_eq!(normalize_address("aa-bb-cc-dd-ee-ff"), "AA:BB:CC:DD:EE:FF");
        assert_eq!(address_digits("aa:bb:cc:dd:ee:ff"), "AABBCCDDEEFF");
        let devices = vec![DeviceRef {
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            name: Some("watch".to_owned()),
            kind: huabridge_transport::DeviceKind::Classic,
        }];
        assert!(find_device(&devices, "aa-bb-cc-dd-ee-ff").is_some());
        assert!(find_device(&devices, "FF:FF:FF:00:00:01").is_none());
    }

    #[test]
    fn the_overall_deadline_matches_the_swift_formula() {
        assert_eq!(
            overall_timeout(Duration::from_secs(5)),
            Duration::from_secs(80)
        );
        assert_eq!(
            overall_timeout(Duration::from_secs(35)),
            Duration::from_secs(95)
        );
    }

    #[test]
    fn progress_lines_are_redacted_stage_names() {
        assert_eq!(
            describe_progress(&ProgressEvent::Started(
                huabridge_session::ConnectStage::LinkParameters
            )),
            Some("… linkParameters".to_owned())
        );
        assert_eq!(
            describe_progress(&ProgressEvent::Finished(
                huabridge_session::ConnectStage::Authenticating
            )),
            None
        );
        let failed = describe_progress(&ProgressEvent::Failed {
            stage: huabridge_session::ConnectStage::Negotiation,
            reason: "refused".to_owned(),
        });
        assert_eq!(failed, Some("… negotiation failed: refused".to_owned()));
    }
}
