//! Errors at the Tauri command boundary.
//!
//! A command error reaches the webview as one string: `DataSourceError` in `src/data/source.ts`
//! only carries a message, and the screens print it in their error panels. Messages never contain
//! account ids, addresses, tokens or health values; the store and session strings that could are
//! not forwarded verbatim.

use serde::ser::{Serialize, Serializer};
use thiserror::Error;

/// A command failed.
#[derive(Debug, Error, specta::Type)]
pub enum CommandError {
    /// The store rejected a read or write.
    #[error("The local store could not be used: {0}")]
    Store(String),
    /// One area's cache file could not be read.
    #[error("The cached {area} read could not be read: {detail}")]
    Cache {
        /// Area name.
        area: String,
        /// I/O or JSON failure.
        detail: String,
    },
    /// The demo workspace could not be created.
    #[error("The demo workspace could not be created: {0}")]
    Demo(String),
    /// The licence or third-party notice file shipped with the app could not be read.
    #[error("The bundled licence and notice files could not be read: {0}")]
    About(String),
    /// The credential file could not be opened.
    #[error("The credential file could not be opened: {0}")]
    Credentials(String),
    /// The watch session failed.
    #[error("The watch session failed: {0}")]
    Session(String),
    /// The account id is missing or malformed.
    #[error("{0}")]
    Account(String),
    /// Changing the account would retire saved pairings without an explicit confirmation.
    #[error(
        "Saved pairings were made with a different Huawei account ID; you will need to pair the watch again. Confirm the change to continue."
    )]
    AccountConfirmationRequired,
    /// A pairing request needs the explicit confirmation the CLI requires.
    #[error(
        "Pairing needs the same-account confirmation. Tick the preflight box and press Pair again."
    )]
    ConfirmationRequired,
    /// A music upload to a real watch needs the explicit confirmation the dialog provides.
    #[error("A music upload to a real watch needs the confirmation dialog.")]
    UploadConfirmationRequired,
    /// The music upload failed.
    #[error("The music upload failed: {0}")]
    Upload(String),
    /// A provider network command ran before the one-time notice was accepted.
    #[error(
        "Pocket Casts network access is off. Read and accept the network notice before signing in."
    )]
    ProviderConsentRequired,
    /// A provider session expired or was refused; the next step is a new sign-in.
    #[error("{0}")]
    ProviderAuth(String),
    /// A provider request or download failed.
    #[error("{0}")]
    Provider(String),
    /// The YouTube source needs a local tool that was not found.
    #[error("{0}")]
    YoutubeToolMissing(String),
    /// The pasted link is not a public YouTube or YouTube Music playlist, mix or video URL.
    #[error("Paste a public YouTube or YouTube Music playlist, mix or video link.")]
    YoutubeInvalidUrl,
    /// A YouTube network command ran before the one-time notice was accepted.
    #[error(
        "YouTube network access is off. Read and accept the YouTube notice before loading a YouTube link."
    )]
    YoutubeNoticeRequired,
    /// A YouTube command or the local library failed.
    #[error("{0}")]
    Youtube(String),
    /// The Spotify source needs a local tool that was not found.
    #[error("{0}")]
    SpotifyToolMissing(String),
    /// The pasted link is not a public Spotify playlist, album or track URL.
    #[error("Paste a public Spotify playlist, album or track link.")]
    SpotifyInvalidUrl,
    /// A Spotify network command ran before the one-time notice was accepted.
    #[error(
        "Spotify network access is off. Read and accept the Spotify notice before loading a link."
    )]
    SpotifyNoticeRequired,
    /// The user cancelled the running Spotify read through `spotify_cancel_resolve`.
    #[error("The Spotify read was cancelled.")]
    SpotifyCancelled,
    /// A Spotify command or the local library failed.
    #[error("{0}")]
    Spotify(String),
    /// Deleting music from a real watch needs the explicit confirmation the dialog provides.
    #[error("Deleting music from a real watch needs the confirmation dialog.")]
    MusicDeleteConfirmationRequired,
    /// The music delete failed or its selection is unusable.
    #[error("The music delete failed: {0}")]
    MusicDelete(String),
    /// Activating or deleting a watchface from a real watch needs the explicit confirmation the
    /// dialog provides.
    #[error("Changing a watchface on a real watch needs the confirmation dialog.")]
    WatchfaceConfirmationRequired,
    /// The watchface operation failed or its target is unusable.
    #[error("The watchface change failed: {0}")]
    Watchface(String),
    /// Changing an alarm on a real watch needs the explicit confirmation the dialog provides.
    #[error("Changing an alarm on a real watch needs the confirmation dialog.")]
    AlarmConfirmationRequired,
    /// The alarm change failed, was stale or could not be confirmed.
    #[error("{0}")]
    Alarm(String),
    /// This platform has no verified live write path, so watch writes stay off.
    ///
    /// The Linux BlueZ link builds, but no real watch has been written through it
    /// (`docs/linux.md`). Reads, sync, fetch and pairing remain available; demo mode keeps writing
    /// to the simulator.
    #[error("{}", crate::opener::LIVE_WATCH_WRITES_UNVERIFIED_NOTE)]
    WatchWriteUnverified,
    /// The selected model has no verified profile, so watch writes stay off.
    ///
    /// Reads, pairing and connecting remain available; see `docs/architecture.md`, "Selection at
    /// the front ends".
    #[error("This model isn't verified yet; changes to the watch are disabled.")]
    UnverifiedModel,
    /// An experimental model needs its one-time warning confirmation before a write.
    ///
    /// The message names the model; it is the same sentence every front end shows. The payload is
    /// the model's display name, never an address or another identifier.
    #[error(
        "Experimental support: {0} hasn't been tested with this app; it uses a verified model's protocol behaviour. Continue?"
    )]
    ExperimentalModelConfirmationRequired(String),
    /// Pairing is unavailable in demo mode.
    #[error(
        "Pairing is disabled in demo mode. The simulator already has a synthetic credential; switch demo mode off to pair a real watch."
    )]
    PairingDisabledInDemo,
    /// A sync is already running.
    #[error("A sync is already running. Wait for it to finish or cancel it.")]
    SyncAlreadyRunning,
    /// A music upload is already running.
    #[error(
        "A music upload is already running. Wait for it to finish before starting a sync or another upload."
    )]
    UploadAlreadyRunning,
    /// A music delete is already running.
    #[error(
        "A music delete is already running. Wait for it to finish before starting a sync, an upload or another delete."
    )]
    MusicDeleteAlreadyRunning,
    /// A watchface change is already running.
    #[error(
        "A watchface change is already running. Wait for it to finish before using the watch again."
    )]
    WatchfaceAlreadyRunning,
    /// An alarm change is already running.
    #[error(
        "An alarm change is already running. Wait for it to finish before using the watch again."
    )]
    AlarmAlreadyRunning,
    /// Pairing is already running.
    #[error("A pairing is already running. Wait for it to finish before using the watch again.")]
    PairingAlreadyRunning,
    /// The one startup check is already running.
    #[error(
        "The saved watch is being checked. Wait a moment, then start the sync or pairing again."
    )]
    StartupCheckAlreadyRunning,
    /// The requested area is not one the session knows.
    #[error("Unknown area `{0}`.")]
    UnknownArea(String),
    /// The device address is not the one this app is set up for.
    #[error("That watch is not the one this session read; connect it first.")]
    UnknownDevice,
    /// A timestamp or date could not be parsed.
    #[error("The date `{0}` could not be read.")]
    BadDate(String),
    /// An external link could not be validated or opened in the system browser.
    #[error("{0}")]
    ExternalLink(String),
    /// The Bluetooth helper is not available.
    #[error("The Bluetooth helper could not be started: {0}")]
    Helper(String),
    /// The capability or device cache was empty for this area.
    #[error("The {0} read has not been made for this watch.")]
    NotRead(String),
    /// The watch has no sleep record for that night.
    #[error("No sleep record was stored for {0}.")]
    SleepNightNotFound(String),
    /// A local export could not be rendered or written.
    #[error("The export could not be written: {0}")]
    Export(String),
}

impl From<huabridge_store::schema::StoreError> for CommandError {
    fn from(error: huabridge_store::schema::StoreError) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<huabridge_store::records::RecordError> for CommandError {
    fn from(error: huabridge_store::records::RecordError) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<huabridge_session::connect::ConnectError> for CommandError {
    fn from(error: huabridge_session::connect::ConnectError) -> Self {
        Self::Session(error.to_string())
    }
}

impl From<huabridge_transport::TransportError> for CommandError {
    fn from(error: huabridge_transport::TransportError) -> Self {
        Self::Helper(error.to_string())
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Command result alias.
pub type CommandResult<T> = Result<T, CommandError>;
