//! Fixture tests for `fixtures/crypto/envelope.json`.
//!
//! Every case is a vector exported from `TransactionCryptoTests.swift` and
//! `HuaweiTransactionCrypto.swift` through `FixtureExport/CryptoFixtures.swift`.

use huabridge_proto::crypto::envelope::{
    EnvelopeError, decrypt_envelope, encrypt_envelope, is_encrypted_envelope,
};
use huabridge_proto::crypto::primitives::{self, CryptoError};
use huabridge_test_fixtures::Case;
use serde_json::Value;

fn error_kind(error: &EnvelopeError) -> &'static str {
    match error {
        EnvelopeError::MalformedEnvelope(_) => "malformedEnvelope",
        EnvelopeError::Crypto(CryptoError::UnsupportedEncryptionMethod(_)) => {
            "unsupportedEncryptionMethod"
        }
        EnvelopeError::Crypto(CryptoError::InvalidKeyLength) => "invalidKeyLength",
        EnvelopeError::Crypto(CryptoError::InvalidIvLength) => "invalidIVLength",
        EnvelopeError::Crypto(CryptoError::CryptographicOperationFailed) => {
            "cryptographicOperationFailed"
        }
        EnvelopeError::Crypto(
            CryptoError::InvalidPbkdf2Parameters | CryptoError::InvalidHkdfLength,
        ) => "cryptographicOperationFailed",
        EnvelopeError::Random(_) => "cryptographicOperationFailed",
    }
}

fn expect_error(case: &Case, error: &EnvelopeError) -> Result<(), String> {
    let expected = case
        .expected
        .get("error")
        .ok_or_else(|| format!("{}: expected success, got {error}", case.name))?;
    let expected_kind = string_field(expected, "kind")?;
    let expected_description = string_field(expected, "description")?;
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

fn string_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("fixture error object is missing string {key}"))
}

fn reject_unexpected_success(case: &Case) -> Result<(), String> {
    if case.expected.get("error").is_some() {
        Err(format!(
            "{}: expected an error but the operation succeeded",
            case.name
        ))
    } else {
        Ok(())
    }
}

fn byte(case: &Case, key: &str) -> Result<u8, String> {
    u8::try_from(case.u64_in(key)).map_err(|_| format!("{} is not a byte", case.name))
}

#[test]
fn envelope_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "envelope");
    suite.assert_all(|case| {
        let operation = case.str_in("operation");
        match operation {
            "encrypt" => {
                let plaintext = case.hex_in("plaintextHex");
                let key = case.hex_in("keyHex");
                let iv = case.hex_in("ivHex");
                let method = byte(case, "method")?;
                match primitives::encrypt(&plaintext, &key, method, &iv) {
                    Ok(ciphertext) => {
                        reject_unexpected_success(case)?;
                        if ciphertext != case.hex_out("ciphertextHex") {
                            return Err(format!(
                                "ciphertext mismatch: got {}, expected {}",
                                hex::encode(&ciphertext),
                                hex::encode(case.hex_out("ciphertextHex"))
                            ));
                        }
                        let envelope =
                            encrypt_envelope(&plaintext, &key, method, &iv).map_err(|error| {
                                format!("encryptEnvelope failed for expected success: {error}")
                            })?;
                        if envelope != case.hex_out("envelopeHex") {
                            return Err(format!(
                                "envelope mismatch: got {}, expected {}",
                                hex::encode(&envelope),
                                hex::encode(case.hex_out("envelopeHex"))
                            ));
                        }
                        Ok(())
                    }
                    Err(error) => expect_error(case, &EnvelopeError::from(error)),
                }
            }
            "decrypt" => {
                let ciphertext = case.hex_in("ciphertextHex");
                let key = case.hex_in("keyHex");
                let iv = case.hex_in("ivHex");
                let method = byte(case, "method")?;
                match primitives::decrypt(&ciphertext, &key, method, &iv) {
                    Ok(plaintext) => {
                        reject_unexpected_success(case)?;
                        if plaintext != case.hex_out("plaintextHex") {
                            return Err(format!(
                                "plaintext mismatch: got {}, expected {}",
                                hex::encode(&plaintext),
                                hex::encode(case.hex_out("plaintextHex"))
                            ));
                        }
                        Ok(())
                    }
                    Err(error) => expect_error(case, &EnvelopeError::from(error)),
                }
            }
            "encryptEnvelope" => {
                let plaintext = case.hex_in("plaintextHex");
                let key = case.hex_in("keyHex");
                let iv = case.hex_in("ivHex");
                let method = byte(case, "method")?;
                match encrypt_envelope(&plaintext, &key, method, &iv) {
                    Ok(envelope) => {
                        reject_unexpected_success(case)?;
                        if envelope != case.hex_out("envelopeHex") {
                            return Err(format!(
                                "envelope mismatch: got {}, expected {}",
                                hex::encode(&envelope),
                                hex::encode(case.hex_out("envelopeHex"))
                            ));
                        }
                        Ok(())
                    }
                    Err(error) => expect_error(case, &error),
                }
            }
            "decryptEnvelope" => {
                let payload = case.hex_in("payloadHex");
                let key = case.hex_in("keyHex");
                let method = byte(case, "method")?;
                match decrypt_envelope(&payload, &key, method) {
                    Ok(plaintext) => {
                        reject_unexpected_success(case)?;
                        if plaintext != case.hex_out("plaintextHex") {
                            return Err(format!(
                                "plaintext mismatch: got {}, expected {}",
                                hex::encode(&plaintext),
                                hex::encode(case.hex_out("plaintextHex"))
                            ));
                        }
                        Ok(())
                    }
                    Err(error) => expect_error(case, &error),
                }
            }
            "inspect" => {
                let payload = case.hex_in("payloadHex");
                let expected = case.bool_out("isEncrypted");
                if is_encrypted_envelope(&payload) == expected {
                    Ok(())
                } else {
                    Err(format!("isEncrypted should be {expected}"))
                }
            }
            other => Err(format!("unknown fixture operation {other:?}")),
        }
    });
}
