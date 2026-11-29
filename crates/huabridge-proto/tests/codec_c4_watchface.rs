//! Fixture and property tests for the watchface codec (`27/01`, `27/02`, `27/06`).

use std::collections::BTreeMap;

use huabridge_proto::Message;
use huabridge_proto::codec::watchface::{self, WatchfaceError, WatchfaceFace};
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
) -> impl FnMut(&Message) -> Result<Vec<u8>, WatchfaceError> + '_ {
    move |message| {
        map.get(&(message.service, message.command))
            .cloned()
            .ok_or_else(|| {
                WatchfaceError::Malformed(format!(
                    "fixture has no response for {:02x}/{:02x}",
                    message.service, message.command
                ))
            })
    }
}

fn run(case: &Case) -> Result<Value, Failure> {
    let map = responses(case)?;
    let mut request = responder(&map);
    let value = match case.name.as_str() {
        "parameters" => {
            let payload =
                request(&watchface::parameters_request()).map_err(|error| error.to_string())?;
            let parameters =
                watchface::parse_parameters(&payload).map_err(|error| error.to_string())?;
            serde_json::to_value(parameters).map_err(|error| error.to_string())?
        }
        "installed-faces" => {
            let payload =
                request(&watchface::installed_request()).map_err(|error| error.to_string())?;
            let faces = watchface::parse_installed(&payload).map_err(|error| error.to_string())?;
            serde_json::to_value(faces).map_err(|error| error.to_string())?
        }
        "display-names" => {
            let faces: Vec<WatchfaceFace> = serde_json::from_value(case.json_in("faces").clone())
                .map_err(|error| format!("input.faces: {error}"))?;
            let payload =
                request(&watchface::names_request(&faces)).map_err(|error| error.to_string())?;
            let names = watchface::parse_names(&payload).map_err(|error| error.to_string())?;
            serde_json::to_value(names).map_err(|error| error.to_string())?
        }
        "read-parameters-faces-and-names" => {
            serde_json::to_value(watchface::read(&mut request).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?
        }
        other => return Err(format!("unhandled watchfaces fixture case {other}")),
    };
    Ok(value)
}

#[test]
fn watchface_fixtures_match_the_swift_readers() {
    let suite = Suite::load("data", "watchfaces");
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
    fn watchface_parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = watchface::parse_parameters(&bytes);
        let _ = watchface::parse_installed(&bytes);
        let _ = watchface::parse_names(&bytes);
    }
}
