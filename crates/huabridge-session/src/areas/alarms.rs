//! Alarms area (`08/01`, `08/03`, `08/04`).
//!
//! The event-alarm list is only requested when `08/03` was advertised and the smart alarm only
//! when `08/04` was; the Fit 4 advertises the former and not the latter
//! (`docs/data/fit4-observed.md`). A read failure throws, exactly like the Swift reader.
//!
//! [`update_event_alarm`] is the one event-alarm write: it reads the list fresh, refuses a target
//! that changed since the caller's read, sends one full-list `08/01` that preserves every other
//! item byte for byte, and reads the list again before reporting success. There is no retry.

use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huabridge_proto::codec::alarms::{
    self, AlarmsError, AlarmsRead, EventAlarm, EventAlarmItem, REPEAT_DAILY,
};
use huabridge_proto::message::Message;

use super::{AreaError, exchange};
use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;

/// Deadline for the write reply and its readback. The watch answers at once when it accepts;
/// nothing is retried.
pub const ALARM_OPERATION_TIMEOUT: Duration = Duration::from_secs(10);

/// What an alarm update reports when the Bluetooth link never opened.
///
/// The connect sequence runs before any alarm command, so this failure changed nothing on the
/// watch. It names the Huawei Health hypothesis and says that nothing retried.
pub const UNREACHABLE_ALARM_NOTE: &str = "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then try again. Nothing was changed, and there is no automatic retry.";

/// The alarm fields a caller may change and must compare before a write.
///
/// The name is deliberately absent: this build does not rename alarms. Weekday numbers follow the
/// wire mapping in [`alarms::repeat_day_numbers`] (1 = Monday … 7 = Sunday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlarmState {
    /// Tag `04`: enabled flag.
    pub enabled: bool,
    /// Tag `05` high byte: hour, 0–23.
    pub hour: u8,
    /// Tag `05` low byte: minute, 0–59.
    pub minute: u8,
    /// Tag `06`: repeat mask, bit 0 Monday through bit 6 Sunday; `0` is once.
    pub repeat: u8,
}

/// One existing alarm to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlarmUpdateRequest {
    /// Tag `03`: the slot index read from the watch.
    pub index: u64,
    /// The state the caller saw when it built the edit. A different fresh state is a stale edit.
    pub expected: AlarmState,
    /// The time, enabled flag and repeat mask to write.
    pub update: AlarmState,
}

/// What a confirmed event-alarm update observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmUpdateOutcome {
    /// The changed alarm after the readback.
    pub alarm: EventAlarm,
    /// Every event alarm after the readback, in wire order.
    pub alarms: Vec<EventAlarm>,
    /// The watch's `0x7f` code, when it sent one.
    pub result_code: Option<u32>,
    /// Time from the fresh read to the readback.
    pub elapsed: Duration,
}

/// An event-alarm update that was refused or could not be confirmed.
#[derive(Debug, Error)]
pub enum AlarmUpdateError {
    /// The watch does not advertise the event-alarm read or write command.
    #[error("This watch does not advertise {0}, so no alarm was changed.")]
    Unsupported(String),
    /// First-version rule: only the verified Watch Fit 4 may write alarms.
    #[error(
        "Alarm editing is limited to the verified Watch Fit 4 in this version; {0} is not changed."
    )]
    ModelNotSupported(String),
    /// The slot index is not in the fresh list.
    #[error(
        "That alarm is no longer in the watch's list. Nothing was sent; read the alarms again and repeat the edit."
    )]
    TargetMissing,
    /// The same index appears more than once, so choosing one would be ambiguous.
    #[error(
        "The watch reported alarm {0} more than once. Nothing was sent; the list is not safe to rewrite."
    )]
    DuplicateIndex(u64),
    /// The watch reported duplicate fields inside the target item.
    #[error(
        "The watch's alarm {0} has duplicate fields, so it cannot be rewritten without guessing. Nothing was sent."
    )]
    AmbiguousLayout(u64),
    /// The caller's view is older than the watch's.
    #[error(
        "The alarm changed on the watch since it was read ({0}). Nothing was sent; read the alarms again and repeat the edit."
    )]
    Stale(String),
    /// The requested state equals the fresh state.
    #[error("The alarm already has those settings. Nothing was sent.")]
    NoChange,
    /// The requested time or repeat mask is outside the documented range.
    #[error("The alarm settings are invalid: {0}. Nothing was sent.")]
    Invalid(String),
    /// The channel failed before the write could be built or sent.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// A reply did not have the documented alarm layout.
    #[error(transparent)]
    Codec(#[from] AlarmsError),
    /// The watch answered `08/01` with a non-success `0x7f` code.
    #[error(
        "The watch refused the alarm change (0x{code:08x}). Nothing else was sent; read the alarms again before retrying."
    )]
    Refused {
        /// The watch's result code.
        code: u32,
    },
    /// The write was sent but the reply, the readback or the readback comparison did not confirm it.
    #[error(
        "The alarm change was sent but could not be confirmed ({detail}). The watch may or may not have applied it; read the alarms again before trying again. No automatic retry was made."
    )]
    Unconfirmed {
        /// What was missing or differed, in redacted alarm terms.
        detail: String,
    },
}

/// Reads every alarm sub-area the watch advertises.
///
/// # Errors
///
/// [`AreaError::Unsupported`] when service `0x08` is not advertised, a channel failure, or a
/// rejection of one of the two reads.
pub async fn read(session: &mut AuthenticatedSession) -> Result<AlarmsRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !capabilities.supports_service(alarms::SERVICE) {
        return Err(AreaError::Unsupported("alarm service 0x08".to_owned()));
    }
    let has_event_alarms = capabilities.supports_command(alarms::SERVICE, alarms::EVENT_ALARMS);
    let has_smart_alarm = capabilities.supports_command(alarms::SERVICE, alarms::SMART_ALARM);

    let mut result = AlarmsRead::default();
    if has_event_alarms {
        let request = alarms::event_alarms_request();
        let payload = exchange(session, request.service, request.command, &request.payload).await?;
        result.event_alarms = Some(alarms::parse_event_alarms(&payload)?);
    }
    if has_smart_alarm {
        let request = alarms::smart_alarm_request();
        let payload = exchange(session, request.service, request.command, &request.payload).await?;
        result.smart_alarm = alarms::parse_smart_alarm(&payload)?;
    }
    Ok(result)
}

/// Changes one existing event alarm on an authenticated session.
///
/// The flow is: capability and model gate, fresh `08/03` read, stale check against
/// [`AlarmUpdateRequest::expected`], one `08/01` full-list write, then another `08/03` read whose
/// target must match the requested state. Every other item is copied from the fresh read, including
/// unknown tags, so the whole-list replace does not touch it. A timeout or a readback that differs
/// is [`AlarmUpdateError::Unconfirmed`]; this function never retries.
///
/// # Errors
///
/// [`AlarmUpdateError::Unsupported`] when `08/03`/`08/01` are not advertised,
/// [`ModelNotSupported`](AlarmUpdateError::ModelNotSupported) for any profile except the verified
/// Watch Fit 4, the stale/target/layout errors before a write,
/// [`Refused`](AlarmUpdateError::Refused) for a non-success `0x7f`, and
/// [`Unconfirmed`](AlarmUpdateError::Unconfirmed) for a timeout, failed readback or a readback that
/// does not show the requested state.
pub async fn update_event_alarm(
    session: &mut AuthenticatedSession,
    request: &AlarmUpdateRequest,
) -> Result<AlarmUpdateOutcome, AlarmUpdateError> {
    update_event_alarm_with_timeout(session, request, ALARM_OPERATION_TIMEOUT).await
}

/// [`update_event_alarm`] with an explicit reply/readback deadline.
///
/// The public entry uses [`ALARM_OPERATION_TIMEOUT`]; tests use a short deadline to exercise the
/// unconfirmed path without waiting ten seconds. Neither path retries.
pub async fn update_event_alarm_with_timeout(
    session: &mut AuthenticatedSession,
    request: &AlarmUpdateRequest,
    timeout: Duration,
) -> Result<AlarmUpdateOutcome, AlarmUpdateError> {
    check_alarm_write_support(session)?;
    validate_state(&request.update)?;

    let started = Instant::now();
    let items = read_event_alarm_items(session, timeout).await?;
    let (position, current) = target_state(&items, request.index)?;
    if current != request.expected {
        return Err(AlarmUpdateError::Stale(describe_state(&current)));
    }
    if current == request.update {
        return Err(AlarmUpdateError::NoChange);
    }

    let mut updated_item = items
        .get(position)
        .cloned()
        .ok_or(AlarmUpdateError::TargetMissing)?;
    updated_item.set_enabled(request.update.enabled)?;
    updated_item.set_time(request.update.hour, request.update.minute)?;
    updated_item.set_repeat(u64::from(request.update.repeat))?;

    let mut next_items = items;
    if let Some(slot) = next_items.get_mut(position) {
        *slot = updated_item;
    }
    let message = alarms::event_alarms_set_request(&next_items);
    tracing::debug!(
        index = request.index,
        item_count = next_items.len(),
        "sending one event-alarm full-list write"
    );
    let reply = session
        .request(
            EncryptedRequest::new(message.service, message.command, &message.payload)
                .with_timeout(timeout)
                // The Fit 4 can push DataSync config requests during a write session; a push is
                // not this reply.
                .ignore_unsolicited(),
        )
        .await
        .map_err(unconfirmed_after_send)?;
    let result_code = alarms::event_alarms_result_code(&reply.payload);
    if let Some(code) = result_code
        && code != 100_000
    {
        return Err(AlarmUpdateError::Refused { code });
    }
    tracing::debug!(
        index = request.index,
        code = ?result_code,
        "the watch answered the event-alarm write; reading the list back"
    );

    let readback = read_event_alarm_items(session, timeout)
        .await
        .map_err(|error| AlarmUpdateError::Unconfirmed {
            detail: format!("the readback failed: {error}"),
        })?;
    let (readback_position, after) =
        target_state(&readback, request.index).map_err(|error| AlarmUpdateError::Unconfirmed {
            detail: format!("the readback could not find the alarm: {error}"),
        })?;
    if after != request.update {
        return Err(AlarmUpdateError::Unconfirmed {
            detail: format!(
                "the readback shows {} instead of {}",
                describe_state(&after),
                describe_state(&request.update)
            ),
        });
    }
    let alarm = readback
        .get(readback_position)
        .map(EventAlarmItem::alarm)
        .ok_or(AlarmUpdateError::TargetMissing)?;
    Ok(AlarmUpdateOutcome {
        alarm,
        alarms: readback.iter().map(EventAlarmItem::alarm).collect(),
        result_code,
        elapsed: started.elapsed(),
    })
}

/// The verified-Fit-4 and capability gate that every alarm write passes first.
fn check_alarm_write_support(session: &AuthenticatedSession) -> Result<(), AlarmUpdateError> {
    let profile = session.profile();
    if profile.id != "watch-fit-4" || !profile.support.verified() {
        return Err(AlarmUpdateError::ModelNotSupported(
            profile.display_name.clone(),
        ));
    }
    let capabilities = &session.capabilities().capabilities;
    if !capabilities.supports_service(alarms::SERVICE) {
        return Err(AlarmUpdateError::Unsupported(
            "the alarm service (0x08)".to_owned(),
        ));
    }
    if !capabilities.supports_command(alarms::SERVICE, alarms::EVENT_ALARMS) {
        return Err(AlarmUpdateError::Unsupported(
            "the event-alarm read (08/03)".to_owned(),
        ));
    }
    // 0x01 is normally the implicit presence query, so ask the raw command set: the write is a
    // separate `08/01` row and must be advertised in its own right.
    let advertises_write = capabilities
        .supported_commands_by_service
        .get(&alarms::SERVICE)
        .is_some_and(|commands| commands.contains(&alarms::EVENT_ALARMS_SET));
    if !advertises_write {
        return Err(AlarmUpdateError::Unsupported(
            "the event-alarm write (08/01)".to_owned(),
        ));
    }
    Ok(())
}

/// Reads the raw event-alarm items over the encrypted channel, skipping unsolicited pushes.
async fn read_event_alarm_items(
    session: &mut AuthenticatedSession,
    timeout: Duration,
) -> Result<Vec<EventAlarmItem>, AlarmUpdateError> {
    let request = alarms::event_alarms_request();
    let payload = request_payload(session, &request, timeout).await?;
    Ok(alarms::parse_event_alarm_items(&payload)?)
}

/// Sends one read and returns its decrypted payload.
async fn request_payload(
    session: &mut AuthenticatedSession,
    message: &Message,
    timeout: Duration,
) -> Result<Vec<u8>, AlarmUpdateError> {
    let reply = session
        .request(
            EncryptedRequest::new(message.service, message.command, &message.payload)
                .with_timeout(timeout)
                .ignore_unsolicited(),
        )
        .await?;
    Ok(reply.payload)
}

/// Finds the one item with `index` and returns its position and complete state.
fn target_state(
    items: &[EventAlarmItem],
    index: u64,
) -> Result<(usize, AlarmState), AlarmUpdateError> {
    let matches: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.index() == Some(index))
        .map(|(position, _)| position)
        .collect();
    let position = match matches.as_slice() {
        [] => return Err(AlarmUpdateError::TargetMissing),
        [position] => *position,
        _ => return Err(AlarmUpdateError::DuplicateIndex(index)),
    };
    let item = items.get(position).ok_or(AlarmUpdateError::TargetMissing)?;
    if item.field_count(0x03) != 1 {
        return Err(AlarmUpdateError::AmbiguousLayout(index));
    }
    let alarm = item.alarm();
    let state = AlarmState {
        enabled: alarm.enabled.unwrap_or(false),
        hour: u8::try_from(alarm.hour.ok_or(AlarmUpdateError::AmbiguousLayout(index))?)
            .map_err(|_| AlarmUpdateError::AmbiguousLayout(index))?,
        minute: u8::try_from(
            alarm
                .minute
                .ok_or(AlarmUpdateError::AmbiguousLayout(index))?,
        )
        .map_err(|_| AlarmUpdateError::AmbiguousLayout(index))?,
        repeat: u8::try_from(alarm.repeat.unwrap_or(0))
            .map_err(|_| AlarmUpdateError::AmbiguousLayout(index))?,
    };
    if state.hour > 23 || state.minute > 59 || u64::from(state.repeat) > REPEAT_DAILY {
        return Err(AlarmUpdateError::AmbiguousLayout(index));
    }
    Ok((position, state))
}

/// Validates the caller's requested state before any read.
fn validate_state(state: &AlarmState) -> Result<(), AlarmUpdateError> {
    if state.hour > 23 {
        return Err(AlarmUpdateError::Invalid(format!(
            "hour {} is outside 0–23",
            state.hour
        )));
    }
    if state.minute > 59 {
        return Err(AlarmUpdateError::Invalid(format!(
            "minute {} is outside 0–59",
            state.minute
        )));
    }
    if u64::from(state.repeat) > REPEAT_DAILY {
        return Err(AlarmUpdateError::Invalid(format!(
            "repeat mask 0x{:02x} uses a bit outside Monday–Sunday",
            state.repeat
        )));
    }
    Ok(())
}

/// A short, non-secret description of one alarm state for stale and readback messages.
fn describe_state(state: &AlarmState) -> String {
    format!(
        "{:02}:{:02}, {}, repeat 0x{:02x}",
        state.hour,
        state.minute,
        if state.enabled { "on" } else { "off" },
        state.repeat
    )
}

/// Maps a failed write request to the unconfirmed path while the command may have been sent.
fn unconfirmed_after_send(error: ChannelError) -> AlarmUpdateError {
    AlarmUpdateError::Unconfirmed {
        detail: format!("the write reply was not received: {error}"),
    }
}
