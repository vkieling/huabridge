//! Transport and discovery traits plus the transport implementations.
//!
//! `Transport` models one open link of bytes in both directions; `Discovery` lists and resolves
//! Bluetooth devices. Implementations live in `memory`, `mock`, `swift_helper` (macOS) and
//! `bluer` (Linux, later). The traits are transport-agnostic so the session layer and the
//! simulator can be tested without Bluetooth.
#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use thiserror::Error;

pub mod memory;
pub mod mock;
pub mod swift_helper;

#[cfg(target_os = "linux")]
pub mod bluer;

/// Boxed future returned by the erased transport methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Error produced by a transport or a discovery call.
///
/// The variants match the helper protocol's error codes (`docs/helper-protocol.md`) so the
/// Swift helper and the Rust implementations report the same failures.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum TransportError {
    /// The link was closed, locally or by the peer.
    #[error("transport is closed")]
    Closed,
    /// An operation exceeded its deadline.
    #[error("transport timed out")]
    Timeout,
    /// No device or service matched.
    #[error("not found: {0}")]
    NotFound(String),
    /// macOS or the OS refused Bluetooth access.
    #[error("Bluetooth permission denied")]
    PermissionDenied,
    /// The link is already in use by another operation.
    #[error("transport is busy")]
    Busy,
    /// SDP lookup failed.
    #[error("SDP query failed: {0}")]
    SdpFailed(String),
    /// Any other transport failure, including I/O.
    #[error("transport failed: {0}")]
    Failed(String),
    /// The platform cannot provide this operation.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Reserved for a transport that cannot provide an operation yet.
    #[error("not implemented yet: {0}")]
    Unimplemented(&'static str),
}

/// One open, byte-oriented link to a watch.
///
/// Port of `HuaweiByteTransport` (`macos/Sources/HuaweiWatchCore/HuaweiCommandSession.swift`),
/// adapted to async: `read` returns `None` when the link is closed, while a deadline maps to
/// [`TransportError::Timeout`].
pub trait Transport: Send {
    /// Writes all bytes to the link.
    fn write<'a>(
        &'a mut self,
        bytes: &'a [u8],
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'a;

    /// Reads the next received chunk. `None` means the link closed.
    fn read<'a>(&'a mut self) -> impl Future<Output = Option<Vec<u8>>> + Send + 'a;

    /// Closes the link; further writes fail with [`TransportError::Closed`].
    fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a;
}

/// Object-safe mirror of [`Transport`].
///
/// Native `async fn` in traits is not dyn-compatible, so this trait boxes each future. Every
/// `Transport` gets it through the blanket implementation; use [`boxed`] to build a
/// [`DynTransport`].
pub trait ErasedTransport: Send {
    /// Object-safe [`Transport::write`].
    fn erased_write<'a>(&'a mut self, bytes: &'a [u8])
    -> BoxFuture<'a, Result<(), TransportError>>;
    /// Object-safe [`Transport::read`].
    fn erased_read<'a>(&'a mut self) -> BoxFuture<'a, Option<Vec<u8>>>;
    /// Object-safe [`Transport::close`].
    fn erased_close<'a>(&'a mut self) -> BoxFuture<'a, ()>;
}

impl<T: Transport> ErasedTransport for T {
    fn erased_write<'a>(
        &'a mut self,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), TransportError>> {
        Box::pin(self.write(bytes))
    }

    fn erased_read<'a>(&'a mut self) -> BoxFuture<'a, Option<Vec<u8>>> {
        Box::pin(self.read())
    }

    fn erased_close<'a>(&'a mut self) -> BoxFuture<'a, ()> {
        Box::pin(self.close())
    }
}

/// Boxed transport for dynamic dispatch.
pub type DynTransport = Box<dyn ErasedTransport + Send>;

/// Moves a transport behind a [`DynTransport`].
pub fn boxed<T: Transport + 'static>(transport: T) -> DynTransport {
    Box::new(transport)
}

impl Transport for DynTransport {
    fn write<'a>(
        &'a mut self,
        bytes: &'a [u8],
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'a {
        (**self).erased_write(bytes)
    }

    fn read<'a>(&'a mut self) -> impl Future<Output = Option<Vec<u8>>> + Send + 'a {
        (**self).erased_read()
    }

    fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a {
        (**self).erased_close()
    }
}

/// Bluetooth transport family of a discovered device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// Bluetooth Classic, the Fit 4 path.
    Classic,
    /// Bluetooth Low Energy.
    Le,
}

/// A device seen through discovery.
///
/// Mirrors the fields the Swift CLI prints for `devices`/`scan`
/// (`macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRef {
    /// Colons-separated address, normalised to upper case by the transport.
    pub address: String,
    /// Advertised or paired name.
    pub name: Option<String>,
    /// Transport family.
    pub kind: DeviceKind,
}

/// One SDP service record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecord {
    /// Service UUID in 32-hex-digit form.
    pub uuid: String,
    /// Human-readable service name, when SDP provided one.
    pub name: Option<String>,
    /// RFCOMM channel number, when the record is an RFCOMM service.
    pub rfcomm_channel: Option<u8>,
}

/// Lists and resolves Bluetooth devices.
///
/// Corresponds to the `paired_devices`, `scan` and `services` requests in
/// `docs/helper-protocol.md`; the macOS implementation wraps the Swift
/// `HuaweiWatchMacBT` helper and the mock implementation serves the simulator and tests.
pub trait Discovery: Send + Sync {
    /// Devices already paired with this machine.
    fn paired_devices(&self)
    -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send;

    /// Bounded inquiry for nearby devices.
    fn scan(
        &self,
        timeout: Duration,
    ) -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send;

    /// SDP records for one device.
    fn services<'a>(
        &'a self,
        address: &'a str,
    ) -> impl Future<Output = Result<Vec<ServiceRecord>, TransportError>> + Send + 'a;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Minimal in-test link: writes are recorded, reads replay queued chunks.
    struct QueueTransport {
        writes: Vec<u8>,
        reads: VecDeque<Vec<u8>>,
        closed: bool,
    }

    impl QueueTransport {
        fn new(chunks: Vec<Vec<u8>>) -> Self {
            Self {
                writes: Vec::new(),
                reads: chunks.into(),
                closed: false,
            }
        }
    }

    impl Transport for QueueTransport {
        fn write<'a>(
            &'a mut self,
            bytes: &'a [u8],
        ) -> impl Future<Output = Result<(), TransportError>> + Send + 'a {
            let outcome = if self.closed {
                Err(TransportError::Closed)
            } else {
                self.writes.extend_from_slice(bytes);
                Ok(())
            };
            std::future::ready(outcome)
        }

        fn read<'a>(&'a mut self) -> impl Future<Output = Option<Vec<u8>>> + Send + 'a {
            let chunk = if self.closed {
                None
            } else {
                self.reads.pop_front()
            };
            std::future::ready(chunk)
        }

        fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a {
            self.closed = true;
            std::future::ready(())
        }
    }

    #[tokio::test]
    async fn boxed_transport_forwards_every_call() {
        let mut transport: DynTransport = boxed(QueueTransport::new(vec![b"pong".to_vec()]));
        transport.write(b"ping").await.expect("write succeeds");
        assert_eq!(transport.read().await, Some(b"pong".to_vec()));
        assert_eq!(transport.read().await, None);
        transport.close().await;
        assert_eq!(transport.write(b"again").await, Err(TransportError::Closed));
        assert_eq!(transport.read().await, None);
    }

    #[tokio::test]
    async fn a_generic_transport_honours_the_send_bound() {
        fn assert_send<T: Send>(_value: &T) {}

        let mut transport = QueueTransport::new(Vec::new());
        let future = transport.write(b"x");
        assert_send(&future);
        future.await.expect("write succeeds");
    }
}
