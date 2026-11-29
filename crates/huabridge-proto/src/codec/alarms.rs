//! Event and smart alarms (`08/01`–`08/04`).
//!
//! Reads are `08/03` (event alarms) and `08/04` (smart alarm). The event-alarm write is `08/01`;
//! it replaces the whole event-alarm list, so [`EventAlarmItem`] keeps each item's original TLV
//! fields for callers that only change one alarm. Smart-alarm writes (`08/02`) stay out of scope.
//! The layouts and the source evidence are in `docs/data/other.md`.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the alarms family.
pub const SERVICE: u8 = 0x08;

/// Command id of the event-alarm list write (full-list replace).
pub const EVENT_ALARMS_SET: u8 = 0x01;

/// Command id of the event-alarm list.
pub const EVENT_ALARMS: u8 = 0x03;

/// Command id of the smart-alarm entry.
pub const SMART_ALARM: u8 = 0x04;

/// Repeat mask for every weekday.
///
/// The wire value is the reference client's repetition mask unchanged: bit 0 is Monday, bit 6 is
/// Sunday (`Alarm.ALARM_MON` = 1 … `Alarm.ALARM_SUN` = 64 in Gadgetbridge's `Alarm`; the Huawei
/// `EventAlarm.repeat` byte is passed through without a conversion in `GetEventAlarmList` and
/// `AlarmsRequest.addEventAlarm`). Zero means once; bit 7 is unused.
pub const REPEAT_DAILY: u64 = 0x7f;

/// Weekday numbers, 1 = Monday … 7 = Sunday, for a repeat mask.
#[must_use]
pub fn repeat_day_numbers(mask: u64) -> Vec<u8> {
    (0..7)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| bit + 1)
        .collect()
}

/// Builds the repeat mask from weekday numbers, 1 = Monday … 7 = Sunday.
///
/// Returns [`AlarmsError::Malformed`] for a day outside `1..=7` or a repeated day.
pub fn repeat_mask(days: &[u8]) -> Result<u64, AlarmsError> {
    let mut mask = 0_u64;
    for &day in days {
        if !(1..=7).contains(&day) {
            return Err(AlarmsError::Malformed(format!(
                "weekday {day} is outside 1 (Monday) to 7 (Sunday)"
            )));
        }
        let bit = 1_u64 << (day - 1);
        if mask & bit != 0 {
            return Err(AlarmsError::Malformed(format!(
                "weekday {day} was listed twice"
            )));
        }
        mask |= bit;
    }
    Ok(mask)
}

/// The `0x7f` result code that means "OK" (`0x000186A0`).
const SUCCESS: u64 = 100_000;

/// One event alarm from an `08/03` reply.
///
/// A key is omitted from JSON when the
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

/// One event-alarm item with its original ordered TLV fields.
///
/// A full-list `08/01` write re-encodes every item. This wrapper lets a caller change one alarm and
/// carry every other item, and the changed item's unknown fields and field order, through
/// unchanged. The reference client builds each item from tags `03`–`07`
/// (`Alarms.EventAlarm.asTlv`); this wrapper is deliberately more conservative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAlarmItem {
    fields: Tlv,
}

impl EventAlarmItem {
    /// Wraps one already-parsed item.
    #[must_use]
    pub fn new(fields: Tlv) -> Self {
        Self { fields }
    }

    /// The item's ordered fields.
    #[must_use]
    pub fn fields(&self) -> &[TlvField] {
        self.fields.fields()
    }

    /// Tag `03`: the alarm slot index.
    #[must_use]
    pub fn index(&self) -> Option<u64> {
        self.fields.first(0x03).and_then(value_u64)
    }

    /// How many fields carry `tag`; more than one is ambiguous for an edited or identifying tag.
    #[must_use]
    pub fn field_count(&self, tag: u8) -> usize {
        self.fields
            .fields()
            .iter()
            .filter(|field| field.tag == tag)
            .count()
    }

    /// The parsed view of this item, with only the tags the watch sent.
    #[must_use]
    pub fn alarm(&self) -> EventAlarm {
        decode_event_alarm(&self.fields)
    }

    /// Replaces tag `04` (enabled). Keeps unknown fields and field order.
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), AlarmsError> {
        self.set_field(0x04, vec![u8::from(enabled)])
    }

    /// Replaces tag `05` with `hour << 8 | minute`. Keeps unknown fields and field order.
    pub fn set_time(&mut self, hour: u8, minute: u8) -> Result<(), AlarmsError> {
        if hour > 23 {
            return Err(AlarmsError::Malformed(format!(
                "hour {hour} is outside 0–23"
            )));
        }
        if minute > 59 {
            return Err(AlarmsError::Malformed(format!(
                "minute {minute} is outside 0–59"
            )));
        }
        self.set_field(0x05, vec![hour, minute])
    }

    /// Replaces tag `06` (repeat mask). Keeps unknown fields and field order.
    pub fn set_repeat(&mut self, repeat: u64) -> Result<(), AlarmsError> {
        if repeat > REPEAT_DAILY {
            return Err(AlarmsError::Malformed(format!(
                "repeat mask 0x{repeat:02x} uses a bit outside Monday–Sunday"
            )));
        }
        self.set_field(0x06, vec![u8::try_from(repeat).unwrap_or(0)])
    }

    /// The item's encoded TLV body.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        Tlv::encode(self.fields.fields())
    }

    /// Replaces one field, or inserts it in tag order when the watch omitted it.
    ///
    /// A repeated tag is refused: choosing which copy to edit would change an item the caller does
    /// not understand.
    fn set_field(&mut self, tag: u8, value: Vec<u8>) -> Result<(), AlarmsError> {
        let positions: Vec<usize> = self
            .fields
            .fields()
            .iter()
            .enumerate()
            .filter(|(_, field)| field.tag == tag)
            .map(|(index, _)| index)
            .collect();
        let mut fields = self.fields.fields().to_vec();
        match positions.as_slice() {
            [] => {
                let insert = fields
                    .iter()
                    .position(|field| field.tag > tag)
                    .unwrap_or(fields.len());
                fields.insert(insert, TlvField::new(tag, value));
            }
            [position] => {
                fields[*position] = TlvField::new(tag, value);
            }
            _ => {
                return Err(AlarmsError::Malformed(format!(
                    "event alarm repeats tag 0x{tag:02x}; it was not changed"
                )));
            }
        }
        self.fields = Tlv::from_fields(fields);
        Ok(())
    }
}

/// Combined output of the alarms area.
///
/// A sub-read the watch does not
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
#[must_use]
pub fn event_alarms_request() -> Message {
    Message::new(SERVICE, EVENT_ALARMS, Tlv::encode_empty_tags(&[0x01]))
}

/// Builds the smart-alarm request, an empty `01` tag.
///
#[must_use]
pub fn smart_alarm_request() -> Message {
    Message::new(SERVICE, SMART_ALARM, Tlv::encode_empty_tags(&[0x01]))
}

/// Builds a full-list event-alarm write (`08/01`).
///
/// The layout is `81 { 82 { 03, 04, 05, 06, 07 } … }` (`Alarms.EventAlarmsRequest` in the
/// reference client). An empty list sends the reference client's `82 { 03 = 1 }` placeholder,
/// which disables every alarm; this build never constructs an empty list because it does not
/// create or delete alarms.
#[must_use]
pub fn event_alarms_set_request(items: &[EventAlarmItem]) -> Message {
    let mut containers: Vec<TlvField> = items
        .iter()
        .map(|item| TlvField::new(0x82, item.encode()))
        .collect();
    if containers.is_empty() {
        containers.push(TlvField::new(
            0x82,
            Tlv::encode(&[TlvField::new(0x03, vec![0x01])]),
        ));
    }
    let payload = Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&containers))]);
    Message::new(SERVICE, EVENT_ALARMS_SET, payload)
}

/// Parses an `08/03` reply into its list of event alarms, in wire order.
///
pub fn parse_event_alarms(payload: &[u8]) -> Result<Vec<EventAlarm>, AlarmsError> {
    Ok(parse_event_alarm_items(payload)?
        .iter()
        .map(EventAlarmItem::alarm)
        .collect())
}

/// Parses an `08/03` reply into ordered event-alarm items that keep every field.
///
/// This is the write-safe reader: [`parse_event_alarms`] drops unknown tags, while this keeps the
/// original item TLV so a one-alarm update can re-encode all other items exactly. A top-level tag
/// other than `81` or `7f` is refused because the write has no place to carry it, and silently
/// dropping it could change the watch's list.
pub fn parse_event_alarm_items(payload: &[u8]) -> Result<Vec<EventAlarmItem>, AlarmsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "08/03")?;

    for field in tlv.fields() {
        if !matches!(field.tag, 0x81 | 0x7f) {
            return Err(AlarmsError::Malformed(format!(
                "08/03 carried unsupported top-level tag 0x{:02x}",
                field.tag
            )));
        }
    }

    let mut items = Vec::new();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x82)? {
            items.push(EventAlarmItem::new(item));
        }
    }
    Ok(items)
}

/// The `0x7f` result code of an `08/01` reply, when the reply is TLV and carries one.
///
/// The reference client logs the alarm reply and decides by reading the list again, so a missing
/// or unparseable code is not by itself a failure. The caller still reads the list back.
#[must_use]
pub fn event_alarms_result_code(payload: &[u8]) -> Option<u32> {
    let tlv = Tlv::parse(payload).ok()?;
    let code = value_u64(tlv.first(0x7f)?)?;
    u32::try_from(code).ok()
}

/// The typed view of one item, keeping only the tags the watch sent.
fn decode_event_alarm(item: &Tlv) -> EventAlarm {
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
    alarm
}

/// Parses an `08/04` reply, returning `None` when the watch sent no `81 { 82 { … } }` entry.
///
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
/// `supports(service, command)` is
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
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, AlarmsError> {
    tlv.all(tag)
        .map(Tlv::parse)
        .collect::<Result<Vec<_>, ProtoError>>()
        .map_err(AlarmsError::from)
}

/// Big-endian unsigned integer, or `None` when empty or longer than eight bytes.
///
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
fn value_bool(value: &[u8]) -> Option<bool> {
    value_u64(value).map(|number| number != 0)
}

/// UTF-8 string, or `None` when the bytes are not valid UTF-8.
///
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
    fn requests_match_the_documented_empty_tag_layout() {
        // The event and smart alarm list requests: a single empty 0x01.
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
    fn repeat_mask_is_monday_bit_zero_through_sunday_bit_six() {
        assert_eq!(repeat_day_numbers(0), Vec::<u8>::new());
        assert_eq!(repeat_day_numbers(0x1f), vec![1, 2, 3, 4, 5]);
        assert_eq!(repeat_day_numbers(0x7f), vec![1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(repeat_mask(&[1, 2, 3, 4, 5]).expect("weekdays"), 0x1f);
        assert_eq!(repeat_mask(&[1, 2, 3, 4, 5, 6, 7]).expect("daily"), 0x7f);
        assert_eq!(repeat_mask(&[]).expect("once"), 0);
        assert!(repeat_mask(&[0]).is_err());
        assert!(repeat_mask(&[8]).is_err());
        assert!(repeat_mask(&[1, 1]).is_err());
    }

    #[test]
    fn item_update_keeps_unknown_fields_and_their_order() {
        let payload = reply(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[
                    TlvField::new(0x03, vec![0x02]),
                    TlvField::new(0x09, b"vendor".to_vec()),
                    TlvField::new(0x04, vec![0x00]),
                    TlvField::new(0x05, vec![0x16, 0x2d]),
                    TlvField::new(0x06, vec![0x00]),
                    TlvField::new(0x07, b"Wake".to_vec()),
                ]),
            )]),
        )]);
        let mut items = parse_event_alarm_items(&payload).expect("valid items");
        let item = items.first_mut().expect("one item");
        item.set_enabled(true).expect("enabled");
        item.set_time(7, 30).expect("time");
        item.set_repeat(0x1f).expect("repeat");
        let alarm = item.alarm();
        assert_eq!(alarm.index, Some(2));
        assert_eq!(alarm.enabled, Some(true));
        assert_eq!((alarm.hour, alarm.minute), (Some(7), Some(30)));
        assert_eq!(alarm.repeat, Some(0x1f));
        assert_eq!(alarm.name.as_deref(), Some("Wake"));
        assert_eq!(
            item.fields(),
            &[
                TlvField::new(0x03, vec![0x02]),
                TlvField::new(0x09, b"vendor".to_vec()),
                TlvField::new(0x04, vec![0x01]),
                TlvField::new(0x05, vec![0x07, 0x1e]),
                TlvField::new(0x06, vec![0x1f]),
                TlvField::new(0x07, b"Wake".to_vec()),
            ]
        );
    }

    #[test]
    fn item_update_inserts_a_tag_the_watch_omitted() {
        let mut item = EventAlarmItem::new(Tlv::from_fields([
            TlvField::new(0x03, vec![0x00]),
            TlvField::new(0x07, b"Wake".to_vec()),
        ]));
        item.set_enabled(true).expect("enabled");
        item.set_time(7, 30).expect("time");
        item.set_repeat(0).expect("repeat");
        assert_eq!(
            item.fields(),
            &[
                TlvField::new(0x03, vec![0x00]),
                TlvField::new(0x04, vec![0x01]),
                TlvField::new(0x05, vec![0x07, 0x1e]),
                TlvField::new(0x06, vec![0x00]),
                TlvField::new(0x07, b"Wake".to_vec()),
            ]
        );
    }

    #[test]
    fn item_update_refuses_a_repeated_edited_tag() {
        let mut item = EventAlarmItem::new(Tlv::from_fields([
            TlvField::new(0x03, vec![0x00]),
            TlvField::new(0x05, vec![0x07, 0x1e]),
            TlvField::new(0x05, vec![0x08, 0x1e]),
        ]));
        assert!(matches!(
            item.set_time(9, 0),
            Err(AlarmsError::Malformed(_))
        ));
    }

    #[test]
    fn write_request_reencodes_every_item_in_order() {
        let first = EventAlarmItem::new(Tlv::from_fields([
            TlvField::new(0x03, vec![0x00]),
            TlvField::new(0x04, vec![0x01]),
            TlvField::new(0x05, vec![0x07, 0x1e]),
            TlvField::new(0x06, vec![0x1f]),
        ]));
        let second = EventAlarmItem::new(Tlv::from_fields([
            TlvField::new(0x03, vec![0x01]),
            TlvField::new(0x04, vec![0x00]),
            TlvField::new(0x05, vec![0x16, 0x2d]),
            TlvField::new(0x06, vec![0x00]),
        ]));
        let request = event_alarms_set_request(&[first, second]);
        assert_eq!(request.service, 0x08);
        assert_eq!(request.command, 0x01);
        let parsed = Tlv::parse(&request.payload).expect("request TLV");
        let containers = parsed.all(0x81).collect::<Vec<_>>();
        assert_eq!(containers.len(), 1);
        let items = Tlv::parse(containers[0]).expect("81 TLV");
        assert_eq!(items.all(0x82).count(), 2);
    }

    #[test]
    fn empty_write_keeps_the_reference_clients_disable_placeholder() {
        let request = event_alarms_set_request(&[]);
        assert_eq!(
            request.payload,
            Tlv::encode(&[TlvField::new(
                0x81,
                Tlv::encode(&[TlvField::new(
                    0x82,
                    Tlv::encode(&[TlvField::new(0x03, vec![0x01])])
                )])
            )])
        );
    }

    #[test]
    fn write_reader_refuses_an_unknown_top_level_tag() {
        let payload = reply(&[TlvField::new(0x09, vec![0x01])]);
        assert!(matches!(
            parse_event_alarm_items(&payload),
            Err(AlarmsError::Malformed(_))
        ));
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
