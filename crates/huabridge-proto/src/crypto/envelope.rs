//! Transaction-encryption envelope (`7C`/`7D`/`7E`) seal and open.
//!
//! Port of `HuaweiTransactionCrypto.encryptEnvelope`/`decryptEnvelope`/`nextIV`
//! (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`) and
//! `HuaweiEnvelopeCipher` (`macos/Sources/HuaweiWatchCore/HuaweiEnvelopeCipher.swift`); spec:
//! `HuaweiTLV.encryptRaw`/`decryptRaw` (`devices/huawei/HuaweiTLV.java`) and the IV/counter path in
//! `HuaweiPacket.ParamsProvider.getIv` (`devices/huawei/HuaweiPacket.java`).
//!
//! The envelope is `7c` = marker `0x01`, `7d` = IV, `7e` = ciphertext. A device with support type
//! `4` always uses AES-GCM, whatever the negotiated encryption method says; the Fit 4 is such a
//! device (`docs/fit4-connection-flow.md`).

use thiserror::Error;
use zeroize::Zeroizing;

use crate::crypto::primitives::{self, CryptoError};
use crate::crypto::random::{RandomError, SecureRandom};
use crate::tlv::{Tlv, TlvField};

/// Envelope tag carrying the encryption marker.
pub const TAG_ENCRYPTION: u8 = 0x7c;
/// Envelope tag carrying the IV.
pub const TAG_INITIAL_VECTOR: u8 = 0x7d;
/// Envelope tag carrying the ciphertext.
pub const TAG_CIPHERTEXT: u8 = 0x7e;
/// Marker value that says the payload is encrypted.
pub const ENCRYPTION_MARKER: u8 = 0x01;
/// Support type whose devices always encrypt with AES-GCM.
pub const SUPPORT_TYPE_GCM: u8 = 0x04;

/// Sealing or opening an envelope failed.
///
/// The `MalformedEnvelope` and `Crypto` messages reproduce the Swift `errorDescription` strings,
/// because the envelope fixture records them verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EnvelopeError {
    /// The payload is not a well-formed envelope.
    #[error("Malformed Huawei encrypted transaction: {0}")]
    MalformedEnvelope(String),
    /// A primitive rejected its inputs or authentication failed.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// The random source failed or returned the wrong length.
    #[error(transparent)]
    Random(#[from] RandomError),
}

/// Builds an encrypted transaction envelope.
///
/// Port of `HuaweiTransactionCrypto.encryptEnvelope(plaintext:key:method:iv:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`); spec:
/// `HuaweiTLV.encryptRaw` (`devices/huawei/HuaweiTLV.java`).
///
/// # Errors
///
/// [`EnvelopeError::Crypto`] for an unsupported method, key or IV length.
pub fn encrypt_envelope(
    plaintext: &[u8],
    key: &[u8],
    method: u8,
    iv: &[u8],
) -> Result<Vec<u8>, EnvelopeError> {
    let ciphertext = primitives::encrypt(plaintext, key, method, iv)?;
    Ok(Tlv::encode(&[
        TlvField::new(TAG_ENCRYPTION, vec![ENCRYPTION_MARKER]),
        TlvField::new(TAG_INITIAL_VECTOR, iv.to_vec()),
        TlvField::new(TAG_CIPHERTEXT, ciphertext),
    ]))
}

/// Opens an encrypted transaction envelope.
///
/// Port of `HuaweiTransactionCrypto.decryptEnvelope(payload:key:method:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`); spec:
/// `HuaweiTLV.decryptRaw` (`devices/huawei/HuaweiTLV.java`).
///
/// # Errors
///
/// [`EnvelopeError::MalformedEnvelope`] for a payload that is not TLV, is missing a security tag,
/// duplicates one, or carries a marker other than `0x01`; [`EnvelopeError::Crypto`] when
/// decryption or authentication fails.
pub fn decrypt_envelope(payload: &[u8], key: &[u8], method: u8) -> Result<Vec<u8>, EnvelopeError> {
    let fields =
        Tlv::parse(payload).map_err(|error| EnvelopeError::MalformedEnvelope(error.to_string()))?;
    let marker = unique_value(&fields, TAG_ENCRYPTION)?;
    if marker != Some(&[ENCRYPTION_MARKER][..]) {
        return Err(EnvelopeError::MalformedEnvelope(
            "missing or unsupported encryption marker".to_owned(),
        ));
    }
    let iv = unique_value(&fields, TAG_INITIAL_VECTOR)?;
    let ciphertext = unique_value(&fields, TAG_CIPHERTEXT)?;
    let (Some(iv), Some(ciphertext)) = (iv, ciphertext) else {
        return Err(EnvelopeError::MalformedEnvelope(
            "missing IV or ciphertext".to_owned(),
        ));
    };
    Ok(primitives::decrypt(ciphertext, key, method, iv)?)
}

/// True when a payload starts with the transaction-encryption marker `7c 01 01`.
///
/// Port of `HuaweiEnvelopeCipher.isEncryptedEnvelope(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiEnvelopeCipher.swift`).
#[must_use]
pub fn is_encrypted_envelope(payload: &[u8]) -> bool {
    payload.starts_with(&[TAG_ENCRYPTION, ENCRYPTION_MARKER, ENCRYPTION_MARKER])
}

/// Produces the next transaction IV and counter.
///
/// Port of `HuaweiTransactionCrypto.nextIV(counter:supportType:random:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`); spec:
/// `HuaweiCrypto.initializationVector` (`devices/huawei/HuaweiCrypto.java`) and
/// `HuaweiPacket.ParamsProvider.getIv`.
///
/// Support type `0x04` draws a fresh 16-byte IV and leaves the counter unchanged. Every other
/// support type draws 12 random bytes, appends the next counter big-endian, and wraps `0xffffffff`
/// to `1` (never to `0`, which the watch treats as "no counter").
///
/// # Errors
///
/// [`EnvelopeError::Random`] when the source fails, and [`EnvelopeError::Crypto`] with
/// [`CryptoError::InvalidIvLength`] when the source returns a different length than requested.
pub fn next_iv(
    counter: u32,
    support_type: u8,
    random: &dyn SecureRandom,
) -> Result<(Vec<u8>, u32), EnvelopeError> {
    if support_type == SUPPORT_TYPE_GCM {
        let iv = random.bytes(16)?;
        if iv.len() != 16 {
            return Err(CryptoError::InvalidIvLength.into());
        }
        return Ok((iv, counter));
    }

    let next_counter = if counter == u32::MAX { 1 } else { counter + 1 };
    let mut iv = random.bytes(12)?;
    if iv.len() != 12 {
        return Err(CryptoError::InvalidIvLength.into());
    }
    // Gadgetbridge writes the low 32 bits of a long after the 12-byte random prefix, producing
    // [12 random bytes][4 counter bytes] (HuaweiPacket.ParamsProvider.getIv).
    iv.extend_from_slice(&next_counter.to_be_bytes());
    Ok((iv, next_counter))
}

/// The transaction key state and counter used by the encrypted command and data channels.
///
/// Port of `HuaweiEnvelopeCipher` (`macos/Sources/HuaweiWatchCore/HuaweiEnvelopeCipher.swift`).
/// Holds the key in zeroing memory and never exposes it through `Debug`. Randomness is passed to
/// [`EnvelopeCipher::seal`] by the caller, matching the Swift `random:` closure seam.
pub struct EnvelopeCipher {
    key: Zeroizing<Vec<u8>>,
    encryption_method: u8,
    support_type: u8,
    counter: u32,
}

impl EnvelopeCipher {
    /// Creates a cipher, validating the key length and the encryption method.
    ///
    /// Port of `HuaweiEnvelopeCipher.init(key:encryptionMethod:supportType:initialCounter:random:)`.
    ///
    /// # Errors
    ///
    /// [`EnvelopeError::Crypto`] with [`CryptoError::InvalidKeyLength`] or
    /// [`CryptoError::UnsupportedEncryptionMethod`].
    pub fn new(
        key: impl Into<Vec<u8>>,
        encryption_method: u8,
        support_type: u8,
        initial_counter: u32,
    ) -> Result<Self, EnvelopeError> {
        let key = key.into();
        if !matches!(key.len(), 16 | 24 | 32) {
            return Err(CryptoError::InvalidKeyLength.into());
        }
        if !matches!(
            encryption_method,
            primitives::METHOD_AES_CBC | primitives::METHOD_AES_GCM
        ) {
            return Err(CryptoError::UnsupportedEncryptionMethod(encryption_method).into());
        }
        Ok(Self {
            key: Zeroizing::new(key),
            encryption_method,
            support_type,
            counter: initial_counter,
        })
    }

    /// The encryption method the device negotiated (not the effective cipher method).
    #[must_use]
    pub fn encryption_method(&self) -> u8 {
        self.encryption_method
    }

    /// The device support type.
    #[must_use]
    pub fn support_type(&self) -> u8 {
        self.support_type
    }

    /// The counter the next `seal` will use.
    #[must_use]
    pub fn counter(&self) -> u32 {
        self.counter
    }

    /// Overrides the counter, as `HuaweiPacket.ParamsProvider.setEncryptionCounter` does after
    /// BondParams reports one.
    pub fn set_counter(&mut self, counter: u32) {
        self.counter = counter;
    }

    /// The effective cipher method: GCM for support type `0x04`, otherwise the negotiated method.
    fn cipher_method(&self) -> u8 {
        if self.support_type == SUPPORT_TYPE_GCM {
            primitives::METHOD_AES_GCM
        } else {
            self.encryption_method
        }
    }

    /// Encrypts one payload and advances the counter.
    ///
    /// Port of `HuaweiEnvelopeCipher.seal(_:)`.
    ///
    /// # Errors
    ///
    /// As [`next_iv`] and [`encrypt_envelope`].
    pub fn seal(
        &mut self,
        plaintext: &[u8],
        random: &dyn SecureRandom,
    ) -> Result<Vec<u8>, EnvelopeError> {
        let (iv, next_counter) = next_iv(self.counter, self.support_type, random)?;
        self.counter = next_counter;
        encrypt_envelope(plaintext, &self.key, self.cipher_method(), &iv)
    }

    /// Decrypts one payload without changing the counter.
    ///
    /// Port of `HuaweiEnvelopeCipher.open(_:)`.
    ///
    /// # Errors
    ///
    /// As [`decrypt_envelope`].
    pub fn open(&self, payload: &[u8]) -> Result<Vec<u8>, EnvelopeError> {
        decrypt_envelope(payload, &self.key, self.cipher_method())
    }
}

impl std::fmt::Debug for EnvelopeCipher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EnvelopeCipher")
            .field("key", &format_args!("<redacted, {} bytes>", self.key.len()))
            .field("encryption_method", &self.encryption_method)
            .field("support_type", &self.support_type)
            .field("counter", &self.counter)
            .finish()
    }
}

/// Reads at most one value for `tag`, mirroring the Swift `uniqueValue` helper.
fn unique_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, EnvelopeError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(EnvelopeError::MalformedEnvelope(format!(
            "tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random::ScriptedRandom;

    #[test]
    fn envelope_round_trips_cbc_and_gcm() {
        for (method, iv_len) in [
            (primitives::METHOD_AES_CBC, 16_usize),
            (primitives::METHOD_AES_GCM, 12),
        ] {
            let key = [0x31; 16];
            let iv = vec![0x42; iv_len];
            let plaintext = b"account";
            let envelope = encrypt_envelope(plaintext, &key, method, &iv).expect("seal");
            assert!(is_encrypted_envelope(&envelope));
            assert_eq!(
                decrypt_envelope(&envelope, &key, method).expect("open"),
                plaintext
            );
        }
    }

    #[test]
    fn envelope_rejects_a_duplicate_security_tag() {
        let key = [0x31; 16];
        let iv = [0x42; 12];
        let mut envelope =
            encrypt_envelope(b"x", &key, primitives::METHOD_AES_GCM, &iv).expect("seal");
        envelope.extend_from_slice(&Tlv::encode(&[TlvField::new(
            TAG_ENCRYPTION,
            vec![ENCRYPTION_MARKER],
        )]));
        assert_eq!(
            decrypt_envelope(&envelope, &key, primitives::METHOD_AES_GCM),
            Err(EnvelopeError::MalformedEnvelope(
                "tag 0x7c is duplicated".to_owned()
            ))
        );
    }

    #[test]
    fn envelope_rejects_a_missing_marker() {
        let key = [0x31; 16];
        let payload = Tlv::encode(&[
            TlvField::new(TAG_INITIAL_VECTOR, vec![0x42; 12]),
            TlvField::new(TAG_CIPHERTEXT, vec![0x00; 16]),
        ]);
        assert_eq!(
            decrypt_envelope(&payload, &key, primitives::METHOD_AES_GCM),
            Err(EnvelopeError::MalformedEnvelope(
                "missing or unsupported encryption marker".to_owned()
            ))
        );
    }

    #[test]
    fn next_iv_appends_the_next_counter_big_endian() {
        let random = ScriptedRandom::new([vec![
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b,
        ]]);
        let (iv, next) = next_iv(0x0102_0304, 0, &random).expect("iv");
        assert_eq!(next, 0x0102_0305);
        assert_eq!(hex::encode(iv), "000102030405060708090a0b01020305");
    }

    #[test]
    fn next_iv_wraps_the_counter_to_one() {
        let random = ScriptedRandom::new([vec![0x11; 12]]);
        let (iv, next) = next_iv(u32::MAX, 0, &random).expect("iv");
        assert_eq!(next, 1);
        assert_eq!(&iv[12..], &[0, 0, 0, 1]);
    }

    #[test]
    fn support_type_four_uses_a_raw_iv_and_forces_gcm() {
        let plaintext = hex::decode("01027f0002076163636f756e74").expect("hex");
        let mut cipher =
            EnvelopeCipher::new(vec![0x31; 16], primitives::METHOD_AES_CBC, 4, 7).expect("cipher");
        let random = ScriptedRandom::new([vec![0x42; 16]]);
        let envelope = cipher.seal(&plaintext, &random).expect("seal");
        // Even though the negotiated method is CBC, support type 4 must seal as GCM with the
        // 16-byte random IV, exactly like the `gcm-encrypt-envelope-for-support-type-4` fixture.
        let expected = encrypt_envelope(
            &plaintext,
            &[0x31; 16],
            primitives::METHOD_AES_GCM,
            &[0x42; 16],
        )
        .expect("expected envelope");
        assert_eq!(envelope, expected);
        assert_eq!(cipher.counter(), 7);
        assert_eq!(cipher.open(&envelope).expect("open"), plaintext);
    }

    #[test]
    fn envelope_cipher_redacts_its_key() {
        let cipher = EnvelopeCipher::new(vec![0x31; 16], 0, 0, 0).expect("cipher");
        assert!(!format!("{cipher:?}").contains("3131"));
        assert!(format!("{cipher:?}").contains("<redacted, 16 bytes>"));
    }
}
