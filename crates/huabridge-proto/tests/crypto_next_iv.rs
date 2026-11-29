//! Fixture tests for `fixtures/crypto/next-iv.json`.
//!
//! Port of `HuaweiTransactionCrypto.nextIV(counter:supportType:random:)`; the fixture replaces the
//! random source with fixed bytes, exactly like the Swift test closure.

use huabridge_proto::crypto::envelope::{EnvelopeError, next_iv};
use huabridge_proto::crypto::primitives::CryptoError;
use huabridge_proto::crypto::random::{RandomError, ScriptedRandom, SecureRandom};
use huabridge_test_fixtures::Case;

/// A source that ignores the requested length and answers with a fixed vector.
struct WrongLengthRandom(Vec<u8>);

impl SecureRandom for WrongLengthRandom {
    fn bytes(&self, _count: usize) -> Result<Vec<u8>, RandomError> {
        Ok(self.0.clone())
    }
}

fn expect_error(case: &Case, error: &EnvelopeError) -> Result<(), String> {
    let expected = case
        .expected
        .get("error")
        .ok_or_else(|| format!("{}: expected success, got {error}", case.name))?;
    let expected_kind = expected
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "fixture error object is missing kind".to_owned())?;
    let expected_description = expected
        .get("description")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "fixture error object is missing description".to_owned())?;
    let actual_kind = match error {
        EnvelopeError::Crypto(CryptoError::InvalidIvLength) => "invalidIVLength",
        EnvelopeError::Crypto(CryptoError::UnsupportedEncryptionMethod(_)) => {
            "unsupportedEncryptionMethod"
        }
        EnvelopeError::Crypto(CryptoError::InvalidKeyLength) => "invalidKeyLength",
        EnvelopeError::Crypto(CryptoError::CryptographicOperationFailed) => {
            "cryptographicOperationFailed"
        }
        EnvelopeError::Crypto(
            CryptoError::InvalidPbkdf2Parameters | CryptoError::InvalidHkdfLength,
        ) => "cryptographicOperationFailed",
        EnvelopeError::MalformedEnvelope(_) | EnvelopeError::Random(_) => "invalidIVLength",
    };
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
fn next_iv_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "next-iv");
    suite.assert_all(|case| {
        let counter = u32::try_from(case.u64_in("counter"))
            .map_err(|_| format!("{}: counter does not fit u32", case.name))?;
        let support_type = u8::try_from(case.u64_in("supportType"))
            .map_err(|_| format!("{}: supportType is not a byte", case.name))?;
        let random: Box<dyn SecureRandom> = if case.input.get("randomHex").is_some() {
            Box::new(ScriptedRandom::new([case.hex_in("randomHex")]))
        } else {
            let length = usize::try_from(case.u64_in("randomLength"))
                .map_err(|_| format!("{}: randomLength is not a length", case.name))?;
            Box::new(WrongLengthRandom(vec![0x01; length]))
        };

        match next_iv(counter, support_type, random.as_ref()) {
            Ok((iv, next_counter)) => {
                if case.expected.get("error").is_some() {
                    return Err(format!(
                        "expected an error, got IV {} and counter {next_counter}",
                        hex::encode(iv)
                    ));
                }
                if iv != case.hex_out("ivHex") {
                    return Err(format!(
                        "IV mismatch: got {}, expected {}",
                        hex::encode(&iv),
                        hex::encode(case.hex_out("ivHex"))
                    ));
                }
                let expected_counter = u32::try_from(case.u64_out("nextCounter"))
                    .map_err(|_| format!("{}: nextCounter does not fit u32", case.name))?;
                if next_counter != expected_counter {
                    return Err(format!(
                        "next counter mismatch: got {next_counter}, expected {expected_counter}"
                    ));
                }
                Ok(())
            }
            Err(error) => expect_error(case, &error),
        }
    });
}
