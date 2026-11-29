//! Fixture tests for `fixtures/crypto/digest.json` and `fixtures/crypto/pbkdf2-hmac.json`.
//!
//! The digest secrets come from `HuaweiTransactionCrypto.digestSecret`; the challenge vectors are
//! the cryptographic half of `HuaweiLegacyAuthentication.makeExchange` as exported by
//! `FixtureExport/CryptoFixtures.swift` (the auth-flow assembly lives in `auth`).

use huabridge_proto::crypto::digest::{
    self, DigestError, DigestMaterial, derive_bond_encryption_key,
};
use huabridge_proto::crypto::primitives::CryptoError;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_test_fixtures::Case;
use serde_json::Value;

fn error_kind(error: &DigestError) -> &'static str {
    match error {
        DigestError::UnsupportedAuthenticationVersion(_) => "unsupportedAuthenticationVersion",
        DigestError::InvalidBluetoothAddress => "invalidBluetoothAddress",
        DigestError::InvalidSecretKey => "invalidSecretKey",
        DigestError::Crypto(CryptoError::UnsupportedEncryptionMethod(_)) => {
            "unsupportedEncryptionMethod"
        }
        DigestError::Crypto(CryptoError::InvalidKeyLength) => "invalidKeyLength",
        DigestError::Crypto(CryptoError::InvalidIvLength) => "invalidIVLength",
        DigestError::Crypto(CryptoError::CryptographicOperationFailed) => {
            "cryptographicOperationFailed"
        }
        DigestError::Crypto(
            CryptoError::InvalidPbkdf2Parameters | CryptoError::InvalidHkdfLength,
        ) => "cryptographicOperationFailed",
    }
}

fn expect_digest_error(case: &Case, error: &DigestError) -> Result<(), String> {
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

/// Serialised request payload, tag-`0x01` challenge and first key.
type ExchangeMaterial = (Vec<u8>, Vec<u8>, Vec<u8>);

/// The cryptographic part of `HuaweiLegacyAuthentication.makeExchange`.
///
/// Returns the serialised request payload, the tag-`0x01` challenge and the first key, exactly as
/// the Swift helper composes them.
fn make_exchange_material(
    auth_version: u8,
    auth_mode: u8,
    auth_algorithm: u8,
    server_nonce: &[u8],
    client_nonce: &[u8],
    secret_key: Option<&[u8]>,
) -> Result<ExchangeMaterial, String> {
    let mut double_nonce = server_nonce.to_vec();
    double_nonce.extend_from_slice(client_nonce);
    let mut packet_nonce = vec![0x00, auth_version];
    packet_nonce.extend_from_slice(client_nonce);

    let (challenge, first_key) = if auth_mode == 0x02 {
        let secret = secret_key.ok_or_else(|| "auth mode 2 needs a secret key".to_owned())?;
        if auth_version == 0x02 {
            let proof = digest::hi_chain_lite_v2_proof(secret, &[0x01, 0x00], &double_nonce)
                .map_err(|error| error.to_string())?;
            (proof.to_vec(), secret.to_vec())
        } else {
            let material: DigestMaterial = digest::hi_chain_lite_digest(
                &[0x01, 0x00],
                secret,
                &double_nonce,
                auth_version,
                auth_algorithm,
            )
            .map_err(|error| error.to_string())?;
            (material.proof.to_vec(), material.first_key.to_vec())
        }
    } else {
        let marker: &[u8] = if auth_version == 0x04 {
            &[0x04, 0x00]
        } else {
            &[0x01, 0x00]
        };
        let material = digest::direct_digest(marker, &double_nonce, auth_version)
            .map_err(|e| e.to_string())?;
        (material.proof.to_vec(), material.first_key.to_vec())
    };

    let mut fields = vec![
        TlvField::new(0x01, challenge.clone()),
        TlvField::new(0x02, packet_nonce),
    ];
    if auth_mode == 0x02 {
        fields.push(TlvField::new(0x03, vec![auth_algorithm]));
    }
    Ok((Tlv::encode(&fields), challenge, first_key))
}

fn assert_bytes(_case: &Case, label: &str, actual: &[u8], expected: &[u8]) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label} mismatch: got {}, expected {}",
            hex::encode(actual),
            hex::encode(expected)
        ))
    }
}

fn challenge_case(case: &Case) -> Result<(), String> {
    let auth_version = u8::try_from(case.u64_in("authVersion"))
        .map_err(|_| format!("{}: authVersion is not a byte", case.name))?;
    let auth_mode = u8::try_from(case.u64_in("authMode"))
        .map_err(|_| format!("{}: authMode is not a byte", case.name))?;
    let auth_algorithm = u8::try_from(case.u64_in("authAlgorithm"))
        .map_err(|_| format!("{}: authAlgorithm is not a byte", case.name))?;
    let server_nonce = case.hex_in("serverNonceHex");
    let client_nonce = case.hex_in("clientNonceHex");
    let secret_key = case
        .input
        .get("secretKeyHex")
        .map(|_| case.hex_in("secretKeyHex"));

    let (payload, challenge, first_key) = make_exchange_material(
        auth_version,
        auth_mode,
        auth_algorithm,
        &server_nonce,
        &client_nonce,
        secret_key.as_deref(),
    )?;
    assert_bytes(
        case,
        "request payload",
        &payload,
        &case.hex_out("requestPayloadHex"),
    )?;
    assert_bytes(case, "challenge", &challenge, &case.hex_out("challengeHex"))?;
    assert_bytes(case, "first key", &first_key, &case.hex_out("firstKeyHex"))?;
    if case.expected.get("nonceFieldHex").is_some() {
        let nonce_field = Tlv::parse(&payload)
            .map_err(|error| format!("our payload is not TLV: {error}"))?
            .first(0x02)
            .ok_or_else(|| "our payload has no tag 0x02".to_owned())?
            .to_vec();
        assert_bytes(
            case,
            "nonce field",
            &nonce_field,
            &case.hex_out("nonceFieldHex"),
        )?;
    }
    Ok(())
}

#[test]
fn digest_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "digest");
    suite.assert_all(|case| {
        if case.input.get("authMode").is_none() {
            let auth_version = u8::try_from(case.u64_in("authVersion"))
                .map_err(|_| format!("{}: authVersion is not a byte", case.name))?;
            return match digest::digest_secret(auth_version) {
                Ok(secret) => {
                    assert_bytes(case, "digest secret", &secret, &case.hex_out("secretHex"))
                }
                Err(error) => expect_digest_error(case, &error),
            };
        }
        challenge_case(case)
    });
}

#[test]
fn pbkdf2_hmac_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "pbkdf2-hmac");
    suite.assert_all(challenge_case);
}

#[test]
fn bond_key_fixture_cases_pass() {
    let suite = huabridge_test_fixtures::load("crypto", "bond-key");
    suite.assert_all(|case| {
        let auth_version = u8::try_from(case.u64_in("authVersion"))
            .map_err(|_| format!("{}: authVersion is not a byte", case.name))?;
        let address = case.str_in("bluetoothAddress");
        match derive_bond_encryption_key(auth_version, address) {
            Ok(key) => {
                if case.expected.get("error").is_some() {
                    return Err(format!("expected an error, got key {}", hex::encode(key)));
                }
                assert_bytes(case, "bond key", &key, &case.hex_out("keyHex"))
            }
            Err(error) => expect_digest_error(case, &error),
        }
    });
}
