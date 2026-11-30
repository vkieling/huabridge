//! Platform-independent RFCOMM planning and byte-link behaviour.
//!
//! The Linux transport in [`crate::bluer`] is a thin BlueZ front end. Everything that can be
//! decided without a socket lives here so it is unit-tested on every build host:
//!
//! - [`resolve_channel`] applies the documented order: an explicit channel, then the SDP record,
//!   then the Watch Fit 4's documented channel only when the caller opted in.
//! - [`Link`] is the byte-transparent [`Transport`] over any async stream. It never emits an empty
//!   read or write fragment, because the session treats an empty read as a dead link and the
//!   helper protocol treats a write as one command. Frame decoding and fragment reassembly stay in
//!   `huabridge_proto::frame::FrameDecoder`, exactly as on the macOS path.
//! - [`map_io_error_kind`] and [`map_bluetooth_failure`] keep the macOS helper's error taxonomy.
//!
//! Sources: `docs/fit4-connection-flow.md` (RFCOMM channel 16 and the Huawei service UUID),
//! `docs/devices/README.md` ("The RFCOMM channel is not part of the registry") and
//! `docs/helper-protocol.md` (error codes and the one-command-per-write rule).

use std::io;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout_at};

use crate::{ServiceRecord, Transport, TransportError};

/// The RFCOMM server channel observed on the development Watch Fit 4.
///
/// This is an observation from `docs/fit4-connection-flow.md`, not a registry fact: the channel
/// comes from SDP at connect time. [`ChannelRequest::documented_fit4_fallback`] makes using it an
/// explicit caller decision.
pub const DOCUMENTED_FIT4_CHANNEL: u8 = 16;

/// Highest RFCOMM server channel (DLCI 30).
pub const MAXIMUM_CHANNEL: u8 = 30;

/// Read size for one [`Transport::read`] chunk.
pub const READ_CHUNK: usize = 64 * 1024;

/// Largest slice one [`Transport::write`] submits at a time.
///
/// RFCOMM is a byte stream, so the kernel may split further. Fixing the boundary here keeps a
/// single huge upload from becoming one unbounded syscall and lets the write deadline be checked
/// between chunks, mirroring the helper's fragment loop.
pub const WRITE_CHUNK: usize = 16 * 1024;

/// Deadline for one whole [`Transport::write`] command.
pub const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(12);

/// Time [`Link::close`] waits for the peer before dropping the socket.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Where a resolved RFCOMM channel came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSource {
    /// A caller-supplied channel.
    Explicit,
    /// The service's SDP record.
    Sdp,
    /// The Watch Fit 4's documented channel, used only when allowed.
    DocumentedFit4,
}

/// The RFCOMM channel to connect to, with the evidence that selected it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelResolution {
    /// Server channel, in `1..=30`.
    pub channel: u8,
    /// Which input supplied the channel.
    pub source: ChannelSource,
}

/// Inputs to [`resolve_channel`].
#[derive(Debug, Clone, Copy)]
pub struct ChannelRequest<'a> {
    /// A channel the caller supplied, which skips SDP.
    pub explicit: Option<u8>,
    /// Service UUID to find in `records`.
    pub service_uuid: &'a str,
    /// SDP records, when the platform could provide them.
    pub records: &'a [ServiceRecord],
    /// Allows [`DOCUMENTED_FIT4_CHANNEL`] when no record matched.
    pub documented_fit4_fallback: bool,
}

/// Resolves the RFCOMM channel for one service.
///
/// The order is the documented one: an explicit override wins, then the matching SDP record, then
/// the opt-in Watch Fit 4 fallback. A matched record without a channel is an SDP failure rather
/// than a silent fallback, because that record exists but does not describe an RFCOMM endpoint.
///
/// # Errors
///
/// [`TransportError::Failed`] for an out-of-range channel and [`TransportError::SdpFailed`] when
/// SDP has no usable answer and the fallback is off.
pub fn resolve_channel(request: &ChannelRequest<'_>) -> Result<ChannelResolution, TransportError> {
    if let Some(channel) = request.explicit {
        return validate_channel(channel, ChannelSource::Explicit);
    }

    let wanted = normalize_uuid(request.service_uuid);
    let matching: Vec<&ServiceRecord> = request
        .records
        .iter()
        .filter(|record| normalize_uuid(&record.uuid) == wanted)
        .collect();

    if let Some(record) = matching
        .iter()
        .find(|record| record.rfcomm_channel.is_some())
    {
        // `find` above guarantees the channel is present.
        if let Some(channel) = record.rfcomm_channel {
            return validate_channel(channel, ChannelSource::Sdp);
        }
    }
    if !matching.is_empty() {
        return Err(TransportError::SdpFailed(format!(
            "the SDP record for {wanted} has no RFCOMM channel"
        )));
    }

    if request.documented_fit4_fallback {
        return validate_channel(DOCUMENTED_FIT4_CHANNEL, ChannelSource::DocumentedFit4);
    }

    Err(TransportError::SdpFailed(format!(
        "no SDP record for {wanted}"
    )))
}

/// Splits one transport write into the slices [`Link`] submits.
///
/// Empty input yields no slices, so a write never produces a zero-length fragment.
pub fn write_chunks(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.chunks(WRITE_CHUNK)
}

/// Normalises a Bluetooth UUID for comparison.
///
/// Hyphens and case are ignored. Four- and eight-digit short forms expand against the Bluetooth
/// base UUID, because BlueZ may print either form.
fn normalize_uuid(uuid: &str) -> String {
    let compact: String = uuid
        .chars()
        .filter(|character| *character != '-')
        .flat_map(char::to_uppercase)
        .collect();
    match compact.len() {
        4 => format!("0000{compact}-0000-1000-8000-00805F9B34FB"),
        8 => format!("{compact}-0000-1000-8000-00805F9B34FB"),
        _ => compact,
    }
}

fn validate_channel(
    channel: u8,
    source: ChannelSource,
) -> Result<ChannelResolution, TransportError> {
    if !(1..=MAXIMUM_CHANNEL).contains(&channel) {
        return Err(TransportError::Failed(format!(
            "RFCOMM channel {channel} is outside 1..={MAXIMUM_CHANNEL}"
        )));
    }
    Ok(ChannelResolution { channel, source })
}

/// BlueZ/D-Bus failure classes that matter to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothFailure {
    /// `bluetoothd` is running but the adapter is off or unusable.
    NotReady,
    /// The OS refused access to the adapter or the device.
    NotAuthorized,
    /// BlueZ does not know the adapter or the device.
    NotFound,
    /// Another operation holds the adapter or the channel.
    Busy,
    /// The operation or the profile is not supported.
    Unsupported,
    /// Pairing or bonding failed.
    Authentication,
    /// The link attempt failed.
    Connection,
    /// Any other BlueZ error.
    Other,
}

/// Maps a BlueZ failure class to the shared transport error.
#[must_use]
pub fn map_bluetooth_failure(failure: BluetoothFailure) -> TransportError {
    match failure {
        BluetoothFailure::NotReady => {
            TransportError::Failed("the Bluetooth adapter is not ready".to_owned())
        }
        BluetoothFailure::NotAuthorized => TransportError::PermissionDenied,
        BluetoothFailure::NotFound => {
            TransportError::NotFound("the Bluetooth device is not known to BlueZ".to_owned())
        }
        BluetoothFailure::Busy => TransportError::Busy,
        BluetoothFailure::Unsupported => {
            TransportError::Unsupported("BlueZ does not support this operation".to_owned())
        }
        BluetoothFailure::Authentication => {
            TransportError::Failed("Bluetooth authentication failed".to_owned())
        }
        BluetoothFailure::Connection => {
            TransportError::Failed("the Bluetooth connection failed".to_owned())
        }
        BluetoothFailure::Other => TransportError::Failed("BlueZ reported a failure".to_owned()),
    }
}

/// Maps an I/O error kind to the shared transport error.
///
/// The message names only the kind: a socket error may carry an address in its own display text.
#[must_use]
pub fn map_io_error_kind(kind: io::ErrorKind) -> TransportError {
    match kind {
        io::ErrorKind::PermissionDenied => TransportError::PermissionDenied,
        io::ErrorKind::NotFound => {
            TransportError::NotFound("the Bluetooth device is not in range".to_owned())
        }
        io::ErrorKind::TimedOut => TransportError::Timeout,
        io::ErrorKind::AddrInUse | io::ErrorKind::WouldBlock => TransportError::Busy,
        io::ErrorKind::ConnectionAborted
        | io::ErrorKind::ConnectionRefused
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::NotConnected
        | io::ErrorKind::UnexpectedEof => TransportError::Closed,
        io::ErrorKind::Unsupported => {
            TransportError::Unsupported("the platform cannot open an RFCOMM link".to_owned())
        }
        _ => TransportError::Failed("the RFCOMM link failed".to_owned()),
    }
}

/// Byte transport over any async stream.
///
/// It is generic instead of tied to `bluer::rfcomm::Stream` so the read/write/close contract is
/// tested on every host with an in-memory duplex pipe.
pub struct Link<S> {
    stream: S,
    write_timeout: Duration,
    closed: bool,
    /// A write may have left a prefix on the stream; no later write may be sent.
    poisoned: bool,
}

impl<S> Link<S> {
    /// Wraps one open stream.
    #[must_use]
    pub const fn new(stream: S, write_timeout: Duration) -> Self {
        Self {
            stream,
            write_timeout,
            closed: false,
            poisoned: false,
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> Transport for Link<S> {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.closed {
            return Err(TransportError::Closed);
        }
        if self.poisoned {
            return Err(TransportError::Failed(
                "the RFCOMM write may have left a partial frame on the wire".to_owned(),
            ));
        }
        if bytes.is_empty() {
            return Ok(());
        }

        tracing::debug!(bytes = bytes.len(), "RFCOMM write");
        let deadline = Instant::now() + self.write_timeout;
        for chunk in write_chunks(bytes) {
            match timeout_at(deadline, self.stream.write_all(chunk)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    self.poisoned = true;
                    let mapped = map_io_error_kind(error.kind());
                    if mapped == TransportError::Closed {
                        self.closed = true;
                    }
                    return Err(mapped);
                }
                Err(_) => {
                    self.poisoned = true;
                    return Err(TransportError::Timeout);
                }
            }
        }
        match timeout_at(deadline, self.stream.flush()).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => {
                self.poisoned = true;
                let mapped = map_io_error_kind(error.kind());
                if mapped == TransportError::Closed {
                    self.closed = true;
                }
                Err(mapped)
            }
            Err(_) => {
                self.poisoned = true;
                Err(TransportError::Timeout)
            }
        }
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if self.closed {
            return None;
        }
        let mut buffer = vec![0; READ_CHUNK];
        loop {
            match self.stream.read(&mut buffer).await {
                Ok(0) => {
                    self.closed = true;
                    return None;
                }
                Ok(read) => {
                    buffer.truncate(read);
                    return Some(buffer);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    // `Transport::read` reports a dead link as `None`; the session turns that into
                    // the same timeout/closed outcome as the macOS helper.
                    tracing::debug!(kind = %error.kind(), "RFCOMM read failed");
                    self.closed = true;
                    return None;
                }
            }
        }
    }

    async fn close(&mut self) {
        if self.closed {
            return;
        }
        let _ = timeout_at(Instant::now() + CLOSE_TIMEOUT, self.stream.shutdown()).await;
        self.closed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(uuid: &str, rfcomm_channel: Option<u8>) -> ServiceRecord {
        ServiceRecord {
            uuid: uuid.to_owned(),
            name: None,
            rfcomm_channel,
        }
    }

    const HUAWEI: &str = "82FF3820-8411-400C-B85A-55BDB32CF060";

    #[test]
    fn an_explicit_channel_wins_over_an_sdp_record() {
        let records = [record(HUAWEI, Some(9))];
        let request = ChannelRequest {
            explicit: Some(7),
            service_uuid: HUAWEI,
            records: &records,
            documented_fit4_fallback: false,
        };
        assert_eq!(
            resolve_channel(&request),
            Ok(ChannelResolution {
                channel: 7,
                source: ChannelSource::Explicit,
            })
        );
    }

    #[test]
    fn an_sdp_record_is_matched_case_insensitively_and_without_hyphens() {
        for uuid in [
            "82ff3820-8411-400c-b85a-55bdb32cf060",
            "82FF38208411400CB85A55BDB32CF060",
        ] {
            let records = [record(uuid, Some(9))];
            let request = ChannelRequest {
                explicit: None,
                service_uuid: HUAWEI,
                records: &records,
                documented_fit4_fallback: false,
            };
            assert_eq!(
                resolve_channel(&request),
                Ok(ChannelResolution {
                    channel: 9,
                    source: ChannelSource::Sdp,
                }),
                "{uuid}"
            );
        }
    }

    #[test]
    fn a_matching_record_without_a_channel_is_an_sdp_failure() {
        let records = [record(HUAWEI, None)];
        let request = ChannelRequest {
            explicit: None,
            service_uuid: HUAWEI,
            records: &records,
            documented_fit4_fallback: true,
        };
        assert!(matches!(
            resolve_channel(&request),
            Err(TransportError::SdpFailed(_))
        ));
    }

    #[test]
    fn the_documented_fit4_channel_is_opt_in() {
        let request = ChannelRequest {
            explicit: None,
            service_uuid: HUAWEI,
            records: &[],
            documented_fit4_fallback: true,
        };
        assert_eq!(
            resolve_channel(&request),
            Ok(ChannelResolution {
                channel: DOCUMENTED_FIT4_CHANNEL,
                source: ChannelSource::DocumentedFit4,
            })
        );

        let request = ChannelRequest {
            documented_fit4_fallback: false,
            ..request
        };
        assert!(matches!(
            resolve_channel(&request),
            Err(TransportError::SdpFailed(_))
        ));
    }

    #[test]
    fn channels_outside_the_server_range_are_refused() {
        for channel in [0, MAXIMUM_CHANNEL + 1, u8::MAX] {
            let request = ChannelRequest {
                explicit: Some(channel),
                service_uuid: HUAWEI,
                records: &[],
                documented_fit4_fallback: false,
            };
            assert_eq!(
                resolve_channel(&request),
                Err(TransportError::Failed(format!(
                    "RFCOMM channel {channel} is outside 1..={MAXIMUM_CHANNEL}"
                ))),
                "{channel}"
            );
        }
    }

    #[test]
    fn write_chunks_never_emit_an_empty_fragment() {
        let bytes = vec![0x5a; WRITE_CHUNK * 2 + 7];
        let chunks: Vec<&[u8]> = write_chunks(&bytes).collect();
        assert!(!chunks.is_empty());
        assert!(chunks.iter().all(|chunk| !chunk.is_empty()));
        assert!(chunks.iter().all(|chunk| chunk.len() <= WRITE_CHUNK));
        assert_eq!(chunks.concat(), bytes);
        assert_eq!(write_chunks(&[]).count(), 0);
    }

    #[test]
    fn io_error_kinds_keep_the_helper_error_taxonomy() {
        let cases = [
            (
                io::ErrorKind::PermissionDenied,
                TransportError::PermissionDenied,
            ),
            (
                io::ErrorKind::NotFound,
                TransportError::NotFound("the Bluetooth device is not in range".to_owned()),
            ),
            (io::ErrorKind::TimedOut, TransportError::Timeout),
            (io::ErrorKind::AddrInUse, TransportError::Busy),
            (io::ErrorKind::WouldBlock, TransportError::Busy),
            (io::ErrorKind::ConnectionReset, TransportError::Closed),
            (io::ErrorKind::BrokenPipe, TransportError::Closed),
            (
                io::ErrorKind::Unsupported,
                TransportError::Unsupported("the platform cannot open an RFCOMM link".to_owned()),
            ),
            (
                io::ErrorKind::Other,
                TransportError::Failed("the RFCOMM link failed".to_owned()),
            ),
        ];
        for (kind, expected) in cases {
            assert_eq!(map_io_error_kind(kind), expected, "{kind:?}");
        }
    }

    #[test]
    fn bluez_failures_keep_the_helper_error_taxonomy() {
        let cases = [
            (
                BluetoothFailure::NotAuthorized,
                TransportError::PermissionDenied,
            ),
            (
                BluetoothFailure::NotFound,
                TransportError::NotFound("the Bluetooth device is not known to BlueZ".to_owned()),
            ),
            (BluetoothFailure::Busy, TransportError::Busy),
            (
                BluetoothFailure::Unsupported,
                TransportError::Unsupported("BlueZ does not support this operation".to_owned()),
            ),
        ];
        for (failure, expected) in cases {
            assert_eq!(map_bluetooth_failure(failure), expected, "{failure:?}");
        }
    }

    #[tokio::test]
    async fn write_and_read_preserve_the_byte_stream() {
        let (host, mut peer) = tokio::io::duplex(1024);
        let mut link = Link::new(host, DEFAULT_WRITE_TIMEOUT);
        let payload: Vec<u8> = (0..(WRITE_CHUNK * 2 + 37))
            .map(|index| (index % 251) as u8)
            .collect();
        let sent = payload.clone();

        let writing = async move {
            link.write(&sent).await?;
            link.close().await;
            Ok::<(), TransportError>(())
        };
        let reading = async move {
            let mut received = Vec::new();
            peer.read_to_end(&mut received).await?;
            Ok::<_, io::Error>(received)
        };
        let (written, read) = tokio::join!(writing, reading);
        written.expect("write succeeds");
        assert_eq!(read.expect("read succeeds"), payload);
    }

    #[tokio::test]
    async fn read_reports_each_chunk_and_then_the_closed_link() {
        let (host, mut peer) = tokio::io::duplex(64);
        let mut link = Link::new(host, DEFAULT_WRITE_TIMEOUT);

        peer.write_all(b"first").await.expect("peer write");
        assert_eq!(link.read().await, Some(b"first".to_vec()));
        peer.write_all(b"second").await.expect("peer write");
        assert_eq!(link.read().await, Some(b"second".to_vec()));

        drop(peer);
        assert_eq!(link.read().await, None);
        assert_eq!(
            link.write(b"after close").await,
            Err(TransportError::Closed)
        );
    }

    #[tokio::test]
    async fn an_empty_write_is_a_no_op() {
        let (host, mut peer) = tokio::io::duplex(64);
        let mut link = Link::new(host, DEFAULT_WRITE_TIMEOUT);
        link.write(&[]).await.expect("empty write");
        link.close().await;

        let mut received = Vec::new();
        peer.read_to_end(&mut received).await.expect("peer read");
        assert!(received.is_empty());
    }

    #[tokio::test]
    async fn a_write_after_close_is_refused() {
        let (host, _peer) = tokio::io::duplex(64);
        let mut link = Link::new(host, DEFAULT_WRITE_TIMEOUT);
        link.close().await;
        assert_eq!(link.write(b"x").await, Err(TransportError::Closed));
    }

    #[tokio::test(start_paused = true)]
    async fn a_timed_out_write_poisons_the_link() {
        // Capacity 1 forces `write_all` to wait for the peer, which never reads.
        let (host, _peer) = tokio::io::duplex(1);
        let mut link = Link::new(host, Duration::from_secs(1));

        assert_eq!(link.write(b"abc").await, Err(TransportError::Timeout));
        assert!(matches!(
            link.write(b"next").await,
            Err(TransportError::Failed(_))
        ));
    }
}
