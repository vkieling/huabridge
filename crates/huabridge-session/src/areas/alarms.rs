//! Alarms area (`08/03`, `08/04`).
//!
//! Port of `HuaweiAlarmReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`); spec:
//! `devices/huawei/packets/Alarms.java` (`EventAlarmsList`, `SmartAlarmList`) and
//! `docs/data/other.md`.
//!
//! The event-alarm list is only requested when `08/03` was advertised and the smart alarm only
//! when `08/04` was; the Fit 4 advertises the former and not the latter
//! (`docs/data/fit4-observed.md`). A read failure throws, exactly like the Swift reader.

use huabridge_proto::codec::alarms::{self, AlarmsRead};

use super::{AreaError, exchange};
use crate::connect::AuthenticatedSession;

/// Reads every alarm sub-area the watch advertises.
///
/// Port of `HuaweiAlarmReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiAlarmReader.swift`).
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
