//! Linux Bluetooth Classic transport: RFCOMM over BlueZ.
//!
//! **Unverified on real hardware.** This module is compiled only on Linux. It uses the same
//! [`Transport`]/[`Discovery`] contracts as the macOS Swift helper, so the session layer cannot
//! tell the two apart. `docs/linux.md` records the design, the BlueZ mapping and the live checks
//! still owed before support can be called verified.
//!
//! - Paired devices, inquiry and the BlueZ service cache come from the D-Bus API through `bluer`.
//! - Opening a channel asks BlueZ to resolve the service's RFCOMM channel through a registered
//!   client profile (SDP). A caller can override the channel explicitly; the documentation's
//!   Watch Fit 4 channel (16) is an opt-in fallback, never a silent default.
//! - The bytes go through [`crate::rfcomm::Link`], which keeps the macOS helper's write and close
//!   semantics. Frame decoding stays in `huabridge_proto`.
//!
//! Privacy: this module never logs or returns an address it was given. BlueZ's own message text is
//! not propagated, because some D-Bus errors embed the address; only the failure class is mapped.

use std::collections::HashSet;
use std::io;
use std::pin::Pin;
use std::time::Duration;

use bluer::rfcomm::{Profile, ProfileHandle, ReqError, Role, SocketAddr, Stream};
use bluer::{
    Adapter, AdapterEvent, Address, Device, DiscoveryFilter, DiscoveryTransport, ErrorKind,
    Session, Uuid,
};
use serde_json::{Map, Value};

use crate::rfcomm::{self, BluetoothFailure, ChannelRequest, DEFAULT_WRITE_TIMEOUT, Link};
use crate::swift_helper::protocol::HUAWEI_SERVICE_UUID;
use crate::{DeviceKind, DeviceRef, Discovery, ServiceRecord, Transport, TransportError};

/// How to open the RFCOMM channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenOptions {
    /// Device address as printed by `bluetoothctl` (upper or lower case).
    pub address: String,
    /// Service UUID to resolve through SDP.
    pub uuid: String,
    /// Explicit channel, skipping SDP.
    pub channel: Option<u8>,
    /// Deadline for SDP and the RFCOMM open.
    pub timeout: Duration,
    /// Watch Fit 4's documented channel, used only when [`Self::channel`] is unset.
    pub documented_channel: Option<u8>,
}

impl OpenOptions {
    /// Options for the Huawei service on `address`.
    #[must_use]
    pub fn new(address: impl Into<String>, timeout: Duration) -> Self {
        Self {
            address: address.into(),
            uuid: HUAWEI_SERVICE_UUID.to_owned(),
            channel: None,
            timeout,
            documented_channel: None,
        }
    }

    /// Uses an explicit RFCOMM channel and skips SDP.
    #[must_use]
    pub fn with_channel(mut self, channel: u8) -> Self {
        self.channel = Some(channel);
        self
    }

    /// Allows the documented Watch Fit 4 channel when SDP is not available.
    ///
    /// Callers should set this only for a profile that the registry positively identifies as the
    /// verified Watch Fit 4; it is an observation, not a registry fact.
    #[must_use]
    pub fn with_documented_fit4_fallback(mut self) -> Self {
        self.documented_channel = Some(rfcomm::DOCUMENTED_FIT4_CHANNEL);
        self
    }
}

/// A live BlueZ connection used for discovery and opening links.
pub struct BluezHelper {
    session: Session,
    adapter: Adapter,
}

impl BluezHelper {
    /// Connects to `bluetoothd` and selects the default adapter.
    ///
    /// This does not change the adapter's power state: `doctor` and `diagnose` must be able to
    /// report an off adapter. Opening a link or starting a scan powers it on.
    ///
    /// # Errors
    ///
    /// [`TransportError::Unsupported`] when BlueZ is missing or has no adapter.
    pub async fn spawn_resolved() -> Result<Self, TransportError> {
        let session = Session::new().await.map_err(|_| {
            TransportError::Unsupported(
                "BlueZ is unavailable; is the bluetooth service running?".to_owned(),
            )
        })?;
        let adapter = session.default_adapter().await.map_err(|error| {
            if matches!(error.kind, ErrorKind::NotFound | ErrorKind::DoesNotExist) {
                TransportError::Unsupported("no Bluetooth adapter is available".to_owned())
            } else {
                map_bluer_error(error)
            }
        })?;
        Ok(Self { session, adapter })
    }

    /// A discovery view over the same BlueZ adapter.
    #[must_use]
    pub fn discovery(&self) -> BluezDiscovery {
        BluezDiscovery {
            adapter: self.adapter.clone(),
        }
    }

    /// Opens one RFCOMM link and returns it as a boxed transport.
    ///
    /// # Errors
    ///
    /// Every [`TransportError`] the channel resolution, SDP profile or socket reports.
    pub async fn open(&self, options: OpenOptions) -> Result<crate::DynTransport, TransportError> {
        power_on(&self.adapter).await?;
        let transport = open_transport(&self.session, &self.adapter, options).await?;
        Ok(crate::boxed(transport))
    }

    /// Nothing to terminate: BlueZ owns the daemon and the transport owns its socket.
    pub async fn shutdown(self) {}
}

/// BlueZ-backed [`Discovery`].
///
/// The SDP cache exposed over D-Bus lists service UUIDs but not their RFCOMM channels; that
/// channel is resolved by BlueZ when [`BluezHelper::open`] connects through a client profile.
pub struct BluezDiscovery {
    adapter: Adapter,
}

impl BluezDiscovery {
    /// One radio-free diagnosis in the macOS helper's shape.
    ///
    /// # Errors
    ///
    /// [`TransportError`] when the device list cannot be read.
    pub async fn diagnose(&self, address: &str) -> Result<Map<String, Value>, TransportError> {
        let mut map = Map::new();
        map.insert(
            "bluetoothAuthorization".to_owned(),
            Value::String("notApplicable".to_owned()),
        );
        map.insert(
            "controllerPowered".to_owned(),
            Value::Bool(self.adapter.is_powered().await.unwrap_or(false)),
        );

        let wanted = parse_address(address).ok();
        let addresses = self
            .adapter
            .device_addresses()
            .await
            .map_err(map_bluer_error)?;
        let mut paired = 0_u32;
        let mut found = None;
        let mut found_and_paired = false;
        for candidate in addresses {
            let Ok(device) = self.adapter.device(candidate) else {
                continue;
            };
            let is_paired = device.is_paired().await.unwrap_or(false);
            if is_paired {
                paired = paired.saturating_add(1);
            }
            if wanted == Some(candidate) {
                found = Some(device);
                found_and_paired = is_paired;
            }
        }

        map.insert("pairedDeviceCount".to_owned(), Value::from(paired));
        map.insert(
            "foundInPairedDevices".to_owned(),
            Value::Bool(found_and_paired),
        );
        map.insert("deviceObject".to_owned(), Value::Bool(found.is_some()));

        if let Some(device) = found {
            map.insert(
                "isPaired".to_owned(),
                Value::Bool(device.is_paired().await.unwrap_or(false)),
            );
            map.insert(
                "isConnected".to_owned(),
                Value::Bool(device.is_connected().await.unwrap_or(false)),
            );
            if let Ok(Some(class)) = device.class().await {
                map.insert(
                    "classOfDevice".to_owned(),
                    Value::String(format!("0x{class:06x}")),
                );
            }
            if let Ok(Some(uuids)) = device.uuids().await {
                let mut names: Vec<String> = uuids
                    .iter()
                    .map(|uuid| uuid.to_string().to_uppercase())
                    .collect();
                names.sort();
                map.insert("cachedServiceCount".to_owned(), Value::from(names.len()));
                map.insert(
                    "cachedServiceNames".to_owned(),
                    Value::Array(names.iter().cloned().map(Value::String).collect()),
                );
                map.insert(
                    "cachedHuaweiRecord".to_owned(),
                    Value::Bool(names.iter().any(|uuid| uuid == HUAWEI_SERVICE_UUID)),
                );
                // `cachedHuaweiRFCOMMChannel` is unknown: BlueZ does not expose the channel over
                // D-Bus. The report renders a missing value as "not available".
            }
        }
        Ok(map)
    }

    async fn device(&self, address: &str) -> Result<Device, TransportError> {
        let address = parse_address(address)?;
        self.adapter.device(address).map_err(map_bluer_error)
    }
}

impl Discovery for BluezDiscovery {
    async fn paired_devices(&self) -> Result<Vec<DeviceRef>, TransportError> {
        let mut devices = Vec::new();
        for address in self
            .adapter
            .device_addresses()
            .await
            .map_err(map_bluer_error)?
        {
            let Ok(device) = self.adapter.device(address) else {
                continue;
            };
            if !device.is_paired().await.unwrap_or(false) {
                continue;
            }
            devices.push(device_ref(address, &device).await);
        }
        devices.sort_by(|left, right| left.address.cmp(&right.address));
        Ok(devices)
    }

    async fn scan(&self, timeout: Duration) -> Result<Vec<DeviceRef>, TransportError> {
        power_on(&self.adapter).await?;
        self.adapter
            .set_discovery_filter(DiscoveryFilter {
                transport: DiscoveryTransport::Auto,
                ..DiscoveryFilter::default()
            })
            .await
            .map_err(map_bluer_error)?;

        let mut seen = HashSet::new();
        {
            let events = self
                .adapter
                .discover_devices()
                .await
                .map_err(map_bluer_error)?;
            tokio::pin!(events);
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                match tokio::time::timeout_at(deadline, next_event(&mut events)).await {
                    Ok(Some(AdapterEvent::DeviceAdded(address))) => {
                        seen.insert(address);
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
        }

        let mut devices = Vec::new();
        for address in seen {
            if let Ok(device) = self.adapter.device(address) {
                devices.push(device_ref(address, &device).await);
            }
        }
        devices.sort_by(|left, right| left.address.cmp(&right.address));
        Ok(devices)
    }

    async fn services(&self, address: &str) -> Result<Vec<ServiceRecord>, TransportError> {
        let device = self.device(address).await?;
        let mut records: Vec<ServiceRecord> = device
            .uuids()
            .await
            .map_err(map_bluer_error)?
            .unwrap_or_default()
            .into_iter()
            .map(|uuid| ServiceRecord {
                uuid: uuid.to_string().to_uppercase(),
                name: None,
                // The channel is resolved by the SDP profile when a link opens.
                rfcomm_channel: None,
            })
            .collect();
        records.sort_by(|left, right| left.uuid.cmp(&right.uuid));
        Ok(records)
    }

    /// Explicit bond through BlueZ, before the RFCOMM profile opens.
    ///
    /// `Device1.Pair` runs the pairing and lets `bluetoothd`'s agent handle the confirmation; an
    /// already-paired device is reported without touching the radio, as macOS does.
    async fn bond(&self, address: &str) -> Result<bool, TransportError> {
        let device = self.device(address).await?;
        if device.is_paired().await.unwrap_or(false) {
            return Ok(true);
        }
        device.pair().await.map_err(map_bluer_error)?;
        Ok(false)
    }
}

async fn power_on(adapter: &Adapter) -> Result<(), TransportError> {
    let powered = adapter.is_powered().await.map_err(map_bluer_error)?;
    if !powered {
        adapter.set_powered(true).await.map_err(map_bluer_error)?;
    }
    Ok(())
}

async fn device_ref(address: Address, device: &Device) -> DeviceRef {
    let alias = device.alias().await.ok().filter(|name| !name.is_empty());
    let name = match alias {
        Some(alias) => Some(alias),
        None => device.name().await.ok().flatten(),
    };
    // The Class of Device exists only for BR/EDR; an LE-only device has none.
    let kind = match device.class().await {
        Ok(Some(_)) => DeviceKind::Classic,
        _ => DeviceKind::Le,
    };
    DeviceRef {
        address: address.to_string().to_uppercase(),
        name,
        kind,
    }
}

async fn open_transport(
    session: &Session,
    adapter: &Adapter,
    options: OpenOptions,
) -> Result<BluezTransport, TransportError> {
    let address = parse_address(&options.address)?;

    if let Some(channel) = options.channel.or(options.documented_channel) {
        let resolution = rfcomm::resolve_channel(&ChannelRequest {
            explicit: Some(channel),
            service_uuid: &options.uuid,
            records: &[],
            documented_fit4_fallback: false,
        })?;
        tracing::debug!(
            channel = resolution.channel,
            source = ?resolution.source,
            "RFCOMM explicit channel"
        );
        let stream = Stream::connect(SocketAddr::new(address, resolution.channel))
            .await
            .map_err(map_io_error)?;
        return Ok(BluezTransport {
            link: Link::new(stream, DEFAULT_WRITE_TIMEOUT),
            _profile: None,
        });
    }

    let device = adapter.device(address).map_err(map_bluer_error)?;
    let uuid: Uuid = options.uuid.parse().map_err(|_| {
        TransportError::SdpFailed("the service UUID in the open request is invalid".to_owned())
    })?;
    let profile = Profile {
        uuid,
        name: Some("Huawei watch".to_owned()),
        role: Some(Role::Client),
        require_authentication: Some(true),
        // A paired watch is already trusted; do not raise an authorization prompt for each area.
        require_authorization: Some(false),
        auto_connect: Some(false),
        ..Profile::default()
    };
    let mut handle = session
        .register_profile(profile)
        .await
        .map_err(map_bluer_error)?;

    tracing::debug!("RFCOMM SDP profile registered");
    let connect = device.connect_profile(&uuid);
    tokio::pin!(connect);
    let deadline = tokio::time::Instant::now() + options.timeout;
    let mut connected = false;
    loop {
        tokio::select! {
            result = &mut connect, if !connected => {
                result.map_err(map_bluer_error)?;
                connected = true;
            }
            request = next_event(&mut handle) => {
                match request {
                    Some(request) if request.device() == address => {
                        let stream = request.accept().map_err(map_bluer_error)?;
                        tracing::debug!("RFCOMM channel opened through SDP");
                        return Ok(BluezTransport {
                            link: Link::new(stream, DEFAULT_WRITE_TIMEOUT),
                            _profile: Some(handle),
                        });
                    }
                    Some(request) => request.reject(ReqError::Rejected),
                    None => {
                        return Err(TransportError::Failed(
                            "BlueZ closed the RFCOMM profile".to_owned(),
                        ));
                    }
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                return Err(TransportError::Timeout);
            }
        }
    }
}

/// One open RFCOMM channel, with the profile registration that produced it.
pub struct BluezTransport {
    link: Link<Stream>,
    // Keeping the handle alive keeps the client profile registered for the channel's lifetime.
    _profile: Option<ProfileHandle>,
}

impl Transport for BluezTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        self.link.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        self.link.read().await
    }

    async fn close(&mut self) {
        self.link.close().await;
    }
}

fn parse_address(address: &str) -> Result<Address, TransportError> {
    address
        .parse()
        .map_err(|_| TransportError::NotFound("the Bluetooth address is invalid".to_owned()))
}

fn map_bluer_error(error: bluer::Error) -> TransportError {
    rfcomm::map_bluetooth_failure(match error.kind {
        ErrorKind::NotReady | ErrorKind::NotAvailable => BluetoothFailure::NotReady,
        ErrorKind::NotAuthorized | ErrorKind::NotPermitted => BluetoothFailure::NotAuthorized,
        ErrorKind::NotFound | ErrorKind::DoesNotExist => BluetoothFailure::NotFound,
        ErrorKind::InProgress | ErrorKind::AlreadyConnected | ErrorKind::DiscoveryActive => {
            BluetoothFailure::Busy
        }
        ErrorKind::NotSupported | ErrorKind::NotRegistered => BluetoothFailure::Unsupported,
        ErrorKind::AuthenticationCanceled
        | ErrorKind::AuthenticationFailed
        | ErrorKind::AuthenticationRejected
        | ErrorKind::AuthenticationTimeout => BluetoothFailure::Authentication,
        ErrorKind::ConnectionAttemptFailed => BluetoothFailure::Connection,
        _ => BluetoothFailure::Other,
    })
}

fn map_io_error(error: io::Error) -> TransportError {
    rfcomm::map_io_error_kind(error.kind())
}

/// Awaits the next item of any `Stream` without pulling in `futures-util`.
async fn next_event<S>(stream: &mut S) -> Option<S::Item>
where
    S: futures_core::Stream + Unpin,
{
    std::future::poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await
}
