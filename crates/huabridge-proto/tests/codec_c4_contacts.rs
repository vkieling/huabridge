//! Fixture and property tests for the contacts codec (`03/02`).

use std::collections::BTreeMap;

use huabridge_proto::Message;
use huabridge_proto::codec::contacts::{self, ContactsError};
use huabridge_test_fixtures::{Case, Suite};
use proptest::prelude::*;
use serde_json::json;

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
) -> impl FnMut(&Message) -> Result<Vec<u8>, ContactsError> + '_ {
    move |message| {
        map.get(&(message.service, message.command))
            .cloned()
            .ok_or_else(|| {
                ContactsError::Malformed(format!(
                    "fixture has no response for {:02x}/{:02x}",
                    message.service, message.command
                ))
            })
    }
}

/// The fixture lists the supported services; `read` asks about the command, which the exporter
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

fn check(case: &Case) -> Result<(), Failure> {
    let map = responses(case)?;
    let mut request = responder(&map);
    let services = supports(case)?;
    let supports = move |service: u8, _command: u8| services.contains(&u64::from(service));
    let result = contacts::read(supports, &mut request);

    match case.name.as_str() {
        "max-contact-capacity" => {
            let actual = serde_json::to_value(result.map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
            let expected = case.json_out("output");
            if actual == *expected {
                Ok(())
            } else {
                Err(format!("expected {expected}, got {actual}"))
            }
        }
        "rejects-missing-command-capability" => {
            let error = match result {
                Ok(value) => return Err(format!("expected an unsupported error, got {value:?}")),
                Err(error) => error,
            };
            let actual = json!({"kind": error.kind(), "description": error.description()});
            let expected = case.json_out("error");
            if actual == *expected {
                Ok(())
            } else {
                Err(format!("expected {expected}, got {actual}"))
            }
        }
        other => Err(format!("unhandled contacts fixture case {other}")),
    }
}

#[test]
fn contact_fixtures_match_the_swift_reader() {
    let suite = Suite::load("data", "contacts");
    suite.assert_all(check);
}

proptest! {
    #[test]
    fn contact_parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = contacts::parse(&bytes);
    }
}
