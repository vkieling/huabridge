//! Tauri command handlers, grouped by the screen or service they serve.
//!
//! `lib.rs` keeps the builder, the event observers and the diagnostics; every command lives in one
//! of these modules and is re-exported here so `collect_commands!` keeps the same names.

pub(crate) use std::sync::Arc;

pub(crate) use serde::Serialize;
pub(crate) use specta::Type;
pub(crate) use tauri::{AppHandle, Manager as _, State};
pub(crate) use tauri_specta::{Builder, Event as _};

pub(crate) use huabridge_session::account::{
    self as account_source, Account, AccountError, AccountSourceKind, ResolvedAccount,
};
pub(crate) use huabridge_session::connect::ConnectError;
pub(crate) use huabridge_session::music_upload::UploadSessions as _;
pub(crate) use huabridge_transport::Discovery as _;

pub(crate) use crate::dto::{
    AccountStatus, AlarmManageResult, AlarmSettings, AreaSyncStatus, CapabilityReport,
    ConnectionSnapshot, DayDetail, DayMetric, DaySummary, DemoModelOption, DemoStatus, DeviceInfo,
    DeviceSummary, ExportFile, ExportFormat, MusicDeleteResult, MusicLibrary, MusicUploadProgress,
    MusicUploadResult, PairOutcome, PairProgress, PairingStatus, ProviderDownloadProgress,
    SleepNight, SourceStatus, StartupStatus, SyncProgress, SyncRequest, SyncRun, SyncTrigger,
    TraceEvent, WatchfaceInfo, WatchfaceManageResult, WatchfaceOperation, WorkoutDetailPayload,
    WorkoutSummary,
};
pub(crate) use crate::error::{CommandError, CommandResult};
pub(crate) use crate::opener::{OpenerUpload, WatchOpener};
pub(crate) use crate::pair::{PairObserver, pair as run_pair};
pub(crate) use crate::providers::apple_music::{
    AppleMusic, AppleMusicDownloadRequest, AppleMusicDownloadResult, AppleMusicResolveProgress,
    AppleMusicResolveResult,
};
pub(crate) use crate::providers::spotify::{
    Spotify, SpotifyDownloadRequest, SpotifyDownloadResult, SpotifyResolveProgress,
    SpotifyResolveResult, SpotifyResolves, SpotifyToolStatus,
};
pub(crate) use crate::providers::youtube::{
    LibrarySummary, Youtube, YoutubeDownloadProgress, YoutubeDownloadRequest,
    YoutubeDownloadResult, YoutubeDownloads, YoutubePlaylist, YoutubeToolStatus,
};
pub(crate) use crate::providers::{
    DOWNLOAD_DIRECTORY, ProviderArchiveItem, ProviderItem, ProviderKind, ProviderPlaylist,
    ProviderStatus, ProviderUploadRequest, Providers, TempDownload, demo as provider_demo,
    download, episode_file_name, extension_from, temporary_episode_path,
};
pub(crate) use crate::state::AppState;
pub(crate) use crate::sync::{
    SyncObserver, TraceEmitter, demo_store_is_empty, seed_demo, start_sync as run_sync,
};
pub(crate) use huabridge_store::export::{
    DailyMetricRow, ExportError, daily_metric_csv, workout_gpx_from_store, workout_tcx_from_store,
};

mod alarms;
mod app;
mod device;
mod export;
mod health;
mod music;
mod providers;
mod sync;
mod system;
mod watchface;

pub(crate) use alarms::*;
pub(crate) use app::*;
pub(crate) use device::*;
pub(crate) use export::*;
pub(crate) use health::*;
pub(crate) use music::*;
pub(crate) use providers::*;
pub(crate) use sync::*;
pub(crate) use system::*;
pub(crate) use watchface::*;

/// Shared command-boundary helpers.
use super::*;

/// Whether a watch write may start: the simulator needs no confirmation, a real watch does.
#[must_use]
pub(crate) fn watch_write_confirmed(demo: bool, confirmed: bool) -> bool {
    demo || confirmed
}

pub(crate) fn shared(state: &State<'_, Arc<AppState>>) -> Arc<AppState> {
    Arc::clone(state.inner())
}
