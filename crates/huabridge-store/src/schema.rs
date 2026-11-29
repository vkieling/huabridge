//! SQLite schema and migrations.
//!
//! The store is a single SQLite database per machine, holding every watch the user has used. Each
//! table is keyed by the Bluetooth address plus a natural watch key (epoch timestamp, workout
//! number, record index or slot), so re-syncing a window updates rows instead of duplicating them.
//! Raw protocol files live beside the database and are referenced by SHA-256.
//!
//! There is no Swift counterpart; the data areas and their layouts are specified in
//! `docs/data/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use thiserror::Error;

/// Environment variable that overrides the platform data directory.
pub const DATA_DIR_ENV: &str = "HUABRIDGE_DATA_DIR";

/// Pre-rename data directory override, still accepted with one deprecation line.
pub const DATA_DIR_ENV_LEGACY: &str = "HUAWEI_DATA_DIR";

/// Database file name inside the data directory.
pub const DB_FILE_NAME: &str = "store.sqlite3";

/// First migration: every table the dashboard reads. Dates are UTC (`YYYY-MM-DD` days and epoch
/// seconds for instants), so the schema does not depend on the machine's time zone.
const MIGRATION_1: &str = r#"
CREATE TABLE devices (
    address        TEXT PRIMARY KEY,
    name           TEXT,
    model          TEXT,
    serial         TEXT,
    firmware       TEXT,
    last_seen      INTEGER
);

CREATE TABLE sync_runs (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    device_address TEXT NOT NULL,
    area           TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    finished_at    INTEGER,
    outcome        TEXT NOT NULL,
    message        TEXT,
    record_count   INTEGER
);
CREATE INDEX sync_runs_area ON sync_runs (device_address, area, started_at DESC);

CREATE TABLE daily_totals (
    device_address  TEXT NOT NULL,
    day             TEXT NOT NULL,
    steps           INTEGER NOT NULL,
    calories        INTEGER NOT NULL,
    distance_meters INTEGER NOT NULL,
    PRIMARY KEY (device_address, day)
);

CREATE TABLE activity_minutes (
    device_address     TEXT NOT NULL,
    ts                 INTEGER NOT NULL,
    steps              INTEGER,
    kcal               REAL,
    kcal_raw           INTEGER,
    distance_meters    INTEGER,
    heart_rate         INTEGER,
    spo2               INTEGER,
    resting_heart_rate INTEGER,
    PRIMARY KEY (device_address, ts)
);

CREATE TABLE sleep_records (
    device_address TEXT NOT NULL,
    record_index   INTEGER NOT NULL,
    PRIMARY KEY (device_address, record_index)
);

CREATE TABLE sleep_periods (
    device_address TEXT NOT NULL,
    start_ts       INTEGER NOT NULL,
    end_ts         INTEGER NOT NULL,
    minutes        INTEGER NOT NULL,
    type_code      INTEGER NOT NULL,
    type_name      TEXT NOT NULL,
    record_index   INTEGER NOT NULL,
    PRIMARY KEY (device_address, start_ts, type_code)
);
CREATE INDEX sleep_periods_end ON sleep_periods (device_address, end_ts);

CREATE TABLE workouts (
    device_address            TEXT NOT NULL,
    workout_number            INTEGER NOT NULL,
    status                    INTEGER,
    start_ts                  INTEGER,
    end_ts                    INTEGER,
    activity_type             INTEGER,
    type_name                 TEXT,
    calories                  INTEGER,
    distance_meters           INTEGER,
    steps                     INTEGER,
    duration_seconds          INTEGER,
    total_time                INTEGER,
    elevation_gain_meters     REAL,
    elevation_loss_meters     REAL,
    max_altitude_meters       REAL,
    min_altitude_meters       REAL,
    min_heart_rate            INTEGER,
    max_heart_rate            INTEGER,
    workout_load              INTEGER,
    training_effect_aerobic   REAL,
    training_effect_anaerobic REAL,
    max_met                   INTEGER,
    vo2_max_ml_kg_min         REAL,
    recovery_time_minutes     INTEGER,
    detail_json               TEXT NOT NULL,
    PRIMARY KEY (device_address, workout_number)
);
CREATE INDEX workouts_start ON workouts (device_address, start_ts DESC);

CREATE TABLE workout_samples (
    device_address TEXT NOT NULL,
    workout_number INTEGER NOT NULL,
    ts             INTEGER NOT NULL,
    payload_json   TEXT NOT NULL,
    PRIMARY KEY (device_address, workout_number, ts)
);

CREATE TABLE track_points (
    device_address TEXT NOT NULL,
    workout_number INTEGER NOT NULL,
    kind           TEXT NOT NULL,
    seq            INTEGER NOT NULL,
    ts             INTEGER NOT NULL,
    latitude       REAL,
    longitude      REAL,
    altitude       REAL,
    pause          INTEGER,
    yaw_degrees    REAL,
    distance_meters REAL,
    quality        INTEGER,
    PRIMARY KEY (device_address, workout_number, kind, seq)
);

CREATE TABLE raw_files (
    device_address TEXT NOT NULL,
    area           TEXT NOT NULL,
    name           TEXT NOT NULL,
    sha256         TEXT NOT NULL,
    byte_length    INTEGER NOT NULL,
    stored_path    TEXT NOT NULL,
    fetched_at     INTEGER NOT NULL,
    PRIMARY KEY (device_address, area, name)
);
CREATE INDEX raw_files_sha ON raw_files (sha256);

CREATE TABLE p2p_records (
    device_address TEXT NOT NULL,
    class          TEXT NOT NULL,
    start_ms       INTEGER NOT NULL,
    end_ms         INTEGER NOT NULL,
    modify_ms      INTEGER,
    payload_json   TEXT NOT NULL,
    PRIMARY KEY (device_address, class, start_ms, end_ms)
);

CREATE TABLE snapshots (
    device_address TEXT NOT NULL,
    kind           TEXT NOT NULL,
    captured_at    INTEGER NOT NULL,
    payload_json   TEXT NOT NULL,
    PRIMARY KEY (device_address, kind)
);
"#;

/// Second migration: drop the resting-heart-rate sentinel older builds stored.
///
/// The Fit 4 reports `0` in bitmap 2 bit `0x02` for every minute without a resting value (see
/// `docs/data/activity.md`). The first build stored that sentinel as a reading, so a day's mean
/// came out as 1–2 bpm. Clearing the column makes every `AVG` skip those rows, and it is
/// idempotent: re-running it changes nothing.
const MIGRATION_2: &str = r#"
UPDATE activity_minutes SET resting_heart_rate = NULL WHERE resting_heart_rate <= 0;
"#;

/// Third migration: durable per-record workout detail, TruSleep nights and stress intervals.
///
/// Those fields used to live only in the desktop's raw area JSON, which is overwritten by every
/// sync. The typed tables here keep the historical rows independent of the latest snapshot. Every
/// table is keyed by the watch address and a natural timestamp/number, and `captured_at` lets an
/// older cache document migrate without replacing a newer typed row.
const MIGRATION_3: &str = r#"
CREATE TABLE workout_pace (
    device_address TEXT NOT NULL,
    workout_number INTEGER NOT NULL,
    seq            INTEGER NOT NULL,
    distance       INTEGER,
    unit           TEXT,
    pace_seconds   INTEGER,
    point_index    INTEGER,
    correction     INTEGER,
    captured_at    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_address, workout_number, seq)
);

CREATE TABLE workout_spo2 (
    device_address TEXT NOT NULL,
    workout_number INTEGER NOT NULL,
    seq            INTEGER NOT NULL,
    interval       INTEGER,
    value          INTEGER,
    captured_at    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_address, workout_number, seq)
);

CREATE TABLE workout_sections (
    device_address      TEXT NOT NULL,
    workout_number      INTEGER NOT NULL,
    seq                 INTEGER NOT NULL,
    number              INTEGER,
    time_seconds        INTEGER,
    distance_meters     INTEGER,
    pace                INTEGER,
    heart_rate          INTEGER,
    cadence             INTEGER,
    step_length         INTEGER,
    total_rise          INTEGER,
    total_descend       INTEGER,
    ground_contact_time INTEGER,
    ground_impact       INTEGER,
    swing_angle         INTEGER,
    eversion            INTEGER,
    avg_cadence         INTEGER,
    interval_type       INTEGER,
    dive_max_depth      INTEGER,
    underwater_time     INTEGER,
    break_time          INTEGER,
    captured_at         INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_address, workout_number, seq)
);

CREATE TABLE truesleep_nights (
    device_address TEXT NOT NULL,
    start_ts       INTEGER NOT NULL,
    end_ts         INTEGER NOT NULL,
    summary_json   TEXT NOT NULL,
    captured_at    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_address, start_ts)
);
CREATE INDEX truesleep_nights_end ON truesleep_nights (device_address, end_ts);

CREATE TABLE truesleep_stages (
    device_address TEXT NOT NULL,
    start_ts       INTEGER NOT NULL,
    seq            INTEGER NOT NULL,
    stage_start_ts INTEGER NOT NULL,
    minutes        INTEGER NOT NULL,
    status         INTEGER NOT NULL,
    PRIMARY KEY (device_address, start_ts, seq)
);

CREATE TABLE stress_intervals (
    device_address TEXT NOT NULL,
    start_ts       INTEGER NOT NULL,
    end_ts         INTEGER NOT NULL,
    score          INTEGER NOT NULL,
    level          INTEGER,
    algorithm      INTEGER,
    type_code      INTEGER,
    payload_json   TEXT,
    captured_at    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_address, start_ts, end_ts)
);
CREATE INDEX stress_intervals_start ON stress_intervals (device_address, start_ts);

CREATE TABLE durable_imports (
    device_address TEXT NOT NULL,
    source         TEXT NOT NULL,
    fingerprint    TEXT NOT NULL,
    imported_at    INTEGER NOT NULL,
    PRIMARY KEY (device_address, source)
);
"#;

/// Fourth migration: remember that a workout announced a trajectory file.
///
/// The flag is separate from the stored track points: a partial file read can leave no points while
/// the watch still announced a route, and the detail view uses the flag to say so. `NULL` means no
/// read has reported it yet.
const MIGRATION_4: &str = r#"
ALTER TABLE workouts ADD COLUMN has_trajectory_file INTEGER;
"#;

/// Fifth migration: per-workout completeness markers for the desktop's incremental sync.
///
/// `detail_complete` means a successful workouts area carried that workout's summary, so the reader
/// had advanced past its summary, pace, SpO₂, section and sample stages (an ordinary per-page
/// failure is tolerated exactly as before; a failed summary or an interrupted area leaves the row
/// unmarked). `trajectory_complete` means its GPS file was parsed (with PDR off in the desktop
/// path, or with no PDR error when it is on). The desktop only re-reads workouts that are not
/// marked, so overlapping windows never re-download an old detail. Rows written before this
/// migration default to 0 and are read once more on the next sync.
const MIGRATION_5: &str = r#"
ALTER TABLE workouts ADD COLUMN detail_complete INTEGER NOT NULL DEFAULT 0;
ALTER TABLE workouts ADD COLUMN trajectory_complete INTEGER NOT NULL DEFAULT 0;
"#;

/// Sixth migration: durable per-source window coverage for the desktop's incremental sync.
///
/// A row means one data source was successfully stored over the continuous interval
/// `[continuous_from, covered_to]`. The desktop only narrows a source to its newest point minus an
/// overlap when `continuous_from <= requested_since`, so a first run, a migration, a wider
/// `since_days`, or a partial/failed read keeps the full window. The rows are per source: the basic
/// sleep stream (`07/0D`), the Files sleep document, stress and the trajectories never advance one
/// another's start. There is no Swift counterpart.
const MIGRATION_6: &str = r#"
CREATE TABLE source_coverage (
    device_address  TEXT NOT NULL,
    source          TEXT NOT NULL,
    continuous_from INTEGER NOT NULL,
    covered_to      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (device_address, source)
);
"#;

/// Seventh migration: distrust the first, unproven `detail_complete` markers.
///
/// The earlier build set the marker from a parsed summary alone, although the workout reader
/// tolerates and drops a failed series/sample page. Those rows may hide a detail that never
/// arrived. Clearing them makes the next sync read every workout detail once; from then on the
/// marker is written only from the reader's explicit `detailComplete: true` proof and only after
/// the durable writes finish.
const MIGRATION_7: &str = r#"
UPDATE workouts SET detail_complete = 0;
"#;

/// Eighth migration: durable per-source read status for the sleep and stress screens.
///
/// Coverage answers "which window may the next sync skip"; this table answers "what happened the
/// last time this source was asked, and when did it last succeed". They are deliberately separate:
/// a stale dictionary or an unreadable file can be a successful transfer that stored nothing
/// useful, and a later failed attempt must not erase the last success. The row is per source:
/// basic sleep (`07/0D`), the Files sleep document and stress. A missing row is `not synced`.
const MIGRATION_8: &str = r#"
CREATE TABLE source_status (
    device_address             TEXT NOT NULL,
    source                     TEXT NOT NULL,
    state                      TEXT NOT NULL,
    detail                     TEXT,
    origin                     TEXT,
    window_since               INTEGER,
    window_until               INTEGER,
    attempted_at               INTEGER NOT NULL,
    last_success_at            INTEGER,
    last_success_origin        TEXT,
    last_success_window_since  INTEGER,
    last_success_window_until  INTEGER,
    PRIMARY KEY (device_address, source)
);
"#;

/// Errors from opening or migrating the database.
///
/// The errors opening or migrating the SQLite store can produce.
#[derive(Debug, Error)]
pub enum StoreError {
    /// A SQLite call failed.
    #[error("SQLite failure: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A migration failed.
    #[error("database migration failed: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    /// The data directory or database file could not be touched.
    #[error("store path {} could not be accessed: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// No platform data directory is available (for example, no home directory).
    #[error("no platform data directory is available for the store")]
    NoDataDirectory,
    /// The stored schema version is not representable.
    #[error("invalid store state: {0}")]
    InvalidState(String),
}

/// The migration set. The first migration creates the complete schema; later ones repair data a
/// previous build stored wrongly.
///
/// `rusqlite_migration` records the applied count in `PRAGMA user_version`, so a database written
/// by an older build is upgraded in place on the next open.
#[must_use]
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(MIGRATION_1),
        M::up(MIGRATION_2),
        M::up(MIGRATION_3),
        M::up(MIGRATION_4),
        M::up(MIGRATION_5),
        M::up(MIGRATION_6),
        M::up(MIGRATION_7),
        M::up(MIGRATION_8),
    ])
}

/// An open store: one SQLite connection plus the directory raw files live in.
///
/// The connection is used from one task at a time. The desktop app owns one `Database` behind a
/// mutex; query functions take `&self` and SQLite handles read concurrency.
pub struct Database {
    connection: Connection,
    data_dir: PathBuf,
}

impl Database {
    /// Opens (or creates) the database at `path` and applies every migration.
    ///
    /// The parent directory is created with mode 0700 on Unix and the database file is chmodded
    /// to 0600, because the rows contain personal health data.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`], [`StoreError::Migration`] or [`StoreError::Sqlite`].
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        let data_dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        fs::create_dir_all(&data_dir).map_err(|source| StoreError::Io {
            path: data_dir.clone(),
            source,
        })?;
        set_mode(&data_dir, 0o700);

        let mut connection = Connection::open(&path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )?;
        migrations().to_latest(&mut connection)?;
        set_mode(&path, 0o600);
        Ok(Self {
            connection,
            data_dir,
        })
    }

    /// Opens the database in the platform data directory, or `HUABRIDGE_DATA_DIR`.
    ///
    /// macOS: `~/Library/Application Support/huabridge/store.sqlite3`; Linux:
    /// `~/.local/share/huabridge/store.sqlite3`. The first call copies a pre-rename
    /// `…/huawei-fit` tree to the HuaBridge directory when the latter is absent (see
    /// `huabridge_config::migration`).
    ///
    /// # Errors
    ///
    /// [`StoreError::NoDataDirectory`] when no data directory is available, plus everything
    /// [`Database::open`] reports.
    pub fn open_default() -> Result<Self, StoreError> {
        if let Some(value) = huabridge_config::env::var(DATA_DIR_ENV, DATA_DIR_ENV_LEGACY) {
            return Self::open(expand_tilde(PathBuf::from(value)).join(DB_FILE_NAME));
        }
        let base = directories::BaseDirs::new()
            .ok_or(StoreError::NoDataDirectory)?
            .data_dir()
            .to_path_buf();
        Self::open_in_platform_data_dir(&base)
    }

    /// Opens the database under an explicit platform data directory, adopting a pre-rename
    /// `huawei-fit` tree on the first call.
    ///
    /// This is the testable half of [`Database::open_default`]: it never touches the user's home
    /// unless the caller passes it.
    ///
    /// # Errors
    ///
    /// As [`Database::open`].
    pub fn open_in_platform_data_dir(base: &Path) -> Result<Self, StoreError> {
        Self::open(huabridge_config::adopt_data_directory(base).join(DB_FILE_NAME))
    }

    /// Opens an in-memory database, for tests and `--sim` runs that should not persist.
    ///
    /// Raw files would be written below the system temporary directory; pass a directory to
    /// [`Database::open`] when a test needs to inspect them.
    ///
    /// # Errors
    ///
    /// [`StoreError::Migration`] or [`StoreError::Sqlite`].
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let mut connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        migrations().to_latest(&mut connection)?;
        Ok(Self {
            connection,
            data_dir: std::env::temp_dir().join("huabridge"),
        })
    }

    /// The raw SQLite connection.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Directory raw protocol files are stored in (`<data dir>/raw`).
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Directory raw protocol files are stored in (`<data dir>/raw`).
    #[must_use]
    pub fn raw_dir(&self) -> PathBuf {
        self.data_dir.join("raw")
    }

    /// The applied migration count (`PRAGMA user_version`).
    ///
    /// # Errors
    ///
    /// [`StoreError::Sqlite`] or [`StoreError::InvalidState`] for a negative version.
    pub fn schema_version(&self) -> Result<usize, StoreError> {
        let version: i64 = self
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        usize::try_from(version)
            .map_err(|_| StoreError::InvalidState(format!("negative schema version {version}")))
    }
}

/// The platform data directory for the store.
///
/// # Errors
///
/// [`StoreError::NoDataDirectory`] when `directories` cannot resolve one.
pub fn default_data_dir() -> Result<PathBuf, StoreError> {
    directories::BaseDirs::new()
        .map(|base| {
            base.data_dir()
                .join(huabridge_config::migration::DATA_DIRECTORY)
        })
        .ok_or(StoreError::NoDataDirectory)
}

/// Expands a leading `~` in an override path.
fn expand_tilde(path: PathBuf) -> PathBuf {
    directories::BaseDirs::new().map_or(path.clone(), |base| {
        expand_tilde_with(path, base.home_dir())
    })
}

/// [`expand_tilde`] against an explicit home directory, so the rule is testable offline.
fn expand_tilde_with(path: PathBuf, home: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    if text == "~" || text.starts_with("~/") {
        let rest = text.strip_prefix('~').unwrap_or(text);
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        return home.join(rest);
    }
    path
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

/// Permissions are not modelled on non-Unix platforms.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_platform_open_copies_the_legacy_data_directory_once() {
        let base = tempfile::tempdir().expect("temp dir");
        let legacy = base.path().join("huawei-fit");
        fs::create_dir_all(legacy.join("cache")).expect("legacy cache");
        fs::write(legacy.join("cache/area.json"), "[]").expect("legacy marker");

        let database =
            Database::open_in_platform_data_dir(base.path()).expect("open platform store");
        assert_eq!(database.data_dir(), base.path().join("huabridge"));
        assert!(base.path().join("huabridge/cache/area.json").is_file());
        // Copied, never moved.
        assert!(legacy.join("cache/area.json").is_file());

        // A second open keeps the new directory and does not copy again.
        drop(database);
        fs::write(legacy.join("cache/area.json"), "[1]").expect("change legacy marker");
        let reopened =
            Database::open_in_platform_data_dir(base.path()).expect("reopen platform store");
        assert_eq!(
            fs::read_to_string(reopened.data_dir().join("cache/area.json")).expect("copied marker"),
            "[]"
        );
    }

    #[test]
    fn migrations_apply_from_empty_and_are_idempotent() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("store.sqlite3");
        let database = Database::open(&path).expect("open empty database");
        assert_eq!(database.schema_version().expect("version"), 8);

        let tables: Vec<String> = database
            .connection()
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        for expected in [
            "activity_minutes",
            "daily_totals",
            "devices",
            "durable_imports",
            "p2p_records",
            "raw_files",
            "sleep_periods",
            "sleep_records",
            "snapshots",
            "source_coverage",
            "source_status",
            "stress_intervals",
            "sync_runs",
            "track_points",
            "truesleep_nights",
            "truesleep_stages",
            "workout_pace",
            "workout_samples",
            "workout_sections",
            "workout_spo2",
            "workouts",
        ] {
            assert!(
                tables.iter().any(|table| table == expected),
                "missing table {expected} in {tables:?}"
            );
        }
        drop(database);

        // Re-opening the same file applies no migration and keeps the data.
        let reopened = Database::open(&path).expect("reopen database");
        assert_eq!(reopened.schema_version().expect("version"), 8);
        assert_eq!(
            migrations()
                .pending_migrations(reopened.connection())
                .expect("pending"),
            0
        );
    }

    #[test]
    fn the_database_file_is_private_and_in_memory_databases_work() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("store.sqlite3");
        let database = Database::open(&path).expect("open database");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&path).expect("metadata").permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(database.data_dir())
                    .expect("directory metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        assert_eq!(database.raw_dir(), directory.path().join("raw"));

        let memory = Database::open_in_memory().expect("in-memory database");
        assert_eq!(memory.schema_version().expect("version"), 8);
        assert!(!memory.data_dir().as_os_str().is_empty());
    }

    #[test]
    fn the_resting_heart_rate_sentinel_is_cleared_by_the_second_migration() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("store.sqlite3");

        // A database as the first build left it: migration 1 only, with the watch's `0` sentinel
        // stored as a reading (bitmap 2 bit `0x02`, `docs/data/activity.md`).
        {
            let mut connection = Connection::open(&path).expect("open raw database");
            Migrations::new(vec![M::up(MIGRATION_1)])
                .to_latest(&mut connection)
                .expect("first migration");
            connection
                .execute(
                    "INSERT INTO activity_minutes
                         (device_address, ts, heart_rate, resting_heart_rate)
                     VALUES ('AA:BB:CC:DD:EE:FF', 1000, 60, 0)",
                    [],
                )
                .expect("insert sentinel row");
            assert_eq!(
                connection
                    .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                    .expect("version"),
                1
            );
        }

        let database = Database::open(&path).expect("upgrade database");
        assert_eq!(database.schema_version().expect("version"), 8);
        let stored: Option<i64> = database
            .connection()
            .query_row(
                "SELECT resting_heart_rate FROM activity_minutes WHERE ts = 1000",
                [],
                |row| row.get(0),
            )
            .expect("stored value");
        assert_eq!(stored, None);
    }

    #[test]
    fn the_unproven_workout_detail_markers_are_cleared_by_the_seventh_migration() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("store.sqlite3");
        {
            let mut connection = Connection::open(&path).expect("open raw database");
            Migrations::new(vec![
                M::up(MIGRATION_1),
                M::up(MIGRATION_2),
                M::up(MIGRATION_3),
                M::up(MIGRATION_4),
                M::up(MIGRATION_5),
                M::up(MIGRATION_6),
            ])
            .to_latest(&mut connection)
            .expect("six migrations");
            connection
                .execute(
                    "INSERT INTO workouts
                         (device_address, workout_number, detail_json, detail_complete)
                     VALUES ('AA:BB:CC:DD:EE:FF', 7, '{}', 1)",
                    [],
                )
                .expect("old marker");
            assert_eq!(
                connection
                    .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                    .expect("version"),
                6
            );
        }

        let database = Database::open(&path).expect("upgrade database");
        assert_eq!(database.schema_version().expect("version"), 8);
        let complete: i64 = database
            .connection()
            .query_row(
                "SELECT detail_complete FROM workouts WHERE workout_number = 7",
                [],
                |row| row.get(0),
            )
            .expect("marker");
        assert_eq!(complete, 0, "an old unproven marker is not trusted");
    }

    #[test]
    fn an_override_data_directory_is_expanded() {
        let home = Path::new("/home/tester");
        assert_eq!(expand_tilde_with(PathBuf::from("~"), home), home);
        assert_eq!(
            expand_tilde_with(PathBuf::from("~/data"), home),
            home.join("data")
        );
        assert_eq!(
            expand_tilde_with(PathBuf::from("relative/store"), home),
            PathBuf::from("relative/store")
        );
        assert_eq!(
            expand_tilde_with(PathBuf::from("/absolute/store"), home),
            PathBuf::from("/absolute/store")
        );
        assert_eq!(
            default_data_dir().expect("data dir"),
            directories::BaseDirs::new()
                .expect("home")
                .data_dir()
                .join("huabridge")
        );
    }
}
