//! Live Bluetooth front end selected at compile time.
//!
//! The CLI speaks one set of names (`LiveHelper`, `LiveDiscovery`, `OpenOptions`) and gets the
//! macOS Swift helper on macOS and the BlueZ transport on Linux. Other platforms keep a stub that
//! refuses live links, so the workspace still builds for the simulator there.
//!
//! This is deliberately a thin facade: the transport traits stay the contract, and the macOS and
//! Linux implementations remain independent.

#[cfg(target_os = "macos")]
mod imp {
    use crate::swift_helper::process::SwiftHelper;
    use crate::{DynTransport, TransportError};

    /// Options for opening the helper's RFCOMM channel.
    pub use crate::swift_helper::process::OpenOptions;
    /// Discovery through the macOS Swift helper.
    pub use crate::swift_helper::process::SwiftHelperDiscovery as LiveDiscovery;

    /// One macOS helper child process.
    pub struct LiveHelper(SwiftHelper);

    impl LiveHelper {
        /// Resolves and spawns `huabridge-bt-helper`.
        ///
        /// # Errors
        ///
        /// The helper spawn or handshake failure.
        pub async fn spawn_resolved() -> Result<Self, TransportError> {
            SwiftHelper::spawn_resolved().await.map(Self)
        }

        /// Discovery over the same helper.
        #[must_use]
        pub fn discovery(&self) -> LiveDiscovery {
            self.0.discovery()
        }

        /// Opens the RFCOMM channel and returns the byte transport.
        ///
        /// # Errors
        ///
        /// Every [`TransportError`] the helper reports for `open`.
        pub async fn open(&self, options: OpenOptions) -> Result<DynTransport, TransportError> {
            Ok(crate::boxed(self.0.open(options).await?))
        }

        /// Terminates the child and waits for its exit.
        pub async fn shutdown(self) {
            self.0.shutdown().await;
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    /// BlueZ discovery.
    pub use crate::bluer::BluezDiscovery as LiveDiscovery;
    /// One BlueZ session and its default adapter.
    pub use crate::bluer::BluezHelper as LiveHelper;
    /// How to open one RFCOMM channel.
    pub use crate::bluer::OpenOptions;
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use std::time::Duration;

    use serde_json::{Map, Value};

    use crate::{DeviceRef, Discovery, DynTransport, ServiceRecord, TransportError};

    /// Options accepted by the stub, so callers compile unchanged.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OpenOptions {
        /// Device address.
        pub address: String,
        /// Service UUID.
        pub uuid: String,
        /// Explicit channel.
        pub channel: Option<u8>,
        /// Open deadline.
        pub timeout: Duration,
    }

    impl OpenOptions {
        /// Options for one address.
        #[must_use]
        pub fn new(address: impl Into<String>, timeout: Duration) -> Self {
            Self {
                address: address.into(),
                uuid: String::new(),
                channel: None,
                timeout,
            }
        }
    }

    /// A live helper is never available on this platform.
    pub struct LiveHelper;

    impl LiveHelper {
        /// Refuses live access.
        ///
        /// # Errors
        ///
        /// Always [`TransportError::Unsupported`].
        pub async fn spawn_resolved() -> Result<Self, TransportError> {
            Err(unsupported())
        }

        /// Refuses live access.
        #[must_use]
        pub fn discovery(&self) -> LiveDiscovery {
            LiveDiscovery
        }

        /// Refuses live access.
        ///
        /// # Errors
        ///
        /// Always [`TransportError::Unsupported`].
        pub async fn open(&self, _options: OpenOptions) -> Result<DynTransport, TransportError> {
            Err(unsupported())
        }

        /// Nothing to terminate.
        pub async fn shutdown(self) {}
    }

    /// Discovery is never available on this platform.
    pub struct LiveDiscovery;

    impl LiveDiscovery {
        /// Refuses live diagnosis.
        ///
        /// # Errors
        ///
        /// Always [`TransportError::Unsupported`].
        pub async fn diagnose(&self, _address: &str) -> Result<Map<String, Value>, TransportError> {
            Err(unsupported())
        }
    }

    impl Discovery for LiveDiscovery {
        async fn paired_devices(&self) -> Result<Vec<DeviceRef>, TransportError> {
            Err(unsupported())
        }

        async fn scan(&self, _timeout: Duration) -> Result<Vec<DeviceRef>, TransportError> {
            Err(unsupported())
        }

        async fn services(&self, _address: &str) -> Result<Vec<ServiceRecord>, TransportError> {
            Err(unsupported())
        }

        async fn bond(&self, _address: &str) -> Result<bool, TransportError> {
            Err(unsupported())
        }
    }

    fn unsupported() -> TransportError {
        TransportError::Unsupported(
            "live Bluetooth is not supported on this platform; use --sim <scenario>".to_owned(),
        )
    }
}

pub use imp::{LiveDiscovery, LiveHelper, OpenOptions};
