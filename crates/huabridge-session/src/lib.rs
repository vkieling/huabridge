//! Async session orchestration: connect, authenticate, discover capabilities, read areas.
//!
//! The session layer owns the credential lifecycle and the per-area fetch loop. It depends on
//! the sans-IO protocol crate, the device registry and the transport traits, so the same code
//! drives a real watch, the simulator and the tests.

#![allow(unused_crate_dependencies)]
pub mod account;
pub mod capabilities;
pub mod channel;
pub mod clock;
pub mod connect;
pub mod credentials;
pub mod fetch;
pub mod music_manage;
pub mod music_upload;
pub mod watchface_manage;

pub mod areas;

pub use clock::{Clock, SystemClock};
pub use connect::{
    AuthenticatedSession, BindConsent, ConnectError, ConnectOptions, ConnectStage,
    LIVE_REQUEST_SPACING, ProgressEvent, SessionIntent, connect, connect_device, connect_with,
};
pub use credentials::{CredentialError, CredentialSlot, CredentialStore};
pub use fetch::{
    AreaOutcome, FetchEvent, FetchOptions, FetchProgressSink, FetchReport, FetchWindow,
    LIVE_SESSION_BUDGET, SessionOpener, fetch_all, fetch_areas,
};
