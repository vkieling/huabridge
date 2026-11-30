//! Alarm editing with cache readback.

use super::*;

/// Whether alarm editing may reach a real watch.
///
/// The simulator is available immediately; live editing waits for the hardware verification
/// described in `docs/data/other.md`. There is no environment switch: flipping the session constant
/// is a deliberate code change after that run.
#[must_use]
pub(crate) fn live_alarm_edit_allowed(demo: bool) -> bool {
    demo || huabridge_session::areas::alarms::LIVE_ALARM_EDIT_VERIFIED
}

/// Converts the screen's alarm fields to the session's wire values.
pub(crate) fn session_alarm_state(
    settings: &AlarmSettings,
) -> CommandResult<huabridge_session::areas::alarms::AlarmState> {
    let hour = u8::try_from(settings.hour)
        .map_err(|_| CommandError::Alarm(format!("Hour {} is outside 0–23.", settings.hour)))?;
    let minute = u8::try_from(settings.minute)
        .map_err(|_| CommandError::Alarm(format!("Minute {} is outside 0–59.", settings.minute)))?;
    let mut days = Vec::with_capacity(settings.repeat_days.len());
    for day in &settings.repeat_days {
        days.push(u8::try_from(*day).map_err(|_| {
            CommandError::Alarm(format!(
                "Weekday {day} is outside 1 (Monday) to 7 (Sunday)."
            ))
        })?);
    }
    let repeat = huabridge_proto::codec::alarms::repeat_mask(&days)
        .map_err(|error| CommandError::Alarm(error.to_string()))?;
    let repeat = u8::try_from(repeat)
        .map_err(|_| CommandError::Alarm("The repeat mask is too wide for one byte.".to_owned()))?;
    Ok(huabridge_session::areas::alarms::AlarmState {
        enabled: settings.enabled,
        hour,
        minute,
        repeat,
    })
}

/// The state of one cached alarm, for the pre-connection consistency check.
pub(crate) fn cached_alarm_state(
    alarm: &crate::dto::AlarmInfo,
) -> CommandResult<huabridge_session::areas::alarms::AlarmState> {
    let mut days = Vec::with_capacity(alarm.repeat_days.len());
    for day in &alarm.repeat_days {
        days.push(u8::try_from(*day).map_err(|_| {
            CommandError::Alarm(format!(
                "The saved alarm has weekday {day}, outside 1 (Monday) to 7 (Sunday)."
            ))
        })?);
    }
    let repeat = huabridge_proto::codec::alarms::repeat_mask(&days)
        .map_err(|error| CommandError::Alarm(error.to_string()))?;
    Ok(huabridge_session::areas::alarms::AlarmState {
        enabled: alarm.enabled,
        hour: u8::try_from(alarm.hour)
            .map_err(|_| CommandError::Alarm("The saved alarm hour is outside 0–23.".to_owned()))?,
        minute: u8::try_from(alarm.minute).map_err(|_| {
            CommandError::Alarm("The saved alarm minute is outside 0–59.".to_owned())
        })?,
        repeat: u8::try_from(repeat).map_err(|_| {
            CommandError::Alarm("The saved alarm repeat mask is too wide.".to_owned())
        })?,
    })
}

/// Writes the fresh readback list to the alarms cache, keeping the untouched smart alarm.
pub(crate) fn write_alarm_cache(
    cache: &crate::cache::AreaCache,
    outcome: &huabridge_session::areas::alarms::AlarmUpdateOutcome,
) -> CommandResult<()> {
    let smart_alarm = match cache.read("alarms") {
        Ok(Some(value)) => {
            serde_json::from_value::<huabridge_proto::codec::alarms::AlarmsRead>(value)
                .map_err(|error| CommandError::Cache {
                    area: "alarms".to_owned(),
                    detail: error.to_string(),
                })?
                .smart_alarm
        }
        Ok(None) => None,
        Err(error) => {
            return Err(CommandError::Cache {
                area: "alarms".to_owned(),
                detail: error.to_string(),
            });
        }
    };
    let document = huabridge_proto::codec::alarms::AlarmsRead {
        event_alarms: Some(outcome.alarms.clone()),
        smart_alarm,
    };
    cache
        .write("alarms", &document)
        .map_err(|error| CommandError::Cache {
            area: "alarms".to_owned(),
            detail: error.to_string(),
        })
}

/// Changes one existing event alarm on the watch, or on the simulator in demo mode.
///
/// A real watch needs `confirmed` from the screen's confirmation dialog. The command checks the
/// saved list against `expected` before anything opens, then one `Intent::AlarmManage` session
/// reads the list fresh, refuses a stale target, sends one full-list `08/01` and reads the list
/// back. Only a matching readback reports success and writes the alarms cache. A timeout or a
/// differing readback is returned as an unconfirmed command error; nothing retries.
///
/// # Errors
///
/// [`CommandError::AlarmConfirmationRequired`] for an unconfirmed live change, the operation slot
/// errors ([`CommandError::AlarmAlreadyRunning`] among them), [`CommandError::UnknownDevice`] when
/// no watch is selected, and [`CommandError::Alarm`] for a stale or invalid target, an unsupported
/// model or capability, a watch refusal, or an unconfirmed change.
#[tauri::command]
#[specta::specta]
pub(crate) async fn update_alarm(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    index: u32,
    expected: AlarmSettings,
    updated: AlarmSettings,
    confirmed: bool,
) -> CommandResult<AlarmManageResult> {
    let demo = state.is_demo();
    if !live_alarm_edit_allowed(demo) {
        return Err(CommandError::Alarm(
            huabridge_session::areas::alarms::LIVE_ALARM_EDIT_PENDING_NOTE.to_owned(),
        ));
    }
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::AlarmConfirmationRequired);
    }
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    let cache = state.cache(&address)?;
    let saved = crate::queries::alarms(&cache)?;
    let target = saved
        .iter()
        .find(|alarm| alarm.index == index)
        .ok_or_else(|| {
            CommandError::Alarm(
                "That alarm is not in the saved list. Read the watch again before editing."
                    .to_owned(),
            )
        })?;
    let expected_state = session_alarm_state(&expected)?;
    if cached_alarm_state(target)? != expected_state {
        return Err(CommandError::Alarm(
            "The alarm differs from the saved read; read the watch again before editing."
                .to_owned(),
        ));
    }
    let update_state = session_alarm_state(&updated)?;
    if update_state == expected_state {
        return Err(CommandError::Alarm(
            "The alarm already has those settings. Nothing was sent.".to_owned(),
        ));
    }
    let profile_name = state.profile_name_for(&address);
    let setup = state.session_setup(&address, &profile_name)?;
    if setup.profile.id != "watch-fit-4" || !setup.profile.support.verified() {
        return Err(CommandError::Alarm(format!(
            "Alarm editing is limited to the verified Watch Fit 4 in this version; {} is not changed.",
            setup.profile.display_name
        )));
    }
    let _operation = shared(&state).begin_alarm_manage()?;
    let trace = TraceEmitter::new(shared(&state), Arc::new(AppObserver { app: app.clone() }));
    trace.event("alarm", "update session requested");
    let mut opener = WatchOpener::new(setup);
    let mut session = match opener.open_alarm_manage().await {
        Ok(session) => session,
        Err(error) => {
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            trace.event("alarm", "the update session could not be opened");
            return Err(if error.is_unreachable() {
                CommandError::Alarm(
                    huabridge_session::areas::alarms::UNREACHABLE_ALARM_NOTE.to_owned(),
                )
            } else {
                error.into()
            });
        }
    };
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Alarms.name(), &line.event);
    }
    let request = huabridge_session::areas::alarms::AlarmUpdateRequest {
        index: u64::from(index),
        expected: expected_state,
        expected_name: (!target.name.trim().is_empty()).then(|| target.name.clone()),
        update: update_state,
    };
    let result = huabridge_session::areas::alarms::update_event_alarm(&mut session, &request).await;
    session.close().await;
    if result.is_err() {
        trace.event("alarm", "update failed");
        if opener.take_credential_rejected() {
            state.mark_credential_rejected(&address);
        }
    }
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Alarms.name(), &line.event);
    }
    let outcome = result.map_err(|error| CommandError::Alarm(error.to_string()))?;
    state.mark_credential_accepted(&address);
    write_alarm_cache(&cache, &outcome)?;
    let alarms = crate::queries::alarms(&cache)?;
    let alarm = alarms
        .iter()
        .find(|alarm| alarm.index == index)
        .cloned()
        .ok_or_else(|| {
            CommandError::Alarm(
                "The readback did not include the changed alarm; read the watch again.".to_owned(),
            )
        })?;
    trace.event(
        "alarm",
        format!(
            "update complete: {} stored alarm(s) in {} ms",
            alarms.len(),
            u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX)
        ),
    );
    Ok(AlarmManageResult {
        alarm,
        alarms,
        elapsed_ms: u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX),
    })
}

/* --------------------------------------------------------------- diagnostics */
