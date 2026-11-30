//! Device, watch-settings, music, contacts, capability and sync-status queries.

use super::*;

pub(super) fn device_battery(cache: &AreaCache) -> CommandResult<Option<(u32, bool)>> {
    let Some(value) = cached(cache, "device")? else {
        return Ok(None);
    };
    let level = value
        .get("battery")
        .and_then(|battery| battery.get("level"))
        .and_then(Value::as_u64)
        .and_then(|level| u32::try_from(level).ok());
    let charging = value
        .get("battery")
        .and_then(|battery| battery.get("componentStatus"))
        .and_then(Value::as_array)
        .is_some_and(|status| status.iter().any(|value| value.as_u64() == Some(1)));
    Ok(level.map(|level| (level, charging)))
}

/// The Device and Watch-settings screens' data.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first device sync, or a cache error.
pub fn device_info(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    device_name: &str,
) -> CommandResult<DeviceInfo> {
    let value = require_cached(cache, "device")?;
    let product = value.get("productInformation").cloned().unwrap_or_default();
    let battery = device_battery(cache)?;
    let stored = database.device(device)?;
    let watchfaces = watchfaces(cache)?;
    let apps = apps(cache)?;
    let music = music(cache)?;
    let contacts = contacts(cache)?;
    let alarms = alarms(cache)?;
    let capabilities = cached(cache, "capabilities")?.unwrap_or_default();
    let service_count = capabilities
        .get("services")
        .and_then(Value::as_array)
        .map_or(0, |services| services.len() as u32);
    let expanded = expanded_map(&capabilities);
    let read_at = time::now_iso();
    let model = stored
        .as_ref()
        .and_then(|record| record.model.clone())
        .or_else(|| text(&product, "productModel"))
        .unwrap_or_else(|| device_name.to_owned());
    let serial = stored
        .as_ref()
        .and_then(|record| record.serial.clone())
        .or_else(|| text(&product, "serialNumber"))
        .unwrap_or_default();
    let settings = settings_groups(&product, &watchfaces, &apps, &contacts, &alarms, &expanded);
    Ok(DeviceInfo {
        device_id: device.to_owned(),
        product_model: model,
        firmware: text(&product, "softwareVersion").unwrap_or_default(),
        hardware: text(&product, "hardwareVersion").unwrap_or_default(),
        package_name: text(&product, "packageName").unwrap_or_default(),
        region: region_name(
            product
                .get("regionCode")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
        ),
        serial_masked: time::mask_serial(&serial),
        battery_percent: battery.map(|(level, _)| level),
        charging: battery.is_some_and(|(_, charging)| charging),
        service_count,
        watchfaces,
        apps,
        music,
        contacts,
        alarms,
        smart_alarm_supported: false,
        wear_status: "Read-only model; wear status is not interpreted".to_owned(),
        settings,
        read_at,
    })
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn region_name(code: u64) -> String {
    match code {
        1 => "Europe".to_owned(),
        0 => "Not reported".to_owned(),
        other => format!("Region {other}"),
    }
}

pub(crate) fn watchfaces(cache: &AreaCache) -> CommandResult<Vec<WatchfaceInfo>> {
    let Some(value) = cached(cache, "watchfaces")? else {
        return Ok(Vec::new());
    };
    let read: WatchfacesRead =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "watchfaces".to_owned(),
            detail: error.to_string(),
        })?;
    Ok(watchface_infos(&read))
}

/// Maps one `27` read to the screen's rows.
///
/// The flags come from tag `05`; tag `07` (`expandedType`) is a different field and must not be
/// read as a family flag (`docs/data/watchfaces.md`). Shared with the manage command so its
/// post-operation list is built exactly like a cached read.
pub(crate) fn watchface_infos(read: &WatchfacesRead) -> Vec<WatchfaceInfo> {
    let names = read.names.clone().unwrap_or_default();
    read.faces
        .iter()
        .map(|face| {
            let file_name = face.file_name.clone().unwrap_or_default();
            let name = names.get(&file_name).cloned().unwrap_or_else(|| {
                if file_name.is_empty() {
                    "Unnamed face".to_owned()
                } else {
                    file_name.clone()
                }
            });
            let type_byte = face.r#type.unwrap_or(0);
            let active = type_byte & 0x01 != 0;
            let factory = type_byte & 0x02 != 0;
            let editable = type_byte & 0x08 != 0;
            let video = type_byte & 0x10 != 0;
            let photo = type_byte & 0x20 != 0;
            let trial = type_byte & 0x40 != 0;
            let kaleidoscope = type_byte & 0x80 != 0;
            let kind = if trial {
                WatchfaceKind::Trial
            } else if video {
                WatchfaceKind::Video
            } else if photo {
                WatchfaceKind::Photo
            } else if editable {
                WatchfaceKind::Editable
            } else if factory {
                WatchfaceKind::Factory
            } else {
                WatchfaceKind::Other
            };
            WatchfaceInfo {
                name,
                file_name,
                current: active,
                active,
                version: face.version.clone().unwrap_or_default(),
                factory,
                editable,
                photo,
                video,
                trial,
                kaleidoscope,
                kind,
            }
        })
        .collect()
}

fn apps(cache: &AreaCache) -> CommandResult<Vec<WatchAppInfo>> {
    let Some(value) = cached(cache, "apps")? else {
        return Ok(Vec::new());
    };
    let read: AppsRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "apps".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(read
        .apps
        .into_iter()
        .map(|app| WatchAppInfo {
            name: app
                .name
                .or(app.package)
                .unwrap_or_else(|| "Unnamed".to_owned()),
            version: app.version.unwrap_or_default(),
            size_kb: i64::try_from(app.size.unwrap_or_default() / 1024).unwrap_or_default(),
        })
        .collect())
}

fn music(cache: &AreaCache) -> CommandResult<MusicStorage> {
    let Some(value) = cached(cache, "music")? else {
        return Ok(MusicStorage {
            tracks: 0,
            playlists: Vec::new(),
            available_space_mb: 0,
        });
    };
    let read: MusicRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "music".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(MusicStorage {
        tracks: u32::try_from(read.tracks.len()).unwrap_or(u32::MAX),
        playlists: read
            .playlists
            .into_iter()
            .map(|playlist| PlaylistInfo {
                id: playlist.id.and_then(|value| i64::try_from(value).ok()),
                name: playlist.name.unwrap_or_else(|| "Playlist".to_owned()),
                tracks: u32::try_from(playlist.frame_count.unwrap_or_default()).unwrap_or(u32::MAX),
            })
            .collect(),
        // The `25/04` tag `02` value is already megabytes.
        available_space_mb: i64::try_from(read.capabilities.available_space.unwrap_or_default())
            .unwrap_or_default(),
    })
}

/// The Music screen's data: capabilities, tracks and playlists.
///
/// `synced` distinguishes "the music area was never read" from "the watch stores nothing", because
/// the Fit 4 legitimately reports zero tracks. `read_at` is the area document's write time (the
/// last successful read), never the time of this query; empty means the filesystem did not report
/// one. `incomplete` means the codec stopped at its page cap, so `tracks` is a prefix.
///
/// # Errors
///
/// A cache read or parse failure.
pub fn music_library(cache: &AreaCache) -> CommandResult<MusicLibrary> {
    let Some(value) = cached(cache, "music")? else {
        return Ok(MusicLibrary {
            tracks: Vec::new(),
            playlists: Vec::new(),
            formats: Vec::new(),
            max_tracks: None,
            available_space_mb: None,
            frame_count: 0,
            synced: false,
            read_at: String::new(),
            incomplete: false,
        });
    };
    let read_at = cache
        .modified("music")
        .map(time::local_iso_millis)
        .unwrap_or_default();
    let read: MusicRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "music".to_owned(),
        detail: error.to_string(),
    })?;
    let MusicRead {
        capabilities,
        frame_count,
        tracks,
        playlists,
        pages_truncated,
    } = read;
    Ok(MusicLibrary {
        tracks: tracks
            .into_iter()
            .map(|track| MusicTrackInfo {
                index: track.index.and_then(|value| i64::try_from(value).ok()),
                title: track.title.unwrap_or_default(),
                artist: track.artist.unwrap_or_default(),
                file: track.file.unwrap_or_default(),
            })
            .collect(),
        playlists: playlists
            .into_iter()
            .map(|playlist| PlaylistInfo {
                id: playlist.id.and_then(|value| i64::try_from(value).ok()),
                name: playlist.name.unwrap_or_else(|| "Playlist".to_owned()),
                tracks: u32::try_from(playlist.frame_count.unwrap_or_default()).unwrap_or(u32::MAX),
            })
            .collect(),
        formats: capabilities.formats.unwrap_or_default(),
        max_tracks: capabilities
            .max_music_count
            .and_then(|value| i64::try_from(value).ok()),
        available_space_mb: capabilities
            .available_space
            .and_then(|value| i64::try_from(value).ok()),
        frame_count: i64::try_from(frame_count).unwrap_or(i64::MAX),
        synced: true,
        read_at,
        incomplete: pages_truncated,
    })
}

fn contacts(cache: &AreaCache) -> CommandResult<ContactsInfo> {
    let Some(value) = cached(cache, "contacts")? else {
        return Ok(ContactsInfo {
            supported: false,
            capacity: None,
        });
    };
    let read: ContactCapacity =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "contacts".to_owned(),
            detail: error.to_string(),
        })?;
    Ok(ContactsInfo {
        supported: true,
        capacity: read
            .max_contacts
            .and_then(|value| i64::try_from(value).ok()),
    })
}

pub(crate) fn alarms(cache: &AreaCache) -> CommandResult<Vec<AlarmInfo>> {
    let Some(value) = cached(cache, "alarms")? else {
        return Ok(Vec::new());
    };
    let read: AlarmsRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "alarms".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(alarm_infos(&read))
}

/// Maps a decoded alarm document to the rows the Settings screen shows.
#[must_use]
pub(crate) fn alarm_infos(read: &AlarmsRead) -> Vec<AlarmInfo> {
    read.event_alarms
        .as_deref()
        .unwrap_or_default()
        .iter()
        .cloned()
        .filter_map(alarm_row)
        .collect()
}

fn alarm_row(alarm: EventAlarm) -> Option<AlarmInfo> {
    Some(AlarmInfo {
        index: u32::try_from(alarm.index?).unwrap_or_default(),
        enabled: alarm.enabled.unwrap_or(false),
        hour: u32::try_from(alarm.hour?).ok()?,
        minute: u32::try_from(alarm.minute?).ok()?,
        repeat_days: repeat_days(alarm.repeat.unwrap_or_default()),
        name: alarm.name.unwrap_or_default(),
    })
}

/// Alarm repeat mask: bit 0 is Monday, per `docs/data/other.md` and
/// `huabridge_proto::codec::alarms::repeat_day_numbers`.
fn repeat_days(mask: u64) -> Vec<u32> {
    huabridge_proto::codec::alarms::repeat_day_numbers(mask)
        .into_iter()
        .map(u32::from)
        .collect()
}

/// The repeat days in the Settings row and next-alarm copy.
fn repeat_label(days: &[u32]) -> String {
    match days {
        [] => "once".to_owned(),
        [1, 2, 3, 4, 5] => "weekdays".to_owned(),
        [6, 7] => "weekends".to_owned(),
        [1, 2, 3, 4, 5, 6, 7] => "every day".to_owned(),
        _ => {
            const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            days.iter()
                .filter_map(|day| {
                    usize::try_from(*day)
                        .ok()
                        .and_then(|day| day.checked_sub(1))
                        .and_then(|day| NAMES.get(day))
                })
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

fn settings_groups(
    product: &Value,
    watchfaces: &[WatchfaceInfo],
    apps: &[WatchAppInfo],
    contacts: &ContactsInfo,
    alarms: &[AlarmInfo],
    expanded: &BTreeMap<String, bool>,
) -> Vec<WatchSettingGroup> {
    let device = |label: &str, value: String| WatchSettingRow {
        label: label.to_owned(),
        value,
        hint: None,
    };
    vec![
        WatchSettingGroup {
            id: "connection".to_owned(),
            title: "Connection".to_owned(),
            description: "Read from the watch; this screen does not change these values."
                .to_owned(),
            rows: vec![
                device(
                    "Product model",
                    text(product, "productModel").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device(
                    "Firmware",
                    text(product, "softwareVersion").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device(
                    "Hardware",
                    text(product, "hardwareVersion").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device("Alarms", format!("{} stored", alarms.len())),
            ],
        },
        WatchSettingGroup {
            id: "alarms".to_owned(),
            title: "Alarms".to_owned(),
            description:
                "Event alarms read from the watch. The repeat mask is shown as the days it sets."
                    .to_owned(),
            rows: if alarms.is_empty() {
                vec![device("Event alarms", "None stored".to_owned())]
            } else {
                alarms
                    .iter()
                    .map(|alarm| WatchSettingRow {
                        label: if alarm.name.is_empty() {
                            format!("Alarm {}", alarm.index + 1)
                        } else {
                            alarm.name.clone()
                        },
                        value: format!(
                            "{}, {:02}:{:02}, {}",
                            if alarm.enabled { "On" } else { "Off" },
                            alarm.hour,
                            alarm.minute,
                            repeat_label(&alarm.repeat_days)
                        ),
                        hint: None,
                    })
                    .collect()
            },
        },
        WatchSettingGroup {
            id: "display".to_owned(),
            title: "Display".to_owned(),
            description: "Watchfaces and screen parameters.".to_owned(),
            rows: vec![
                device("Installed watchfaces", format!("{}", watchfaces.len())),
                device("Current face", "Not reported by this read".to_owned()),
            ],
        },
        WatchSettingGroup {
            id: "sleep".to_owned(),
            title: "Sleep and sensors".to_owned(),
            description: "What the watch reports; thresholds cannot be read.".to_owned(),
            rows: vec![
                device("Sleep stages", "On".to_owned()),
                device(
                    "Blood oxygen",
                    if expanded.get("spo2").copied().unwrap_or(true) {
                        "Spot readings only".to_owned()
                    } else {
                        "Not advertised".to_owned()
                    },
                ),
                device("Skin temperature", flag_row(expanded, "temperature")),
            ],
        },
        WatchSettingGroup {
            id: "apps".to_owned(),
            title: "Apps and contacts".to_owned(),
            description: "On-watch storage, not the phone's library. Music has its own screen."
                .to_owned(),
            rows: vec![
                device("Apps", format!("{} installed", apps.len())),
                device(
                    "Contacts",
                    if contacts.supported {
                        format!(
                            "{} contacts",
                            contacts.capacity.map_or_else(
                                || "capacity unknown".to_owned(),
                                |value| value.to_string()
                            )
                        )
                    } else {
                        "Not supported by this watch".to_owned()
                    },
                ),
            ],
        },
    ]
}

fn flag_row(expanded: &BTreeMap<String, bool>, key: &str) -> String {
    if expanded.get(key).copied().unwrap_or(false) {
        "Advertised".to_owned()
    } else {
        "Not advertised".to_owned()
    }
}

/* ------------------------------------------------------------ capabilities */

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapabilitiesDoc {
    #[serde(default)]
    services: Vec<ServiceDoc>,
    #[serde(default)]
    expanded_capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    areas: BTreeMap<String, AreaAvailabilityDoc>,
}

#[derive(Debug, Deserialize)]
struct ServiceDoc {
    id: String,
    name: String,
    #[serde(default)]
    commands: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AreaAvailabilityDoc {
    supported: bool,
    reason: String,
}

fn expanded_map(value: &Value) -> BTreeMap<String, bool> {
    value
        .get("expandedCapabilities")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_bool()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// The capability screen's rows, services and documented bits.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first capability read, or a cache error.
pub fn capability_report(cache: &AreaCache) -> CommandResult<CapabilityReport> {
    let value = require_cached(cache, "capabilities")?;
    let doc: CapabilitiesDoc =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "capabilities".to_owned(),
            detail: error.to_string(),
        })?;
    let mut rows = Vec::new();
    for (area, availability) in &doc.areas {
        rows.push(CapabilityRow {
            id: area.clone(),
            label: time::area_label(area).to_owned(),
            gate: availability.reason.clone(),
            status: if availability.supported {
                CapabilityStatus::Supported
            } else {
                CapabilityStatus::NotSupported
            },
            note: if availability.supported {
                "The watch advertises the gate this area needs.".to_owned()
            } else {
                "The watch does not advertise this area's gate.".to_owned()
            },
        });
    }
    for (name, label, bit) in [
        ("ecg", "ECG", 106u16),
        ("temperature", "Skin temperature", 29),
        ("hrv", "Heart-rate variability", 235),
        ("emotion", "Emotion", 206),
        ("sleepApnea", "Sleep apnea", 107),
        ("arrhythmia", "Arrhythmia", 113),
        ("dualSocket", "Dual RFCOMM channel", 56),
        // The two bits that gate the files area's sleep reads. They used to live in the Device
        // screen's separate "Expanded capabilities" panel; the rows are the same facts.
        ("dictSleepSync", "Dictionary sleep sync", 143),
        ("bedTime", "Bed-time support", 199),
    ] {
        let set = doc
            .expanded_capabilities
            .get(name)
            .copied()
            .unwrap_or(false);
        rows.push(CapabilityRow {
            id: format!("expanded-{name}"),
            label: label.to_owned(),
            gate: format!("expanded bit {bit}"),
            status: if set {
                CapabilityStatus::NotVerified
            } else {
                CapabilityStatus::NotSupported
            },
            note: if set {
                "Advertised, but no read of this feature has returned data.".to_owned()
            } else {
                "The watch leaves this bit clear.".to_owned()
            },
        });
    }
    rows.sort_by(|left, right| left.id.cmp(&right.id));
    let services = doc
        .services
        .into_iter()
        .map(|service| ServiceInfo {
            id: service.id,
            name: service.name,
            commands: u32::try_from(service.commands.len()).unwrap_or(u32::MAX),
        })
        .collect();
    let expanded_bits = [
        ("sleep apnea", 107u16),
        ("dictionary sleep sync", 143),
        ("bed-time support", 199),
        ("emotion", 206),
        ("HRV", 235),
        ("skin temperature", 29),
        ("ECG", 106),
        ("dual RFCOMM channel", 56),
    ]
    .into_iter()
    .map(|(name, bit)| ExpandedBit {
        bit,
        name: name.to_owned(),
        set: expanded_bit_set(&doc.expanded_capabilities, bit),
    })
    .collect();
    Ok(CapabilityReport {
        rows,
        services,
        expanded_bits,
        read_at: time::now_iso(),
    })
}

fn expanded_bit_set(expanded: &BTreeMap<String, bool>, bit: u16) -> bool {
    let key = match bit {
        29 => "temperature",
        56 => "dualSocket",
        106 => "ecg",
        107 => "sleepApnea",
        143 => "dictSleepSync",
        199 => "bedTime",
        206 => "emotion",
        235 => "hrv",
        _ => return false,
    };
    expanded.get(key).copied().unwrap_or(false)
}

/* -------------------------------------------------------------------- misc */

/// The stored sync history, newest first.
#[must_use]
pub fn sync_log(cache: &AreaCache, limit: usize) -> Vec<SyncRun> {
    let mut runs = cache.sync_log();
    if limit > 0 {
        runs.truncate(limit);
    }
    runs
}

/// The last finished run of every area, in `Area::ALL` order.
///
/// Comes from the store's `sync_runs` table rather than the per-device log, so an area that was
/// read long before the last twenty runs still reports its outcome. The sleep and workouts empty
/// states use it to say whether the area was ever synced.
///
/// # Errors
///
/// A store error.
pub fn area_sync_status(database: &Database, device: &str) -> CommandResult<Vec<AreaSyncStatus>> {
    let mut rows = Vec::with_capacity(Area::ALL.len());
    for area in Area::ALL {
        let last = database.last_sync(device, area)?;
        // A later failed run must not erase the evidence that an earlier one read the area.
        let last_ok = database.last_ok_sync(device, area)?;
        let message = last.as_ref().and_then(|run| run.message.clone());
        rows.push(AreaSyncStatus {
            area: area.name().to_owned(),
            label: time::area_label(area.name()).to_owned(),
            finished_at: last
                .as_ref()
                .and_then(|run| run.finished_at)
                .map(time::local_iso),
            outcome: last.as_ref().map(|run| run.outcome.as_str().to_owned()),
            records: last.as_ref().and_then(|run| run.record_count),
            // The stop and the capability gate both store `skipped`; only the message tells them
            // apart, and it is the fetcher's own constant, not user prose.
            not_read: message.as_deref() == Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP),
            message,
            last_ok_at: last_ok
                .as_ref()
                .and_then(|run| run.finished_at)
                .map(time::local_iso),
        });
    }
    Ok(rows)
}

/// The durable read status of the sleep and stress sources, in screen order.
///
/// A source with no row is `notSynced` and keeps null timestamps; the three rows are always
/// returned, so the screens do not have to invent a missing state. Status never changes what a
/// sync may skip: that is `source_coverage`, read by `sync::incremental_plan`.
///
/// # Errors
///
/// A store error.
pub fn source_statuses(database: &Database, device: &str) -> CommandResult<Vec<SourceStatus>> {
    const SOURCES: [(&str, &str); 3] = [
        (SOURCE_SLEEP_BASIC, "Basic sleep"),
        (SOURCE_FILES_SLEEP, "Detailed sleep"),
        (SOURCE_STRESS, "Stress"),
    ];
    let mut rows = Vec::with_capacity(SOURCES.len());
    for (source, label) in SOURCES {
        let stored = database.source_status(device, source)?;
        let state = stored
            .as_ref()
            .map_or(SourceState::NotSynced, |status| match status.state {
                StoreSourceState::Ok => SourceState::Ok,
                StoreSourceState::Empty => SourceState::Empty,
                StoreSourceState::Stale => SourceState::Stale,
                StoreSourceState::Unsupported => SourceState::Unsupported,
                StoreSourceState::Unrecognized => SourceState::Unrecognized,
                StoreSourceState::Failed => SourceState::Failed,
                StoreSourceState::NotSynced => SourceState::NotSynced,
            });
        rows.push(SourceStatus {
            source: source.to_owned(),
            label: label.to_owned(),
            state,
            detail: stored.as_ref().and_then(|status| status.detail.clone()),
            origin: stored.as_ref().and_then(|status| status.origin.clone()),
            window_since: stored
                .as_ref()
                .and_then(|status| status.window_since)
                .map(time::local_iso),
            window_until: stored
                .as_ref()
                .and_then(|status| status.window_until)
                .map(time::local_iso),
            attempted_at: stored
                .as_ref()
                .map(|status| time::local_iso(status.attempted_at)),
            last_success_at: stored
                .as_ref()
                .and_then(|status| status.last_success_at)
                .map(time::local_iso),
            last_success_origin: stored
                .as_ref()
                .and_then(|status| status.last_success_origin.clone()),
            last_success_window_since: stored
                .as_ref()
                .and_then(|status| status.last_success_window_since)
                .map(time::local_iso),
            last_success_window_until: stored
                .as_ref()
                .and_then(|status| status.last_success_window_until)
                .map(time::local_iso),
        });
    }
    Ok(rows)
}
