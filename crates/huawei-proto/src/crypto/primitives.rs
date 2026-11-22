//! AES-CBC, AES-GCM, HMAC-SHA256, SHA-256, PBKDF2 and HKDF wrappers.
//!
//! Port of the `crypt`, `encrypt` and `decrypt` entry points of `HuaweiTransactionCrypto`
//! (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`) plus the digest and PBKDF2
//! helpers of `HuaweiLegacyAuthentication`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
//! `devices/huawei/HuaweiCrypto.java` and `util/CryptoUtils.java`.
//!
//! No function here logs or formats key material. [`SessionKey`] and [`AuthToken`] redact their
//! `Debug` output and zero their bytes on drop.

use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use aes_gcm::aead::consts::{U12, U16};
use aes_gcm::aead::{Aead, KeyInit as AeadKeyInit};
use aes_gcm::{Aes128Gcm, Aes256Gcm, AesGcm};
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// AES block size in bytes.
pub const AES_BLOCK_SIZE: usize = 16;
/// AES-GCM authentication tag size in bytes.
pub const GCM_TAG_SIZE: usize = 16;
/// Huawei transaction encryption method `0x00`: AES-CBC with PKCS#7 padding.
pub const METHOD_AES_CBC: u8 = 0x00;
/// Huawei transaction encryption method `0x01`: AES-GCM with a 16-byte tag.
pub const METHOD_AES_GCM: u8 = 0x01;

/// A crypto primitive rejected its inputs.
///
/// Port of `HuaweiTransactionCryptoError`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`). Messages match the Swift
/// `errorDescription` strings because the crypto fixtures record them verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// The encryption method is neither `0x00` (CBC) nor `0x01` (GCM).
    #[error("Unsupported Huawei encryption method 0x{0:02x}.")]
    UnsupportedEncryptionMethod(u8),
    /// The AES key is not 16, 24 or 32 bytes long.
    #[error("The Huawei encryption key has an invalid length.")]
    InvalidKeyLength,
    /// The IV is not the length the selected mode requires.
    #[error("The Huawei encryption IV has an invalid length.")]
    InvalidIvLength,
    /// Encryption, authentication or padding validation failed.
    #[error("Huawei transaction encryption or authentication failed.")]
    CryptographicOperationFailed,
    /// PBKDF2 was asked for zero rounds or zero output bytes.
    #[error("The Huawei PBKDF2 parameters are invalid.")]
    InvalidPbkdf2Parameters,
    /// HKDF was asked for more output than 255 SHA-256 blocks.
    #[error("The Huawei HKDF output length is invalid.")]
    InvalidHkdfLength,
}

/// A 16/24/32-byte session or transaction key.
///
/// Port of the `sessionKey` value in `HuaweiHiChainClassic.swift` and the derived transaction key
/// in `HuaweiTransactionCrypto.swift`. Not a client identity: it is never serialised or logged.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SessionKey(Vec<u8>);

impl SessionKey {
    /// Wraps key bytes.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// Borrows the key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Key length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True for an empty key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Compares two keys without leaking where they differ.
    #[must_use]
    pub fn ct_eq(&self, other: &Self) -> bool {
        constant_time_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for SessionKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionKey")
            .field("bytes", &format_args!("<redacted, {} bytes>", self.0.len()))
            .finish()
    }
}

/// A credential issued by the watch (the HiChain `authToken`), never a session key.
///
/// Port of the token in `HuaweiHiChainClassic.swift` and `HuaweiCredentials.swift`. Redacted and
/// zeroised like [`SessionKey`].
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct AuthToken(Vec<u8>);

impl AuthToken {
    /// Wraps token bytes.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// Borrows the token bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Token length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True for an empty token.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// True when the token has one of the lengths the Swift code accepts (16, 24 or 32 bytes).
    #[must_use]
    pub fn has_valid_length(&self) -> bool {
        matches!(self.0.len(), 16 | 24 | 32)
    }

    /// Compares two tokens without leaking where they differ.
    #[must_use]
    pub fn ct_eq(&self, other: &Self) -> bool {
        constant_time_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for AuthToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthToken")
            .field("bytes", &format_args!("<redacted, {} bytes>", self.0.len()))
            .finish()
    }
}

/// SHA-256 digest.
///
/// Port of `CryptoUtils.digest` (`util/CryptoUtils.java`) and `SHA256.hash(data:)` in
/// `HuaweiAuthentication.swift`.
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// HMAC-SHA256.
///
/// Port of `CryptoUtils.calcHmacSha256` (`util/CryptoUtils.java`) and the private `hmac` helper in
/// `HuaweiAuthentication.swift`.
///
/// # Errors
///
/// [`CryptoError::CryptographicOperationFailed`] is unreachable in practice: HMAC accepts keys of
/// every length. It exists so no caller has to unwrap.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> Result<[u8; 32], CryptoError> {
    let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(key)
        .map_err(|_| CryptoError::CryptographicOperationFailed)?;
    mac.update(message);
    Ok(mac.finalize().into_bytes().into())
}

/// PBKDF2-HMAC-SHA256.
///
/// Port of `HuaweiLegacyAuthentication.pbkdf2SHA256` (`HuaweiAuthentication.swift`); spec:
/// `CryptoUtils.pbkdf2Sha256` (`util/CryptoUtils.java`), where Java passes the output length in
/// bits and Swift in bytes.
///
/// # Errors
///
/// [`CryptoError::InvalidPbkdf2Parameters`] when `rounds` or `output_length` is zero.
pub fn pbkdf2_hmac_sha256(
    password: &[u8],
    salt: &[u8],
    rounds: u32,
    output_length: usize,
) -> Result<Vec<u8>, CryptoError> {
    if rounds == 0 || output_length == 0 {
        return Err(CryptoError::InvalidPbkdf2Parameters);
    }
    let mut output = vec![0_u8; output_length];
    pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, rounds, &mut output);
    Ok(output)
}

/// HKDF-SHA256 extract-and-expand.
///
/// Port of `HuaweiHiChainClassic.deriveSessionKey`/`deriveReturnedCredential`
/// (`macos/Sources/HuaweiWatchCore/HuaweiHiChainClassic.swift`); spec:
/// `CryptoUtils.hkdfSha256` (`util/CryptoUtils.java`).
///
/// # Errors
///
/// [`CryptoError::InvalidHkdfLength`] when `output_length` exceeds the HKDF limit of 255 hashes
/// (8 KiB for SHA-256); every valid length succeeds.
pub fn hkdf_sha256(
    input_key_material: &[u8],
    salt: Option<&[u8]>,
    info: &[u8],
    output_length: usize,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let hkdf = hkdf::Hkdf::<Sha256>::new(salt, input_key_material);
    let mut output = Zeroizing::new(vec![0_u8; output_length]);
    hkdf.expand(info, &mut output)
        .map_err(|_| CryptoError::InvalidHkdfLength)?;
    Ok(output)
}

/// Constant-time byte comparison.
///
/// Port of `HuaweiAuthExchange.constantTimeEqual` (`HuaweiAuthentication.swift`); uses the
/// `subtle` crate instead of a hand-written XOR loop.
#[must_use]
pub fn constant_time_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }
    lhs.ct_eq(rhs).into()
}

/// Encrypts with the Huawei method byte.
///
/// Port of `HuaweiTransactionCrypto.encrypt(_:key:method:iv:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`).
///
/// # Errors
///
/// [`CryptoError::UnsupportedEncryptionMethod`], [`CryptoError::InvalidKeyLength`],
/// [`CryptoError::InvalidIvLength`] before any work, then
/// [`CryptoError::CryptographicOperationFailed`].
pub fn encrypt(
    plaintext: &[u8],
    key: &[u8],
    method: u8,
    iv: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    crypt(plaintext, key, method, iv, Operation::Encrypt)
}

/// Decrypts with the Huawei method byte.
///
/// Port of `HuaweiTransactionCrypto.decrypt(_:key:method:iv:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTransactionCrypto.swift`).
///
/// # Errors
///
/// As [`encrypt`]; authentication or padding failures never return partial plaintext.
pub fn decrypt(
    ciphertext: &[u8],
    key: &[u8],
    method: u8,
    iv: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    crypt(ciphertext, key, method, iv, Operation::Decrypt)
}

/// AES-CBC with PKCS#7 padding.
///
/// Port of the `CCCrypt` branch of `HuaweiTransactionCrypto.crypt`; spec:
/// `CryptoUtils.encryptAES_CBC_Pad` (`util/CryptoUtils.java`).
///
/// # Errors
///
/// [`CryptoError::InvalidKeyLength`], [`CryptoError::InvalidIvLength`] or
/// [`CryptoError::CryptographicOperationFailed`].
pub fn aes_cbc_encrypt(key: &[u8], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(CryptoError::InvalidKeyLength);
    }
    if iv.len() != AES_BLOCK_SIZE {
        return Err(CryptoError::InvalidIvLength);
    }
    let mut buffer = vec![0_u8; plaintext.len() + AES_BLOCK_SIZE];
    let ciphertext = match key.len() {
        16 => cbc::Encryptor::<aes::Aes128>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .encrypt_padded_b2b::<Pkcs7>(plaintext, &mut buffer),
        24 => cbc::Encryptor::<aes::Aes192>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .encrypt_padded_b2b::<Pkcs7>(plaintext, &mut buffer),
        _ => cbc::Encryptor::<aes::Aes256>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .encrypt_padded_b2b::<Pkcs7>(plaintext, &mut buffer),
    }
    .map_err(|_| CryptoError::CryptographicOperationFailed)?;
    Ok(ciphertext.to_vec())
}

/// AES-CBC with PKCS#7 padding removal.
///
/// # Errors
///
/// [`CryptoError::InvalidKeyLength`], [`CryptoError::InvalidIvLength`] or
/// [`CryptoError::CryptographicOperationFailed`] for bad padding or a non-block-sized input.
pub fn aes_cbc_decrypt(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(CryptoError::InvalidKeyLength);
    }
    if iv.len() != AES_BLOCK_SIZE {
        return Err(CryptoError::InvalidIvLength);
    }
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(AES_BLOCK_SIZE) {
        return Err(CryptoError::CryptographicOperationFailed);
    }
    let mut buffer = vec![0_u8; ciphertext.len()];
    let plaintext = match key.len() {
        16 => cbc::Decryptor::<aes::Aes128>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .decrypt_padded_b2b::<Pkcs7>(ciphertext, &mut buffer),
        24 => cbc::Decryptor::<aes::Aes192>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .decrypt_padded_b2b::<Pkcs7>(ciphertext, &mut buffer),
        _ => cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv)
            .map_err(|_| CryptoError::CryptographicOperationFailed)?
            .decrypt_padded_b2b::<Pkcs7>(ciphertext, &mut buffer),
    }
    .map_err(|_| CryptoError::CryptographicOperationFailed)?;
    Ok(plaintext.to_vec())
}

/// AES-GCM without associated data, returning ciphertext followed by the 16-byte tag.
///
/// Port of the `AES.GCM.seal` branch of `HuaweiTransactionCrypto.crypt`; spec:
/// `CryptoUtils.encryptAES_GCM_NoPad` (`util/CryptoUtils.java`). CryptoKit accepts a 12- or
/// 16-byte nonce, and both are supported here.
///
/// # Errors
///
/// [`CryptoError::InvalidKeyLength`], [`CryptoError::InvalidIvLength`] or
/// [`CryptoError::CryptographicOperationFailed`].
pub fn aes_gcm_encrypt(key: &[u8], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    match (key.len(), iv.len()) {
        (16, 12) => gcm_encrypt::<Aes128Gcm>(key, iv, plaintext),
        (24, 12) => gcm_encrypt::<AesGcm<aes::Aes192, U12>>(key, iv, plaintext),
        (32, 12) => gcm_encrypt::<Aes256Gcm>(key, iv, plaintext),
        (16, 16) => gcm_encrypt::<AesGcm<aes::Aes128, U16>>(key, iv, plaintext),
        (24, 16) => gcm_encrypt::<AesGcm<aes::Aes192, U16>>(key, iv, plaintext),
        (32, 16) => gcm_encrypt::<AesGcm<aes::Aes256, U16>>(key, iv, plaintext),
        (16 | 24 | 32, _) => Err(CryptoError::InvalidIvLength),
        _ => Err(CryptoError::InvalidKeyLength),
    }
}

/// AES-GCM decryption of ciphertext followed by the 16-byte tag.
///
/// # Errors
///
/// [`CryptoError::InvalidKeyLength`], [`CryptoError::InvalidIvLength`] or
/// [`CryptoError::CryptographicOperationFailed`] when the tag does not authenticate the
/// ciphertext. A failed tag never yields plaintext.
pub fn aes_gcm_decrypt(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if ciphertext.len() < GCM_TAG_SIZE {
        return Err(CryptoError::CryptographicOperationFailed);
    }
    match (key.len(), iv.len()) {
        (16, 12) => gcm_decrypt::<Aes128Gcm>(key, iv, ciphertext),
        (24, 12) => gcm_decrypt::<AesGcm<aes::Aes192, U12>>(key, iv, ciphertext),
        (32, 12) => gcm_decrypt::<Aes256Gcm>(key, iv, ciphertext),
        (16, 16) => gcm_decrypt::<AesGcm<aes::Aes128, U16>>(key, iv, ciphertext),
        (24, 16) => gcm_decrypt::<AesGcm<aes::Aes192, U16>>(key, iv, ciphertext),
        (32, 16) => gcm_decrypt::<AesGcm<aes::Aes256, U16>>(key, iv, ciphertext),
        (16 | 24 | 32, _) => Err(CryptoError::InvalidIvLength),
        _ => Err(CryptoError::InvalidKeyLength),
    }
}

/// CBC or GCM selection, mirroring the order of the Swift guards.
fn crypt(
    input: &[u8],
    key: &[u8],
    method: u8,
    iv: &[u8],
    operation: Operation,
) -> Result<Vec<u8>, CryptoError> {
    match method {
        METHOD_AES_CBC => {}
        METHOD_AES_GCM => {}
        other => return Err(CryptoError::UnsupportedEncryptionMethod(other)),
    }
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(CryptoError::InvalidKeyLength);
    }
    if method == METHOD_AES_GCM {
        if !matches!(iv.len(), 12 | 16) {
            return Err(CryptoError::InvalidIvLength);
        }
    } else if iv.len() != AES_BLOCK_SIZE {
        return Err(CryptoError::InvalidIvLength);
    }
    match (operation, method) {
        (Operation::Encrypt, METHOD_AES_CBC) => aes_cbc_encrypt(key, iv, input),
        (Operation::Decrypt, METHOD_AES_CBC) => aes_cbc_decrypt(key, iv, input),
        (Operation::Encrypt, _) => aes_gcm_encrypt(key, iv, input),
        (Operation::Decrypt, _) => aes_gcm_decrypt(key, iv, input),
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Encrypt,
    Decrypt,
}

fn gcm_encrypt<C>(key: &[u8], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError>
where
    C: AeadKeyInit + Aead,
    for<'a> aes_gcm::aead::Nonce<C>: TryFrom<&'a [u8]>,
{
    let cipher = C::new_from_slice(key).map_err(|_| CryptoError::InvalidKeyLength)?;
    let nonce =
        aes_gcm::aead::Nonce::<C>::try_from(iv).map_err(|_| CryptoError::InvalidIvLength)?;
    cipher
        .encrypt(&nonce, plaintext)
        .map_err(|_| CryptoError::CryptographicOperationFailed)
}

fn gcm_decrypt<C>(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError>
where
    C: AeadKeyInit + Aead,
    for<'a> aes_gcm::aead::Nonce<C>: TryFrom<&'a [u8]>,
{
    let cipher = C::new_from_slice(key).map_err(|_| CryptoError::InvalidKeyLength)?;
    let nonce =
        aes_gcm::aead::Nonce::<C>::try_from(iv).map_err(|_| CryptoError::InvalidIvLength)?;
    cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| CryptoError::CryptographicOperationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_known_abc_vector() {
        assert_eq!(
            hex::encode(sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex::encode(sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hmac_sha256_matches_rfc_4231_case_one() {
        assert_eq!(
            hex::encode(hmac_sha256(&[0x0b; 20], b"Hi There").expect("hmac")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn pbkdf2_hmac_sha256_matches_the_reference_vectors() {
        assert_eq!(
            hex::encode(pbkdf2_hmac_sha256(b"password", b"salt", 1, 20).expect("pbkdf2")),
            "120fb6cffcf8b32c43e7225256c4f837a86548c9"
        );
        assert_eq!(
            hex::encode(pbkdf2_hmac_sha256(b"password", b"salt", 2, 20).expect("pbkdf2")),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8e"
        );
        assert_eq!(
            pbkdf2_hmac_sha256(b"password", b"salt", 0, 20),
            Err(CryptoError::InvalidPbkdf2Parameters)
        );
    }

    #[test]
    fn hkdf_sha256_matches_rfc_5869_case_one() {
        let ikm = [0x0b; 22];
        let salt: Vec<u8> = (0..13).collect();
        let info: Vec<u8> = (0xf0..=0xf9).collect();
        let output = hkdf_sha256(&ikm, Some(&salt), &info, 42).expect("hkdf");
        assert_eq!(
            hex::encode(&*output),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    #[test]
    fn constant_time_eq_is_length_aware() {
        assert!(constant_time_eq(b"same", b"same"));
        assert!(!constant_time_eq(b"same", b"samf"));
        assert!(!constant_time_eq(b"same", b"same!"));
    }

    #[test]
    fn key_types_redact_their_bytes() {
        let key = SessionKey::new(vec![0x42; 16]);
        let token = AuthToken::new(vec![0x24; 32]);
        assert!(!format!("{key:?}").contains("4242"));
        assert!(format!("{key:?}").contains("<redacted, 16 bytes>"));
        assert!(!format!("{token:?}").contains("2424"));
        assert!(token.has_valid_length());
        assert!(!AuthToken::new(vec![0_u8; 17]).has_valid_length());
        assert!(key.ct_eq(&SessionKey::new(vec![0x42; 16])));
        assert!(!key.ct_eq(&SessionKey::new(vec![0x42; 15])));
    }

    #[test]
    fn cbc_round_trips_every_key_length() {
        for key_length in [16_usize, 24, 32] {
            let key = vec![0x11; key_length];
            let iv = [0x22; 16];
            let ciphertext = aes_cbc_encrypt(&key, &iv, b"hello").expect("encrypt");
            assert_eq!(ciphertext.len(), 16);
            assert_eq!(
                aes_cbc_decrypt(&key, &iv, &ciphertext).expect("decrypt"),
                b"hello"
            );
        }
    }

    #[test]
    fn gcm_round_trips_twelve_and_sixteen_byte_nonces() {
        for iv_length in [12_usize, 16] {
            let key = [0x33; 16];
            let iv = vec![0x44; iv_length];
            let ciphertext = aes_gcm_encrypt(&key, &iv, b"account").expect("encrypt");
            assert_eq!(ciphertext.len(), b"account".len() + GCM_TAG_SIZE);
            assert_eq!(
                aes_gcm_decrypt(&key, &iv, &ciphertext).expect("decrypt"),
                b"account"
            );
        }
    }

    #[test]
    fn gcm_rejects_a_tampered_tag() {
        let key = [0_u8; 16];
        let iv = [0_u8; 12];
        let mut ciphertext = aes_gcm_encrypt(&key, &iv, b"").expect("encrypt");
        assert_eq!(hex::encode(&ciphertext), "58e2fccefa7e3061367f1d57a4e7455a");
        ciphertext[0] ^= 0x01;
        assert_eq!(
            aes_gcm_decrypt(&key, &iv, &ciphertext),
            Err(CryptoError::CryptographicOperationFailed)
        );
    }
}
