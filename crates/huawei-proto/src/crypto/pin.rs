//! PIN response decryption and the [`Pin`] key type.
//!
//! Port of `HuaweiTransactionCrypto.decryptPIN` (`HuaweiTransactionCrypto.swift`) and
//! `HuaweiAuthenticationExchanges.parsePinCode` (`HuaweiAuthenticationExchanges.swift`); spec:
//! `HuaweiCrypto.decryptPinCode` (`devices/huawei/HuaweiCrypto.java`) and
//! `requests/GetPincodeRequest.java`.
//!
//! The Fit 4 answers `01/2c` with an 80-byte AES-CBC ciphertext (tag `0x01`) and a 16-byte IV
//! (tag `0x02`), encrypted with the authentication-version-1 digest secret
//! (`docs/fit4-connection-flow.md`). The plaintext is the on-watch pairing PIN.

use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::crypto::digest::{self, DigestError};
use crate::crypto::primitives::{self, CryptoError};
use crate::tlv::Tlv;

/// PIN exchange tags.
const PIN_CIPHERTEXT_TAG: u8 = 0x01;
const PIN_IV_TAG: u8 = 0x02;

/// The PIN exchange failed.
///
/// The `MalformedPacket` message renders exactly like
/// `HuaweiAuthenticationExchangeError.malformedPacket` in `HuaweiAuthenticationExchanges.swift`, so
/// the auth layer can forward it unchanged and the crypto pin fixture matches verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PinError {
    /// The payload was not the expected one-ciphertext/one-IV TLV, or decryption failed.
    #[error("Malformed Huawei authentication exchange: {0}")]
    MalformedPacket(String),
    /// A digest secret could not be selected.
    #[error(transparent)]
    Digest(#[from] DigestError),
    /// A crypto primitive rejected its inputs.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// The on-watch pairing PIN.
///
/// Redacts its `Debug` output and zeroes its bytes on drop. Port of the `pinCode` value in
/// `HuaweiPairingCoordinator.swift`; the File CredentialStore never persists it.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct Pin(Vec<u8>);

impl Pin {
    /// Wraps plaintext PIN bytes.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// Borrows the PIN bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Interprets the PIN as UTF-8 when it is valid.
    #[must_use]
    pub fn as_utf8(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// PIN length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True for an empty PIN.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Pin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pin")
            .field("bytes", &format_args!("<redacted, {} bytes>", self.0.len()))
            .finish()
    }
}

/// Decrypts a PIN ciphertext with the authentication-version digest secret.
///
/// Port of `HuaweiTransactionCrypto.decryptPIN(ciphertext:iv:authVersion:method:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`).
///
/// # Errors
///
/// [`PinError::Digest`] for an undefined authentication version, [`PinError::Crypto`] for a bad
/// key/IV length, padding or GCM tag.
pub fn decrypt_pin(
    ciphertext: &[u8],
    iv: &[u8],
    auth_version: u8,
    method: u8,
) -> Result<Pin, PinError> {
    let secret = digest::digest_secret(auth_version)?;
    Ok(Pin::new(primitives::decrypt(
        ciphertext, &secret, method, iv,
    )?))
}

/// Parses the `01/2c` PIN response and decrypts it.
///
/// Port of `HuaweiAuthenticationExchanges.parsePinCode(_:authVersion:encryptionMethod:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthenticationExchanges.swift`). Duplicate security tags
/// are rejected before decryption; every decryption failure becomes the same message the Swift
/// wrapper produces.
///
/// # Errors
///
/// [`PinError::MalformedPacket`] with the reason Swift reports.
pub fn parse_pin_code(
    payload: &[u8],
    auth_version: u8,
    encryption_method: u8,
) -> Result<Pin, PinError> {
    let tlv = Tlv::parse(payload).map_err(|error| PinError::MalformedPacket(error.to_string()))?;
    let ciphertext = unique_value(&tlv, PIN_CIPHERTEXT_TAG)?;
    let iv = unique_value(&tlv, PIN_IV_TAG)?;
    let (Some(ciphertext), Some(iv)) = (ciphertext, iv) else {
        return Err(PinError::MalformedPacket(
            "PIN response requires one ciphertext and one IV".to_owned(),
        ));
    };
    decrypt_pin(ciphertext, iv, auth_version, encryption_method)
        .map_err(|_| PinError::MalformedPacket("PIN decryption failed".to_owned()))
}

/// Reads at most one value for `tag`, mirroring the Swift `uniqueValue` helper.
fn unique_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, PinError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(PinError::MalformedPacket(format!(
            "tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_type_redacts_and_zeroises() {
        let pin = Pin::new(b"123456".to_vec());
        assert_eq!(pin.as_bytes(), b"123456");
        assert_eq!(pin.as_utf8(), Some("123456"));
        assert_eq!(pin.len(), 6);
        assert!(format!("{pin:?}").contains("<redacted, 6 bytes>"));
        assert!(!format!("{pin:?}").contains("123456"));
        assert!(Pin::new(Vec::new()).is_empty());
    }

    #[test]
    fn decrypt_pin_uses_the_version_secret() {
        let secret = digest::digest_secret(0x03).expect("v3 secret");
        let iv = [0x5c; 16];
        let ciphertext = primitives::encrypt(b"123456", &secret, primitives::METHOD_AES_CBC, &iv)
            .expect("encrypt");
        let pin = decrypt_pin(&ciphertext, &iv, 0x03, 0x00).expect("decrypt");
        assert_eq!(pin.as_bytes(), b"123456");
    }

    #[test]
    fn parse_pin_code_rejects_duplicate_tags() {
        let secret = digest::digest_secret(0x03).expect("v3 secret");
        let iv = [0x5c; 16];
        let ciphertext = primitives::encrypt(b"123456", &secret, primitives::METHOD_AES_CBC, &iv)
            .expect("encrypt");
        let mut payload = Tlv::encode(&[
            crate::tlv::TlvField::new(0x01, ciphertext),
            crate::tlv::TlvField::new(0x02, iv.to_vec()),
        ]);
        payload.extend_from_slice(&Tlv::encode(&[crate::tlv::TlvField::new(
            0x02,
            iv.to_vec(),
        )]));
        assert_eq!(
            parse_pin_code(&payload, 0x03, 0x00),
            Err(PinError::MalformedPacket(
                "tag 0x02 is duplicated".to_owned()
            ))
        );
    }

    #[test]
    fn parse_pin_code_hides_the_underlying_decryption_error() {
        let secret = digest::digest_secret(0x03).expect("v3 secret");
        let iv = [0x5c; 16];
        let ciphertext = primitives::encrypt(b"123456", &secret, primitives::METHOD_AES_CBC, &iv)
            .expect("encrypt");
        let payload = Tlv::encode(&[
            crate::tlv::TlvField::new(0x01, ciphertext),
            crate::tlv::TlvField::new(0x02, iv.to_vec()),
        ]);
        assert_eq!(
            parse_pin_code(&payload, 0x07, 0x00),
            Err(PinError::MalformedPacket(
                "PIN decryption failed".to_owned()
            ))
        );
    }
}
