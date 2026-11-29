//! Fixture and property tests for the alarms codec (`08/03`, `08/04`).

use std::collections::BTreeMap;

use huabridge_proto::Message;
use huabridge_proto::codec::alarms::{self, AlarmsError};
use huabridge_test_fixtures::{Case, Suite};
use proptest::prelude::*;
use serde_json::Value;

/// `Suite::assert_all` reports one string per failing case.
type Failure = String;

/// Builds the `service/command` response map declared by a fixture case.
fn responses(case: &Case) -> Result<BTreeMap<(u8, u8), Vec<u8>>, Failure> {
    let mut map = BTreeMap::new();
    let Some(object) = case.json_in("responses").as_object() else {
        return Ok(map);
    };
    for (key, value) in object {
        let Some((service, command)) = key.split_once('/') else {
            return Err(format!("response key {key} is not service/command"));
        };
        let text = value
            .as_str()
            .ok_or_else(|| format!("response {key} is not a hex string"))?;
        let service = service
            .parse::<u8>()
            .map_err(|error| format!("response key {key}: {error}"))?;
        let command = command
            .parse::<u8>()
            .map_err(|error| format!("response key {key}: {error}"))?;
        let payload = hex::decode(text).map_err(|error| format!("response {key}: {error}"))?;
        map.insert((service, command), payload);
    }
    Ok(map)
}

/// Answers each request from the fixture map; a missing entry is a fixture bug, not a code bug.
fn responder(
    map: &BTreeMap<(u8, u8), Vec<u8>>,
) -> impl FnMut(&Message) -> Result<Vec<u8>, AlarmsError> + '_ {
    move |message| {
        map.get(&(message.service, message.command))
            .cloned()
            .ok_or_else(|| {
                AlarmsError::Malformed(format!(
                    "fixture has no response for {:02x}/{:02x}",
                    message.service, message.command
                ))
            })
    }
}

/// The fixture lists the supported services; `read` also asks about commands, which the exporter
/// implies for the service it lists.
fn supports(case: &Case) -> Result<Vec<u64>, Failure> {
    let Some(services) = case.json_in("capabilities").as_array() else {
        return Ok(Vec::new());
    };
    services
        .iter()
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| "capabilities entry is not an integer".to_owned())
        })
        .collect()
}

fn run(case: &Case) -> Result<Value, Failure> {
    let map = responses(case)?;
    let mut request = responder(&map);
    let value = match case.name.as_str() {
        "event-alarms" => {
            let payload =
                request(&alarms::event_alarms_request()).map_err(|error| error.to_string())?;
            let alarms = alarms::parse_event_alarms(&payload).map_err(|error| error.to_string())?;
            serde_json::to_value(alarms).map_err(|error| error.to_string())?
        }
        "smart-alarm" => {
            let payload =
                request(&alarms::smart_alarm_request()).map_err(|error| error.to_string())?;
            let alarm = alarms::parse_smart_alarm(&payload).map_err(|error| error.to_string())?;
            // The Swift fixture writes `smart ?? [:]`; an absent entry is an empty object.
            match alarm {
                Some(alarm) => serde_json::to_value(alarm).map_err(|error| error.to_string())?,
                None => Value::Object(serde_json::Map::new()),
            }
        }
        "read-event-and-smart-alarms" => {
            let services = supports(case)?;
            let supports = move |service: u8, _command: u8| services.contains(&u64::from(service));
            serde_json::to_value(
                alarms::read(supports, &mut request).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?
        }
        other => return Err(format!("unhandled alarms fixture case {other}")),
    };
    Ok(value)
}

#[test]
fn alarm_fixtures_match_the_swift_readers() {
    let suite = Suite::load("data", "alarms");
    suite.assert_all(|case| {
        let actual = run(case)?;
        let expected = case.json_out("output");
        if actual == *expected {
            Ok(())
        } else {
            Err(format!("expected {expected}, got {actual}"))
        }
    });
}

proptest! {
    #[test]
    fn alarm_parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = alarms::parse_event_alarms(&bytes);
        let _ = alarms::parse_smart_alarm(&bytes);
    }
}
