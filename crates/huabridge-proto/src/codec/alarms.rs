//! Event and smart alarms (`08/03`, `08/04`). Lane C4.
//!
//! Read-only port of `HuaweiAlarmReader`
//! (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`); spec:
//! `devices/huawei/packets/Alarms.java` (`EventAlarmsList`, `SmartAlarmList`) and
//! `docs/data/other.md`. Write requests (`08/01`, `08/02`) and alarm changes stay out of scope.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::Tlv;

/// Service id of the alarms family.
pub const SERVICE: u8 = 0x08;

/// Command id of the event-alarm list.
pub const EVENT_ALARMS: u8 = 0x03;

/// Command id of the smart-alarm entry.
pub const SMART_ALARM: u8 = 0x04;

/// The `0x7f` result code that means "OK" (`Alarms.java` has no constant; `0x000186A0`).
const SUCCESS: u64 = 100_000;

/// One event alarm from an `08/03` reply.
///
/// Port of `HuaweiAlarmReader.eventAlarms` (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`);
/// spec: `devices/huawei/packets/Alarms.java` (`EventAlarm`). A key is omitted from JSON when the
/// watch did not send the tag, matching the Swift dictionary that only sets present keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventAlarm {
    /// Tag `03`: alarm slot index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u64>,
    /// Tag `04`: enabled flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// High byte of tag `05`: start hour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hour: Option<u64>,
    /// Low byte of tag `05`: start minute.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minute: Option<u64>,
    /// Tag `06`: repeat bitmask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u64>,
    /// Tag `07`: display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The smart alarm from an `08/04` reply.
///
/// Port of `HuaweiAlarmReader.smartAlarm` (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`);
/// spec: `devices/huawei/packets/Alarms.java` (`SmartAlarm`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartAlarm {
    /// Tag `04`: enabled flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// High byte of tag `05`: start hour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hour: Option<u64>,
    /// Low byte of tag `05`: start minute.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minute: Option<u64>,
    /// Tag `06`: repeat bitmask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u64>,
    /// Tag `07`: how many minutes before the start the smart alarm may ring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ahead_minutes: Option<u64>,
}

/// Combined output of the alarms area.
///
/// Port of the dictionary built by `HuaweiAlarmReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`). A sub-read the watch does not
/// advertise leaves its key out, exactly like the Swift dictionary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlarmsRead {
    /// `eventAlarms`: present when `08/03` is supported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_alarms: Option<Vec<EventAlarm>>,
    /// `smartAlarm`: present when `08/04` returned an entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smart_alarm: Option<SmartAlarm>,
}

/// Everything that can go wrong while reading alarms.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AlarmsError {
    /// The watch does not advertise the service or command.
    #[error("This watch does not advertise {0}.")]
    Unsupported(String),
    /// The reply is not the expected TLV shape.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The reply carried a `0x7f` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError { code: u32, request: String },
    /// The reply is not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
}

impl AlarmsError {
    /// Stable fixture kind, matching `FixtureErrorKind.name` in the Swift exporter.
    #[must_use]
    pub fn kind(&self) -> String {
        match self {
            Self::Unsupported(_) => "unsupported".to_owned(),
            Self::Malformed(_) | Self::Protocol(_) => "malformed".to_owned(),
            Self::WatchError { code, .. } => format!("watchError({code})"),
        }
    }

    /// The Swift `localizedDescription` text for this error.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Builds the event-alarm list request, an empty `01` tag.
///
/// Port of `EventAlarmsList.Request` (`devices/huawei/packets/Alarms.java`) as used by
/// `HuaweiAlarmReader.eventAlarms`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`).
#[must_use]
pub fn event_alarms_request() -> Message {
    Message::new(SERVICE, EVENT_ALARMS, Tlv::encode_empty_tags(&[0x01]))
}

/// Builds the smart-alarm request, an empty `01` tag.
///
/// Port of `SmartAlarmList.Request` (`devices/huawei/packets/Alarms.java`) as used by
/// `HuaweiAlarmReader.smartAlarm`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`).
#[must_use]
pub fn smart_alarm_request() -> Message {
    Message::new(SERVICE, SMART_ALARM, Tlv::encode_empty_tags(&[0x01]))
}

/// Parses an `08/03` reply into its list of event alarms, in wire order.
///
/// Port of `HuaweiAlarmReader.eventAlarms`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`); spec:
/// `devices/huawei/packets/Alarms.java` (`EventAlarmsList.Response`).
pub fn parse_event_alarms(payload: &[u8]) -> Result<Vec<EventAlarm>, AlarmsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "08/03")?;

    let mut alarms = Vec::new();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x82)? {
            let mut alarm = EventAlarm::default();
            if let Some(value) = item.first(0x03) {
                alarm.index = value_u64(value);
            }
            if let Some(value) = item.first(0x04) {
                alarm.enabled = value_bool(value);
            }
            if let Some(time) = item.first(0x05).and_then(value_u64) {
                alarm.hour = Some((time >> 8) & 0xff);
                alarm.minute = Some(time & 0xff);
            }
            if let Some(value) = item.first(0x06) {
                alarm.repeat = value_u64(value);
            }
            if let Some(value) = item.first(0x07) {
                alarm.name = value_string(value);
            }
            alarms.push(alarm);
        }
    }
    Ok(alarms)
}

/// Parses an `08/04` reply, returning `None` when the watch sent no `81 { 82 { … } }` entry.
///
/// Port of `HuaweiAlarmReader.smartAlarm`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`); spec:
/// `devices/huawei/packets/Alarms.java` (`SmartAlarmList.Response`, which also allows a null
/// smart alarm).
pub fn parse_smart_alarm(payload: &[u8]) -> Result<Option<SmartAlarm>, AlarmsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "08/04")?;

    let Some(container) = nested(&tlv, 0x81)?.into_iter().next() else {
        return Ok(None);
    };
    let Some(item) = nested(&container, 0x82)?.into_iter().next() else {
        return Ok(None);
    };

    let mut alarm = SmartAlarm::default();
    if let Some(value) = item.first(0x04) {
        alarm.enabled = value_bool(value);
    }
    if let Some(time) = item.first(0x05).and_then(value_u64) {
        alarm.hour = Some((time >> 8) & 0xff);
        alarm.minute = Some(time & 0xff);
    }
    if let Some(value) = item.first(0x06) {
        alarm.repeat = value_u64(value);
    }
    if let Some(value) = item.first(0x07) {
        alarm.ahead_minutes = value_u64(value);
    }
    Ok(Some(alarm))
}

/// Reads both alarm sub-areas that the watch advertises.
///
/// Port of `HuaweiAlarmReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`). `supports(service, command)` is
/// called exactly like `HuaweiCapabilities.supports(_:in:)`, including the `command == 0x01`
/// form that only asks about the service. `request` sends one message and returns the decrypted
/// reply payload; framing and encryption stay in the caller.
pub fn read<F>(supports: impl Fn(u8, u8) -> bool, mut request: F) -> Result<AlarmsRead, AlarmsError>
where
    F: FnMut(&Message) -> Result<Vec<u8>, AlarmsError>,
{
    if !supports(SERVICE, 0x01) {
        return Err(AlarmsError::Unsupported("alarm service 0x08".to_owned()));
    }

    let mut result = AlarmsRead::default();
    if supports(SERVICE, EVENT_ALARMS) {
        let payload = request(&event_alarms_request())?;
        result.event_alarms = Some(parse_event_alarms(&payload)?);
    }
    if supports(SERVICE, SMART_ALARM) {
        let payload = request(&smart_alarm_request())?;
        result.smart_alarm = parse_smart_alarm(&payload)?;
    }
    Ok(result)
}

/// Value of `0x7f`, rejecting anything but the documented success code.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`); spec:
/// `devices/huawei/packets/Alarms.java` (no explicit check, `0x000186A0` is success everywhere).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), AlarmsError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = value_u64(raw) else {
        return Ok(());
    };
    if code == SUCCESS {
        Ok(())
    } else {
        Err(AlarmsError::WatchError {
            code: u32::try_from(code).unwrap_or(u32::MAX),
            request: request.to_owned(),
        })
    }
}

/// Parses every `tag` value as its own TLV.
///
/// Port of `HuaweiDataEncoding.nested`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, AlarmsError> {
    tlv.all(tag)
        .map(Tlv::parse)
        .collect::<Result<Vec<_>, ProtoError>>()
        .map_err(AlarmsError::from)
}

/// Big-endian unsigned integer, or `None` when empty or longer than eight bytes.
///
/// Port of `HuaweiDataEncoding.int`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_u64(value: &[u8]) -> Option<u64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u64, |number, byte| (number << 8) | u64::from(*byte)),
    )
}

/// Boolean form of an integer tag.
///
/// Port of `HuaweiDataEncoding.bool`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_bool(value: &[u8]) -> Option<bool> {
    value_u64(value).map(|number| number != 0)
}

/// UTF-8 string, or `None` when the bytes are not valid UTF-8.
///
/// Port of `HuaweiDataEncoding.string`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_string(value: &[u8]) -> Option<String> {
    std::str::from_utf8(value).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tlv::TlvField;

    fn reply(fields: &[TlvField]) -> Vec<u8> {
        Tlv::encode(fields)
    }

    #[test]
    fn requests_match_the_gadgetbridge_empty_tag_layout() {
        // Alarms.java EventAlarmsList.Request / SmartAlarmList.Request: a single empty 0x01.
        let request = event_alarms_request();
        assert_eq!(request.service, 0x08);
        assert_eq!(request.command, 0x03);
        assert_eq!(request.payload, vec![0x01, 0x00]);

        let request = smart_alarm_request();
        assert_eq!(request.service, 0x08);
        assert_eq!(request.command, 0x04);
        assert_eq!(request.payload, vec![0x01, 0x00]);
    }

    #[test]
    fn event_alarms_keep_wire_order_and_only_present_keys() {
        let payload = reply(&[TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(
                    0x82,
                    Tlv::encode(&[
                        TlvField::new(0x03, vec![0x00]),
                        TlvField::new(0x05, vec![0x07, 0x1e]),
                        TlvField::new(0x07, b"Wake".to_vec()),
                    ]),
                ),
                TlvField::new(
                    0x82,
                    Tlv::encode(&[
                        TlvField::new(0x03, vec![0x01]),
                        TlvField::new(0x04, vec![0x00]),
                    ]),
                ),
            ]),
        )]);
        let alarms = parse_event_alarms(&payload).expect("valid reply");
        assert_eq!(alarms.len(), 2);
        assert_eq!(alarms[0].index, Some(0));
        assert_eq!(alarms[0].enabled, None);
        assert_eq!(alarms[0].hour, Some(7));
        assert_eq!(alarms[0].minute, Some(30));
        assert_eq!(alarms[0].name.as_deref(), Some("Wake"));
        assert_eq!(alarms[1].index, Some(1));
        assert_eq!(alarms[1].enabled, Some(false));
        assert_eq!(alarms[1].hour, None);
    }

    #[test]
    fn smart_alarm_absent_container_is_none() {
        assert_eq!(
            parse_smart_alarm(&reply(&[TlvField::new(0x81, Vec::new())])).expect("valid reply"),
            None
        );
    }

    #[test]
    fn watch_error_is_reported_with_the_swift_message_and_kind() {
        let payload = reply(&[TlvField::new(0x7f, vec![0x00, 0x01, 0x86, 0xaa])]);
        let error = parse_event_alarms(&payload).expect_err("must reject");
        assert_eq!(error.kind(), "watchError(100010)");
        assert_eq!(
            error.description(),
            "The watch rejected 08/03 (0x000186aa)."
        );
    }

    #[test]
    fn success_code_is_accepted() {
        let payload = reply(&[TlvField::new(0x7f, vec![0x00, 0x01, 0x86, 0xa0])]);
        assert!(parse_event_alarms(&payload).expect("success").is_empty());
    }

    #[test]
    fn invalid_utf8_name_is_omitted() {
        let payload = reply(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x07, vec![0xff, 0xfe])]),
            )]),
        )]);
        let alarms = parse_event_alarms(&payload).expect("valid reply");
        assert_eq!(alarms[0].name, None);
    }

    #[test]
    fn read_skips_a_service_the_watch_does_not_advertise() {
        let error = read(|_, _| false, |_| Ok(Vec::new())).expect_err("must be unsupported");
        assert_eq!(error.kind(), "unsupported");
        assert_eq!(
            error.description(),
            "This watch does not advertise alarm service 0x08."
        );
    }

    #[test]
    fn read_only_asks_for_the_advertised_commands() {
        let payload = reply(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, vec![0x00])]),
            )]),
        )]);
        let result = read(
            |service, command| service == 0x08 && matches!(command, 0x01 | 0x03),
            |message| {
                assert_eq!((message.service, message.command), (0x08, 0x03));
                Ok(payload.clone())
            },
        )
        .expect("event alarms only");
        assert!(result.event_alarms.is_some());
        assert_eq!(result.smart_alarm, None);
    }
}
