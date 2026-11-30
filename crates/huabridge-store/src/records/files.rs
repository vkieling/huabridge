//! Content-addressed raw files, P2P records and listing snapshots.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use huabridge_proto::codec::p2p::RecordOutput;
use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::policy::Area;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

/// Counter for temporary files written next to content-addressed raw files.
static RAW_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A raw protocol file stored beside the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawFileRef {
    /// Lower-case SHA-256 of the content; also the file name.
    pub sha256: String,
    /// Absolute path of the stored file.
    pub path: PathBuf,
    /// Content length in bytes.
    pub byte_length: i64,
}

/// One stored P2P dictionary record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pRecordRow {
    /// Dictionary class name, for example `skinTemperature`.
    pub class: String,
    /// Start, milliseconds since the epoch (the P2P frame's unit).
    pub start: i64,
    /// Start in ISO 8601.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    /// End in ISO 8601.
    #[serde(rename = "endISO", skip_serializing_if = "Option::is_none")]
    pub end_iso: Option<String>,
    /// Modification time, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modify: Option<i64>,
    /// Dictionary values.
    pub values: Vec<P2pValue>,
}

/// One value inside a P2P record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pValue {
    /// Value id.
    pub id: u32,
    /// Human name, or `unknown(<id>)`.
    pub name: String,
    /// Double value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// String value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub string: Option<String>,
}

/// JSON snapshot the watch returned for a read-only listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SnapshotKind {
    /// `watchfaces` area output.
    Watchfaces,
    /// `apps` area output.
    Apps,
    /// `music` area output.
    Music,
}

impl SnapshotKind {
    /// Area name, matching `huabridge_proto::policy::Area::name`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SnapshotKind::Watchfaces => "watchfaces",
            SnapshotKind::Apps => "apps",
            SnapshotKind::Music => "music",
        }
    }
}

/// One stored snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Which listing this is.
    pub kind: SnapshotKind,
    /// Capture time, epoch seconds.
    pub captured_at: i64,
    /// The area output exactly as the CLI emitted it.
    pub payload: Value,
}

/// The payload stored in `p2p_records.payload_json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pPayload {
    start: i64,
    #[serde(rename = "startISO")]
    start_iso: String,
    end: Option<i64>,
    #[serde(rename = "endISO")]
    end_iso: Option<String>,
    modify: Option<i64>,
    values: Vec<P2pValue>,
}

impl Database {
    /// Writes a raw protocol file next to the database and records where it came from.
    ///
    /// The file name is its SHA-256, so fetching the same bytes twice keeps one file even when the
    /// watch reports it under a new name. See `docs/data/samples.md`.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] or [`RecordError::Sqlite`].
    pub fn store_raw_file(
        &self,
        device_address: &str,
        area: Area,
        name: &str,
        bytes: &[u8],
        fetched_at: i64,
    ) -> Result<RawFileRef, RecordError> {
        let hash = hex_lower(&sha256(bytes));
        let directory = self.raw_dir();
        fs::create_dir_all(&directory).map_err(|source| RecordError::Io {
            path: directory.clone(),
            source,
        })?;
        set_mode(&directory, 0o700);
        let path = directory.join(format!("{hash}.bin"));
        if !path.exists() {
            let temporary = directory.join(format!(
                ".{hash}.{}.{}.tmp",
                std::process::id(),
                RAW_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let write_result = (|| {
                fs::write(&temporary, bytes).map_err(|source| RecordError::Io {
                    path: temporary.clone(),
                    source,
                })?;
                set_mode(&temporary, 0o600);
                fs::rename(&temporary, &path).map_err(|source| RecordError::Io {
                    path: path.clone(),
                    source,
                })?;
                Ok::<(), RecordError>(())
            })();
            if write_result.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            write_result?;
        }
        self.connection().execute(
            "INSERT INTO raw_files
                 (device_address, area, name, sha256, byte_length, stored_path, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(device_address, area, name) DO UPDATE SET
                 sha256 = excluded.sha256,
                 byte_length = excluded.byte_length,
                 stored_path = excluded.stored_path,
                 fetched_at = excluded.fetched_at",
            params![
                device_address,
                area.name(),
                name,
                hash,
                i64::try_from(bytes.len())
                    .map_err(|_| RecordError::InvalidInput("file is too large".to_owned()))?,
                path.to_string_lossy(),
                fetched_at
            ],
        )?;
        Ok(RawFileRef {
            sha256: hash,
            path,
            byte_length: i64::try_from(bytes.len())
                .map_err(|_| RecordError::InvalidInput("file is too large".to_owned()))?,
        })
    }

    /// Looks up one stored raw file reference.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn raw_file(
        &self,
        device_address: &str,
        area: Area,
        name: &str,
    ) -> Result<Option<RawFileRef>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT sha256, stored_path, byte_length FROM raw_files
                 WHERE device_address = ?1 AND area = ?2 AND name = ?3",
                params![device_address, area.name(), name],
                |row| {
                    Ok(RawFileRef {
                        sha256: row.get(0)?,
                        path: PathBuf::from(row.get::<_, String>(1)?),
                        byte_length: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stores P2P dictionary records for one class.
    ///
    /// Times stay
    /// in the frame's millisecond unit.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_p2p_records(
        &self,
        device_address: &str,
        class: &str,
        records: &[RecordOutput],
    ) -> Result<usize, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut written = 0;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO p2p_records
                     (device_address, class, start_ms, end_ms, modify_ms, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(device_address, class, start_ms, end_ms) DO UPDATE SET
                     modify_ms = excluded.modify_ms,
                     payload_json = excluded.payload_json",
            )?;
            for record in records {
                statement.execute(params![
                    device_address,
                    class,
                    record.start,
                    record.end.unwrap_or(0),
                    record.modify,
                    serde_json::to_string(record)?
                ])?;
                written += 1;
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Reads P2P records, optionally for one class only.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn p2p_records(
        &self,
        device_address: &str,
        class: Option<&str>,
    ) -> Result<Vec<P2pRecordRow>, RecordError> {
        let mut statement = self.connection().prepare(
            "SELECT class, payload_json FROM p2p_records
             WHERE device_address = ?1 AND (?2 IS NULL OR class = ?2)
             ORDER BY class, start_ms, end_ms",
        )?;
        let rows = statement.query_map(params![device_address, class], |row| {
            let class: String = row.get(0)?;
            let payload: String = row.get(1)?;
            Ok((class, payload))
        })?;
        let mut records = Vec::new();
        for row in rows {
            let (class, payload) = row?;
            let payload: P2pPayload = serde_json::from_str(&payload)?;
            records.push(P2pRecordRow {
                class,
                start: payload.start,
                start_iso: payload.start_iso,
                end: payload.end,
                end_iso: payload.end_iso,
                modify: payload.modify,
                values: payload.values,
            });
        }
        Ok(records)
    }

    /// Replaces the JSON snapshot of one listing.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_snapshot(
        &self,
        device_address: &str,
        kind: SnapshotKind,
        captured_at: i64,
        payload: &Value,
    ) -> Result<(), RecordError> {
        self.connection().execute(
            "INSERT INTO snapshots (device_address, kind, captured_at, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(device_address, kind) DO UPDATE SET
                 captured_at = excluded.captured_at,
                 payload_json = excluded.payload_json",
            params![
                device_address,
                kind.name(),
                captured_at,
                serde_json::to_string(payload)?
            ],
        )?;
        Ok(())
    }

    /// Reads the snapshot of one listing.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn snapshot(
        &self,
        device_address: &str,
        kind: SnapshotKind,
    ) -> Result<Option<Snapshot>, RecordError> {
        let row: Option<(i64, String)> = self
            .connection()
            .query_row(
                "SELECT captured_at, payload_json FROM snapshots
                 WHERE device_address = ?1 AND kind = ?2",
                params![device_address, kind.name()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        row.map(|(captured_at, payload)| {
            Ok(Snapshot {
                kind,
                captured_at,
                payload: serde_json::from_str(&payload)?,
            })
        })
        .transpose()
    }
}

/// Lower-case hex; used for the SHA-256 raw-file name.
fn hex_lower(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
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
    use crate::records::test_support::*;
    use huabridge_proto::codec::p2p::ValueOutput;
    use huabridge_proto::policy::Area;

    #[test]
    fn raw_files_are_content_addressed_and_referenced_by_hash() {
        let (directory, database) = database();
        let first = database
            .store_raw_file(
                DEVICE,
                Area::Files,
                "sequence_data.bin",
                b"raw sleep",
                1_700_000_000,
            )
            .expect("store raw");
        assert_eq!(first.sha256.len(), 64);
        assert_eq!(first.byte_length, 9);
        assert_eq!(
            first.path,
            database.raw_dir().join(format!("{}.bin", first.sha256))
        );
        assert!(first.path.exists());
        assert_eq!(fs::read(&first.path).expect("read raw"), b"raw sleep");
        assert_eq!(
            database
                .raw_file(DEVICE, Area::Files, "sequence_data.bin")
                .expect("lookup")
                .expect("reference"),
            first
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&first.path)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }

        // A second fetch of the same bytes (another device or name) shares the file.
        let second = database
            .store_raw_file(
                OTHER_DEVICE,
                Area::Files,
                "42_gps.bin",
                b"raw sleep",
                1_700_000_100,
            )
            .expect("store raw again");
        assert_eq!(second.sha256, first.sha256);
        assert_eq!(second.path, first.path);
        let files: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM raw_files", [], |row| row.get(0))
            .expect("count");
        assert_eq!(files, 2);
        assert!(
            database
                .raw_file(DEVICE, Area::Files, "missing.bin")
                .expect("missing raw file")
                .is_none()
        );
        assert!(directory.path().join("raw").exists());
    }

    #[test]
    fn p2p_records_and_snapshots_round_trip() {
        let (_directory, database) = database();
        let record = RecordOutput {
            start: 1_700_000_000_000,
            start_iso: "2023-11-14T22:13:20Z".to_owned(),
            end: Some(1_700_000_060_000),
            end_iso: Some("2023-11-14T22:14:20Z".to_owned()),
            modify: Some(1_700_000_030_000),
            values: vec![ValueOutput {
                id: 400_012_430,
                name: "temperatureCelsius".to_owned(),
                value: Some(33.7),
                string: None,
            }],
        };
        assert_eq!(
            database
                .upsert_p2p_records(DEVICE, "skinTemperature", std::slice::from_ref(&record))
                .expect("p2p"),
            1
        );
        assert_eq!(
            database
                .upsert_p2p_records(DEVICE, "skinTemperature", std::slice::from_ref(&record))
                .expect("p2p again"),
            1
        );
        let rows = database
            .p2p_records(DEVICE, Some("skinTemperature"))
            .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].class, "skinTemperature");
        assert_eq!(rows[0].start, record.start);
        assert_eq!(rows[0].start_iso, record.start_iso);
        assert_eq!(rows[0].end, record.end);
        assert_eq!(rows[0].modify, record.modify);
        assert_eq!(rows[0].values[0].name, "temperatureCelsius");
        assert_eq!(rows[0].values[0].value, Some(33.7));
        assert!(
            database
                .p2p_records(DEVICE, Some("hrv"))
                .expect("other class")
                .is_empty()
        );
        assert_eq!(
            database
                .p2p_records(DEVICE, None)
                .expect("all classes")
                .len(),
            1
        );

        let payload = serde_json::json!({
            "parameters": {"width": 480, "height": 480},
            "faces": [{"fileName": "watchface_1", "version": "1.0"}],
            "names": {"watchface_1": "Synthetic"}
        });
        database
            .upsert_snapshot(DEVICE, SnapshotKind::Watchfaces, 1_700_000_000, &payload)
            .expect("snapshot");
        let snapshot = database
            .snapshot(DEVICE, SnapshotKind::Watchfaces)
            .expect("read snapshot")
            .expect("snapshot");
        assert_eq!(snapshot.kind, SnapshotKind::Watchfaces);
        assert_eq!(snapshot.captured_at, 1_700_000_000);
        assert_eq!(snapshot.payload, payload);

        let updated = serde_json::json!({"faces": []});
        database
            .upsert_snapshot(DEVICE, SnapshotKind::Watchfaces, 1_700_000_100, &updated)
            .expect("replace snapshot");
        let snapshot = database
            .snapshot(DEVICE, SnapshotKind::Watchfaces)
            .expect("read snapshot")
            .expect("snapshot");
        assert_eq!(snapshot.captured_at, 1_700_000_100);
        assert_eq!(snapshot.payload, updated);

        assert!(
            database
                .snapshot(DEVICE, SnapshotKind::Apps)
                .expect("missing snapshot")
                .is_none()
        );
    }
}
