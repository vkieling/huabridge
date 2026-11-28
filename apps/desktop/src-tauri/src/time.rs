//! Time and privacy helpers shared by the commands and the view-model mapping.
//!
//! The watch stores UTC seconds; the screens show the machine's local offset. Every instant that
//! leaves this crate is formatted with `chrono::Local` so the TypeScript `Date` parser and the
//! existing `format.ts` helpers agree. Dates are local calendar days.

use chrono::{DateTime, Local, NaiveDate, TimeZone as _, Utc};

/// Formats an epoch-second instant in the machine's local offset.
#[must_use]
pub fn local_iso(timestamp: i64) -> String {
    DateTime::<Utc>::from_timestamp(timestamp, 0)
        .map(|instant| {
            instant
                .with_timezone(&Local)
                .format("%Y-%m-%dT%H:%M:%S%:z")
                .to_string()
        })
        .unwrap_or_else(|| "1970-01-01T00:00:00+00:00".to_owned())
}

/// The local calendar day of an epoch-second instant.
#[must_use]
pub fn local_date(timestamp: i64) -> String {
    DateTime::<Utc>::from_timestamp(timestamp, 0)
        .map(|instant| instant.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_owned())
}

/// The current instant formatted like [`local_iso`].
#[must_use]
pub fn now_iso() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// Formats an epoch-millisecond instant in the machine's local offset, with milliseconds.
///
/// The Music snapshot time uses this so two successful reads in the same second are still
/// distinguishable; a screen can then tell a fresh read from the one an upload followed.
#[must_use]
pub fn local_iso_millis(timestamp_millis: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(timestamp_millis)
        .map(|instant| {
            instant
                .with_timezone(&Local)
                .format("%Y-%m-%dT%H:%M:%S%.3f%:z")
                .to_string()
        })
        .unwrap_or_else(|| "1970-01-01T00:00:00.000+00:00".to_owned())
}

/// The current UTC instant.
#[must_use]
pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

/// Parses a local `YYYY-MM-DD` day into its inclusive-start, exclusive-end epoch bounds.
///
/// # Errors
///
/// The raw string when it is not a calendar day.
pub fn day_bounds(day: &str) -> Result<(i64, i64), String> {
    let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| day.to_owned())?;
    let start = Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).ok_or_else(|| day.to_owned())?)
        .earliest()
        .ok_or_else(|| day.to_owned())?
        .timestamp();
    let end = Local
        .from_local_datetime(
            &date
                .succ_opt()
                .ok_or_else(|| day.to_owned())?
                .and_hms_opt(0, 0, 0)
                .ok_or_else(|| day.to_owned())?,
        )
        .earliest()
        .ok_or_else(|| day.to_owned())?
        .timestamp();
    Ok((start, end))
}

/// The local day `offset` days before `day`.
///
/// # Errors
///
/// The raw string when `day` is not a calendar day.
pub fn shift_day(day: &str, offset: i64) -> Result<String, String> {
    let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| day.to_owned())?;
    date.checked_add_signed(chrono::Duration::days(offset))
        .map(|shifted| shifted.format("%Y-%m-%d").to_string())
        .ok_or_else(|| day.to_owned())
}

/// Every local day from `from` to `to` inclusive.
///
/// # Errors
///
/// The raw string when either end is not a calendar day.
pub fn day_range(from: &str, to: &str) -> Result<Vec<String>, String> {
    let first = NaiveDate::parse_from_str(from, "%Y-%m-%d").map_err(|_| from.to_owned())?;
    let last = NaiveDate::parse_from_str(to, "%Y-%m-%d").map_err(|_| to.to_owned())?;
    let mut days = Vec::new();
    let mut cursor = first;
    while cursor <= last {
        days.push(cursor.format("%Y-%m-%d").to_string());
        cursor = cursor.succ_opt().ok_or_else(|| to.to_owned())?;
    }
    Ok(days)
}

/// Masks a Bluetooth address for display: the first three octets stay readable.
#[must_use]
pub fn mask_address(address: &str) -> String {
    let parts: Vec<&str> = address.split(':').collect();
    if parts.len() == 6 {
        format!("{}:{}:{}:xx:xx:xx", parts[0], parts[1], parts[2])
    } else {
        "xx:xx:xx:xx:xx:xx".to_owned()
    }
}

/// Masks a serial number, keeping only its last four characters.
#[must_use]
pub fn mask_serial(serial: &str) -> String {
    if serial.is_empty() {
        return "—".to_owned();
    }
    let visible: String = serial
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("****{visible}")
}

/// The human label of a `huabridge_proto::policy::Area`, as the sync dialog shows it.
#[must_use]
pub fn area_label(area: &str) -> &'static str {
    match area {
        "device" => "Device",
        "activity" => "Activity",
        "sleep" => "Sleep",
        "workouts" => "Workouts",
        "alarms" => "Alarms",
        "watchfaces" => "Watchfaces",
        "apps" => "Apps",
        "music" => "Music",
        "contacts" => "Contacts",
        "files" => "Files",
        "p2p" => "P2P dictionary",
        _ => "Area",
    }
}
