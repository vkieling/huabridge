//! Digest secrets, legacy direct digest, HiChain Lite digest and bond-key derivation.
//!
//! Port of `HuaweiTransactionCrypto.digestSecret`/`deriveBondEncryptionKey`
//! (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`) and
//! `HuaweiLegacyAuthentication.directDigest`/`hiChainLiteDigest`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
//! `HuaweiCrypto.getDigestSecret`/`computeDigest`/`computeDigestHiChainLite`/`createSecretKey`
//! (`devices/huawei/HuaweiCrypto.java`).
//!
//! These functions only produce or derive key material. They never log it.

use std::fmt::Write as _;

use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::crypto::primitives::{self, CryptoError};

/// Digest-secret length in bytes for every authentication version.
pub const DIGEST_SECRET_LENGTH: usize = 16;
/// Length of the material both digest helpers return (32-byte proof followed by a 32-byte step).
pub const DIGEST_MATERIAL_LENGTH: usize = 64;

/// Digest secrets and key derivation rejected their inputs.
///
/// The `unsupportedAuthenticationVersion` and `invalidBluetoothAddress` messages match
/// `HuaweiAuthenticationError`/`HuaweiTransactionCryptoError` so the fixture descriptions can be
/// compared verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DigestError {
    /// Only authentication versions `0x01`–`0x04` are defined.
    #[error("Unsupported Huawei authentication version 0x{0:02x}.")]
    UnsupportedAuthenticationVersion(u8),
    /// The Bluetooth address is not twelve hex digits after removing separators.
    #[error("A canonical 12-hex-digit Bluetooth address is required for this key derivation.")]
    InvalidBluetoothAddress,
    /// A stored credential is missing or not 16 bytes long.
    #[error("The stored Huawei authentication credential has an invalid length.")]
    InvalidSecretKey,
    /// A primitive rejected its inputs.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Material shared by the legacy and HiChain Lite challenge/response digests.
///
/// Both Swift helpers return `hmac(step, nonce) || step`: a 32-byte proof followed by the 32-byte
/// step. The caller takes `.prefix(32)` for tag `0x01` and the first 16 bytes of the step
/// (`[32..48]`) as the session/bond key.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct DigestMaterial {
    /// The 32-byte challenge or response proof.
    pub proof: [u8; 32],
    /// The first 16 bytes of the step; the transaction key for auth mode 0, or the bond key
    /// input.
    pub first_key: [u8; 16],
}

impl std::fmt::Debug for DigestMaterial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DigestMaterial")
            .field("proof", &"<redacted>")
            .field("first_key", &"<redacted>")
            .finish()
    }
}

/// The 16-byte digest secret for an authentication version.
///
/// Port of `HuaweiTransactionCrypto.digestSecret(for:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`); spec:
/// `HuaweiCrypto.getDigestSecret` (`devices/huawei/HuaweiCrypto.java`). Versions 1 and 4 share the
/// first secret because Honor Health still reports version 4 with the v1 digest.
///
/// # Errors
///
/// [`DigestError::UnsupportedAuthenticationVersion`] for anything outside `0x01`–`0x04`.
pub fn digest_secret(auth_version: u8) -> Result<[u8; DIGEST_SECRET_LENGTH], DigestError> {
    // Provenance: these interoperability constants are copied from Gadgetbridge's
    // `HuaweiCrypto.java` (AGPL-3.0-or-later; see `NOTICE.md`). They are protocol constants needed
    // to talk to the watch, not key material extracted from Huawei firmware or APKs.
    match auth_version {
        0x01 | 0x04 => Ok([
            0x70, 0xfb, 0x6c, 0x24, 0x03, 0x5f, 0xdb, 0x55, 0x2f, 0x38, 0x89, 0x8a, 0xee, 0xde,
            0x3f, 0x69,
        ]),
        0x02 => Ok([
            0x93, 0xac, 0xde, 0xf7, 0x6a, 0xcb, 0x09, 0x85, 0x7d, 0xbf, 0xe5, 0x26, 0x1a, 0xab,
            0xcd, 0x78,
        ]),
        0x03 => Ok([
            0x9c, 0x27, 0x63, 0xa9, 0xcc, 0xe1, 0x34, 0x76, 0x6d, 0xe3, 0xff, 0x61, 0x18, 0x20,
            0x05, 0x53,
        ]),
        other => Err(DigestError::UnsupportedAuthenticationVersion(other)),
    }
}

/// Legacy (unauthenticated) challenge/response digest.
///
/// Port of `HuaweiLegacyAuthentication.directDigest(message:nonce:authVersion:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
/// `HuaweiCrypto.computeDigest` (`devices/huawei/HuaweiCrypto.java`).
///
/// # Errors
///
/// [`DigestError::UnsupportedAuthenticationVersion`] or an unreachable HMAC failure.
pub fn direct_digest(
    message: &[u8],
    nonce: &[u8],
    auth_version: u8,
) -> Result<DigestMaterial, DigestError> {
    let secret = digest_secret(auth_version)?;
    let mut keyed_message = secret.to_vec();
    keyed_message.extend_from_slice(message);
    let step = primitives::hmac_sha256(&keyed_message, nonce)?;
    let proof = primitives::hmac_sha256(&step, nonce)?;
    Ok(DigestMaterial {
        proof,
        first_key: step[..16]
            .try_into()
            .map_err(|_| CryptoError::CryptographicOperationFailed)?,
    })
}

/// HiChain Lite challenge/response digest for authentication versions other than 2.
///
/// Port of `HuaweiLegacyAuthentication.hiChainLiteDigest(message:key:nonce:authVersion:authAlgorithm:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
/// `HuaweiCrypto.computeDigestHiChainLite` (`devices/huawei/HuaweiCrypto.java`).
///
/// The credential is hashed as its uppercase hex text, and the digest secret is XORed with that
/// hash. Algorithm `0x01` uses PBKDF2-HMAC-SHA256 (1000 rounds) over the uppercase hex text of the
/// keyed message and nonce; any other algorithm uses HMAC-SHA256.
///
/// # Errors
///
/// [`DigestError::UnsupportedAuthenticationVersion`] or an unreachable primitive failure.
pub fn hi_chain_lite_digest(
    message: &[u8],
    secret_key: &[u8],
    nonce: &[u8],
    auth_version: u8,
    auth_algorithm: u8,
) -> Result<DigestMaterial, DigestError> {
    let hashed_key = primitives::sha256(upper_hex(secret_key).as_bytes());
    let mut secret = digest_secret(auth_version)?;
    for (byte, hash) in secret.iter_mut().zip(hashed_key.iter()) {
        *byte ^= hash;
    }
    let mut keyed_message = secret.to_vec();
    keyed_message.extend_from_slice(message);

    let step: [u8; 32] = if auth_algorithm == 0x01 {
        let derived = primitives::pbkdf2_hmac_sha256(
            upper_hex(&keyed_message).as_bytes(),
            upper_hex(nonce).as_bytes(),
            1_000,
            32,
        )?;
        derived
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
    } else {
        primitives::hmac_sha256(&keyed_message, nonce)?
    };
    let proof = primitives::hmac_sha256(&step, nonce)?;
    Ok(DigestMaterial {
        proof,
        first_key: step[..16]
            .try_into()
            .map_err(|_| CryptoError::CryptographicOperationFailed)?,
    })
}

/// HiChain Lite authentication-version-2 challenge/response digest.
///
/// Port of the `authVersion == 0x02` branch of `HuaweiLegacyAuthentication.makeExchange`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
/// the `authVersion == 0x02` branch of `HuaweiCrypto.digestChallenge`/`digestResponse`
/// (`devices/huawei/HuaweiCrypto.java`).
///
/// This branch HMACs with `secret_key || message` as the key and never derives a first key; the
/// credential itself is the transaction key.
///
/// # Errors
///
/// [`DigestError::Crypto`] from HMAC, unreachable in practice for any key length.
pub fn hi_chain_lite_v2_proof(
    secret_key: &[u8],
    message: &[u8],
    nonce: &[u8],
) -> Result<[u8; 32], DigestError> {
    let mut key = secret_key.to_vec();
    key.extend_from_slice(message);
    Ok(primitives::hmac_sha256(&key, nonce)?)
}

/// Derives the legacy/Lite bond encryption key for a Bluetooth address.
///
/// Port of `HuaweiTransactionCrypto.deriveBondEncryptionKey(authVersion:bluetoothAddress:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`); spec:
/// `HuaweiCrypto.createSecretKey` (`devices/huawei/HuaweiCrypto.java`).
///
/// The Swift reference removes `:` and `-`, uppercases the address and requires exactly twelve
/// hex digits; Java only removes `:` and does not uppercase, so a lowercase address derives a
/// different key there. The fixtures record the Swift behaviour.
///
/// # Errors
///
/// [`DigestError::UnsupportedAuthenticationVersion`] before the address check, then
/// [`DigestError::InvalidBluetoothAddress`].
pub fn derive_bond_encryption_key(
    auth_version: u8,
    bluetooth_address: &str,
) -> Result<[u8; 16], DigestError> {
    digest_secret(auth_version)?;

    let compact = bluetooth_address
        .replace([':', '-'], "")
        .to_ascii_uppercase();
    if compact.len() != 12
        || !compact
            .as_bytes()
            .iter()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'A'..=b'F'))
    {
        return Err(DigestError::InvalidBluetoothAddress);
    }

    // Bond-key constants: same provenance as `digest_secret` above (Gadgetbridge
    // `HuaweiCrypto.java`, AGPL-3.0-or-later), not extracted from Huawei firmware or APKs.
    let (secret_one, secret_two): ([u8; 16], [u8; 16]) = if auth_version == 0x01 {
        (
            [
                0x6f, 0x75, 0x6a, 0x79, 0x6d, 0x77, 0x71, 0x34, 0x63, 0x6c, 0x76, 0x39, 0x33, 0x37,
                0x38, 0x79,
            ],
            [
                0x62, 0x31, 0x30, 0x6a, 0x67, 0x66, 0x64, 0x39, 0x79, 0x37, 0x76, 0x73, 0x75, 0x64,
                0x61, 0x39,
            ],
        )
    } else {
        (
            [
                0x55, 0x53, 0x86, 0xfc, 0x63, 0x20, 0x07, 0xaa, 0x86, 0x49, 0x35, 0x22, 0xb8, 0x6a,
                0xe2, 0x5c,
            ],
            [
                0x33, 0x07, 0x9b, 0xc5, 0x7a, 0x88, 0x6d, 0x3c, 0xf5, 0x61, 0x37, 0x09, 0x6f, 0x22,
                0x80, 0x00,
            ],
        )
    };

    let mixed: Vec<u8> = secret_one
        .iter()
        .zip(secret_two.iter())
        .map(|(first, second)| ((u16::from(*first) << 4) ^ u16::from(*second)) as u8)
        .collect();
    let mixed_hash = primitives::sha256(&mixed);
    let address_key = format!("{compact}0000");
    let final_mixed: Vec<u8> = (0..16)
        .map(|index| (mixed_hash[index] >> 6) ^ address_key.as_bytes()[index])
        .collect();
    let derived = primitives::sha256(&final_mixed);
    Ok(derived[..16]
        .try_into()
        .map_err(|_| CryptoError::CryptographicOperationFailed)?)
}

/// Uppercase hex text, as the Swift `hex(_:)` helper produces before hashing credentials.
fn upper_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a `String` cannot fail.
        let _ = write!(text, "{byte:02X}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_secrets_match_the_documented_constants() {
        assert_eq!(
            hex::encode(digest_secret(0x01).expect("v1")),
            "70fb6c24035fdb552f38898aeede3f69"
        );
        assert_eq!(
            hex::encode(digest_secret(0x04).expect("v4")),
            "70fb6c24035fdb552f38898aeede3f69"
        );
        assert_eq!(
            hex::encode(digest_secret(0x02).expect("v2")),
            "93acdef76acb09857dbfe5261aabcd78"
        );
        assert_eq!(
            hex::encode(digest_secret(0x03).expect("v3")),
            "9c2763a9cce134766de3ff6118200553"
        );
        assert_eq!(
            digest_secret(0x00),
            Err(DigestError::UnsupportedAuthenticationVersion(0x00))
        );
    }

    #[test]
    fn upper_hex_is_uppercase_and_unpadded_by_nothing() {
        assert_eq!(upper_hex(&[0x00, 0x0a, 0xff]), "000AFF");
    }

    #[test]
    fn bond_key_matches_the_reference_vectors() {
        assert_eq!(
            hex::encode(
                derive_bond_encryption_key(0x01, "AA:BB:CC:DD:EE:FF").expect("v1 bond key")
            ),
            "14df9feb9752983c711b5bbb63ed8bab"
        );
        assert_eq!(
            hex::encode(derive_bond_encryption_key(0x03, "AABBCCDDEEFF").expect("v3 bond key")),
            "2d4105e1e5c1ba3502c89311ffa1e997"
        );
        assert_eq!(
            derive_bond_encryption_key(0x01, "not-an-address"),
            Err(DigestError::InvalidBluetoothAddress)
        );
        assert_eq!(
            derive_bond_encryption_key(0x07, "AA:BB:CC:DD:EE:FF"),
            Err(DigestError::UnsupportedAuthenticationVersion(0x07))
        );
    }

    #[test]
    fn digest_material_redacts_its_bytes() {
        let material = direct_digest(&[0x01, 0x00], &[0x11; 16], 0x01).expect("digest");
        assert!(!format!("{material:?}").contains("1111"));
        assert_eq!(material.proof.len(), 32);
        assert_eq!(material.first_key.len(), 16);
    }
}
