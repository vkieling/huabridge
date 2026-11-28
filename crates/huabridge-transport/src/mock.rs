//! Mock transport and discovery driven by scripted exchanges.
//!
//! Port of the scripted `InMemoryHuaweiTransport` / `MockHuaweiWatch` behaviour
//! (`macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift`), reduced to what unit tests in other
//! crates need: an expected write, its canned reply, and a way to inject unsolicited pushes.
//! Discovery is scripted the same way so `BluetoothDiscoveryTests` has an offline peer
//! (`macos/Tests/HuaweiFitCLITests/BluetoothDiscoveryTests.swift`).
//!
//! Mismatch errors report byte counts only, never payload bytes.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{DeviceRef, Discovery, ServiceRecord, Transport, TransportError};

/// One scripted step: the exact bytes a write must carry, and the bytes queued for reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    /// Bytes the caller must write next.
    pub request: Vec<u8>,
    /// Bytes made available to the next read when the write matches. May be empty.
    pub reply: Vec<u8>,
}

impl Exchange {
    /// Builds one expected-write/reply pair.
    pub fn new(request: impl Into<Vec<u8>>, reply: impl Into<Vec<u8>>) -> Self {
        Self {
            request: request.into(),
            reply: reply.into(),
        }
    }
}

/// A transport that replays [`Exchange`] steps.
///
/// Writes must match the head of the script byte for byte. Replies are queued in order; when no
/// reply is left, `read` returns `None` (the scripted link behaves as closed).
pub struct MockTransport {
    exchanges: VecDeque<Exchange>,
    replies: VecDeque<Vec<u8>>,
    writes: Vec<Vec<u8>>,
    closed: bool,
    finished: bool,
}

impl MockTransport {
    /// Builds a transport from an ordered script.
    pub fn new<I: IntoIterator<Item = Exchange>>(exchanges: I) -> Self {
        Self {
            exchanges: exchanges.into_iter().collect(),
            replies: VecDeque::new(),
            writes: Vec::new(),
            closed: false,
            finished: false,
        }
    }

    /// A transport with no expected writes; useful when a test only injects pushes.
    pub fn empty() -> Self {
        Self::new(Vec::new())
    }

    /// Queues bytes for the next read without consuming a scripted exchange.
    pub fn push(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.replies.push_back(bytes.into());
        self
    }

    /// Every write seen so far, in order.
    pub fn writes(&self) -> &[Vec<u8>] {
        &self.writes
    }

    /// Whether [`Transport::close`] was called.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Number of scripted exchanges not consumed yet.
    pub fn remaining_exchanges(&self) -> usize {
        self.exchanges.len()
    }
}

impl Transport for MockTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.closed {
            return Err(TransportError::Closed);
        }
        self.writes.push(bytes.to_vec());
        if self.finished {
            return Err(TransportError::Failed(
                "scripted transport already saw an unexpected write".to_owned(),
            ));
        }
        let Some(exchange) = self.exchanges.pop_front() else {
            self.finished = true;
            return Err(TransportError::Failed(format!(
                "scripted transport has no exchange left for a {} byte write",
                bytes.len()
            )));
        };
        if exchange.request != bytes {
            self.finished = true;
            return Err(TransportError::Failed(format!(
                "scripted transport expected a {} byte write, got {}",
                exchange.request.len(),
                bytes.len()
            )));
        }
        if !exchange.reply.is_empty() {
            self.replies.push_back(exchange.reply);
        }
        Ok(())
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if self.closed {
            return None;
        }
        self.replies.pop_front()
    }

    async fn close(&mut self) {
        self.closed = true;
        self.replies.clear();
    }
}

/// Scripted [`Discovery`] for unit tests that do not need a helper process.
pub struct MockDiscovery {
    /// Result of `paired_devices`.
    pub paired_devices: Result<Vec<DeviceRef>, TransportError>,
    /// Result of `scan`.
    pub scan: Result<Vec<DeviceRef>, TransportError>,
    /// Result of `services`.
    pub services: Result<Vec<ServiceRecord>, TransportError>,
}

impl MockDiscovery {
    /// Builds a discovery peer from three canned outcomes.
    pub fn new(
        paired_devices: Result<Vec<DeviceRef>, TransportError>,
        scan: Result<Vec<DeviceRef>, TransportError>,
        services: Result<Vec<ServiceRecord>, TransportError>,
    ) -> Self {
        Self {
            paired_devices,
            scan,
            services,
        }
    }

    /// Every call succeeds with no results.
    pub fn empty() -> Self {
        Self::new(Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new()))
    }

    /// Builds a discovery peer that fails every call with `error`.
    pub fn failing(error: TransportError) -> Self {
        Self::new(Err(error.clone()), Err(error.clone()), Err(error))
    }
}

impl Default for MockDiscovery {
    fn default() -> Self {
        Self::empty()
    }
}

impl Discovery for MockDiscovery {
    async fn paired_devices(&self) -> Result<Vec<DeviceRef>, TransportError> {
        self.paired_devices.clone()
    }

    async fn scan(&self, _timeout: Duration) -> Result<Vec<DeviceRef>, TransportError> {
        self.scan.clone()
    }

    async fn services(&self, _address: &str) -> Result<Vec<ServiceRecord>, TransportError> {
        self.services.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeviceKind;

    #[tokio::test]
    async fn a_scripted_exchange_answers_the_matching_write() {
        let mut transport = MockTransport::new([Exchange::new(b"ping", b"pong")]);
        transport.write(b"ping").await.expect("expected write");
        assert_eq!(transport.read().await, Some(b"pong".to_vec()));
        assert_eq!(transport.writes(), [b"ping".to_vec()]);
        assert_eq!(transport.remaining_exchanges(), 0);
    }

    #[tokio::test]
    async fn an_unexpected_write_fails_without_echoing_bytes() {
        let mut transport = MockTransport::new([Exchange::new(b"expected", b"reply")]);
        let error = transport
            .write(b"secret")
            .await
            .expect_err("mismatch fails");
        assert!(
            matches!(error, TransportError::Failed(_)),
            "unexpected write is a Failed error"
        );
        assert!(
            !format!("{error}").contains("secret"),
            "the error must not contain payload bytes"
        );
        assert_eq!(transport.read().await, None);
    }

    #[tokio::test]
    async fn a_write_beyond_the_script_fails() {
        let mut transport = MockTransport::empty();
        assert!(transport.write(b"x").await.is_err());
    }

    #[tokio::test]
    async fn pushes_are_delivered_before_and_after_exchanges() {
        let mut transport = MockTransport::new([Exchange::new(b"one", b"two")]).push(b"push");
        assert_eq!(transport.read().await, Some(b"push".to_vec()));
        transport.write(b"one").await.expect("expected write");
        assert_eq!(transport.read().await, Some(b"two".to_vec()));
    }

    #[tokio::test]
    async fn closing_stops_reads_and_writes() {
        let mut transport = MockTransport::new([Exchange::new(b"one", b"two")]);
        transport.close().await;
        assert!(transport.is_closed());
        assert_eq!(transport.read().await, None);
        assert_eq!(transport.write(b"one").await, Err(TransportError::Closed));
    }

    #[tokio::test]
    async fn mock_discovery_returns_the_scripted_results() {
        let device = DeviceRef {
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            name: Some("HUAWEI WATCH FIT 4".to_owned()),
            kind: DeviceKind::Classic,
        };
        let service = ServiceRecord {
            uuid: "82FF3820-8411-400C-B85A-55BDB32CF060".to_owned(),
            name: Some("Huawei Service".to_owned()),
            rfcomm_channel: Some(5),
        };
        let discovery = MockDiscovery::new(
            Ok(vec![device.clone()]),
            Ok(Vec::new()),
            Ok(vec![service.clone()]),
        );

        assert_eq!(
            discovery.paired_devices().await.expect("paired devices"),
            vec![device]
        );
        assert_eq!(
            discovery.scan(Duration::from_secs(1)).await.expect("scan"),
            []
        );
        assert_eq!(
            discovery
                .services("AA:BB:CC:DD:EE:FF")
                .await
                .expect("services"),
            vec![service]
        );
    }

    #[tokio::test]
    async fn mock_discovery_propagates_scripted_failures() {
        let discovery = MockDiscovery::failing(TransportError::PermissionDenied);
        assert_eq!(
            discovery.paired_devices().await,
            Err(TransportError::PermissionDenied)
        );
        assert_eq!(
            discovery.scan(Duration::from_secs(1)).await,
            Err(TransportError::PermissionDenied)
        );
        assert_eq!(
            discovery.services("AA:BB:CC:DD:EE:FF").await,
            Err(TransportError::PermissionDenied)
        );
    }
}
