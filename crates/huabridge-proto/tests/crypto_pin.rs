//! Fixture tests for `fixtures/crypto/pin.json`.
//!
//! Vectors exported from `AuthenticationExchangeTests.swift` and `HuaweiTransactionCrypto.swift`
//! through `FixtureExport/CryptoFixtures.swift`. The payload is the `01/2c` reply: tag `0x01`
//! ciphertext and tag `0x02` IV.

use huabridge_proto::crypto::pin::{PinError, parse_pin_code};
use huabridge_test_fixtures::Case;
use serde_json::Value;

fn error_kind(error: &PinError) -> &'static str {
    match error {
        PinError::MalformedPacket(_) | PinError::Digest(_) | PinError::Crypto(_) => {
            "malformedPacket"
        }
    }
}

fn expect_error(case: &Case, error: &PinError) -> Result<(), String> {
    let expected = case
        .expected
        .get("error")
        .ok_or_else(|| format!("{}: expected success, got {error}", case.name))?;
    let expected_kind = expected
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "fixture error object is missing kind".to_owned())?;
    let expected_description = expected
        .get("description")
        .and_then(Value::as_str)
        .ok_or_else(|| "fixture error object is missing description".to_owned())?;
    let actual_kind = error_kind(error);
    if actual_kind != expected_kind {
        return Err(format!(
            "expected error kind {expected_kind}, got {actual_kind} ({error})"
        ));
    }
    if error.to_string() != expected_description {
        return Err(format!(
            "expected description {expected_description:?}, got {:?}",
            error.to_string()
        ));
    }
    Ok(())
}

#[test]
fn pin_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "pin");
    suite.assert_all(|case| {
        let payload = case.hex_in("payloadHex");
        let auth_version = u8::try_from(case.u64_in("authVersion"))
            .map_err(|_| format!("{}: authVersion is not a byte", case.name))?;
        let method = u8::try_from(case.u64_in("encryptionMethod"))
            .map_err(|_| format!("{}: encryptionMethod is not a byte", case.name))?;
        match parse_pin_code(&payload, auth_version, method) {
            Ok(pin) => {
                if case.expected.get("error").is_some() {
                    return Err(format!(
                        "expected an error, got PIN {}",
                        pin.as_utf8().unwrap_or("<non-UTF-8>")
                    ));
                }
                if pin.as_bytes() != case.hex_out("pinHex") {
                    return Err(format!(
                        "PIN mismatch: got {}, expected {}",
                        hex::encode(pin.as_bytes()),
                        hex::encode(case.hex_out("pinHex"))
                    ));
                }
                if pin.as_utf8() != Some(case.str_out("pinUtf8")) {
                    return Err(format!(
                        "PIN UTF-8 mismatch: got {:?}, expected {:?}",
                        pin.as_utf8(),
                        case.str_out("pinUtf8")
                    ));
                }
                Ok(())
            }
            Err(error) => expect_error(case, &error),
        }
    });
}
