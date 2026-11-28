//! Tamper tests and round-trip properties for the crypto primitives and the envelope.
//!
//! These complement the fixtures: a fixture proves the port matches Swift for one vector, these
//! prove that authentication failures never yield plaintext and that padding round-trips for
//! arbitrary lengths.

use huabridge_proto::crypto::envelope::{
    EnvelopeError, TAG_CIPHERTEXT, TAG_INITIAL_VECTOR, decrypt_envelope, encrypt_envelope,
};
use huabridge_proto::crypto::primitives::{
    self, CryptoError, METHOD_AES_CBC, METHOD_AES_GCM, aes_cbc_decrypt, aes_cbc_encrypt,
    aes_gcm_decrypt, aes_gcm_encrypt,
};
use huabridge_proto::tlv::{Tlv, TlvField};
use proptest::prelude::*;

#[test]
fn gcm_rejects_a_flipped_ciphertext_byte() {
    let key = [0x11; 16];
    let iv = [0x22; 12];
    let mut ciphertext = aes_gcm_encrypt(&key, &iv, b"account").expect("encrypt");
    ciphertext[0] ^= 0x01;
    assert_eq!(
        aes_gcm_decrypt(&key, &iv, &ciphertext),
        Err(CryptoError::CryptographicOperationFailed)
    );
}

#[test]
fn gcm_rejects_a_flipped_tag_byte() {
    let key = [0x11; 16];
    let iv = [0x22; 12];
    let mut ciphertext = aes_gcm_encrypt(&key, &iv, b"account").expect("encrypt");
    let last = ciphertext.len() - 1;
    ciphertext[last] ^= 0x80;
    assert_eq!(
        aes_gcm_decrypt(&key, &iv, &ciphertext),
        Err(CryptoError::CryptographicOperationFailed)
    );
}

#[test]
fn gcm_rejects_a_flipped_iv_byte() {
    let key = [0x11; 16];
    let iv = [0x22; 12];
    let ciphertext = aes_gcm_encrypt(&key, &iv, b"account").expect("encrypt");
    let mut other_iv = iv;
    other_iv[3] ^= 0x01;
    assert_eq!(
        aes_gcm_decrypt(&key, &other_iv, &ciphertext),
        Err(CryptoError::CryptographicOperationFailed)
    );
}

#[test]
fn gcm_rejects_a_short_ciphertext() {
    let key = [0x11; 16];
    let iv = [0x22; 12];
    assert_eq!(
        aes_gcm_decrypt(&key, &iv, &[0_u8; 15]),
        Err(CryptoError::CryptographicOperationFailed)
    );
}

#[test]
fn cbc_rejects_corrupted_pkcs7_padding() {
    let key = [0x11; 16];
    let iv = [0x22; 16];
    let mut ciphertext = aes_cbc_encrypt(&key, &iv, b"account").expect("encrypt");
    let last = ciphertext.len() - 1;
    ciphertext[last] ^= 0xff;
    assert_eq!(
        aes_cbc_decrypt(&key, &iv, &ciphertext),
        Err(CryptoError::CryptographicOperationFailed)
    );
}

#[test]
fn envelope_rejects_tampering_with_ciphertext_and_iv() {
    let key = [0x31; 16];
    let iv = [0x42; 16];
    let plaintext = Tlv::encode(&[
        TlvField::new(0x01, vec![0x7f, 0x00]),
        TlvField::new(0x02, b"account".to_vec()),
    ]);
    let envelope =
        encrypt_envelope(&plaintext, &key, METHOD_AES_GCM, &iv).expect("encrypt envelope");

    let mut tampered = Tlv::parse(&envelope).expect("envelope is TLV");
    let ciphertext = tampered
        .first(TAG_CIPHERTEXT)
        .expect("ciphertext tag")
        .to_vec();
    let mut flipped = ciphertext;
    flipped[0] ^= 0x01;
    let fields: Vec<TlvField> = tampered
        .fields()
        .iter()
        .map(|field| {
            if field.tag == TAG_CIPHERTEXT {
                TlvField::new(field.tag, flipped.clone())
            } else {
                field.clone()
            }
        })
        .collect();
    assert_eq!(
        decrypt_envelope(&Tlv::encode(&fields), &key, METHOD_AES_GCM),
        Err(EnvelopeError::Crypto(
            CryptoError::CryptographicOperationFailed
        ))
    );

    let fields: Vec<TlvField> = tampered
        .fields()
        .iter()
        .map(|field| {
            if field.tag == TAG_INITIAL_VECTOR {
                let mut changed = field.value.clone();
                changed[0] ^= 0x01;
                TlvField::new(field.tag, changed)
            } else {
                field.clone()
            }
        })
        .collect();
    tampered = Tlv::from_fields(fields);
    assert_eq!(
        decrypt_envelope(&Tlv::encode(tampered.fields()), &key, METHOD_AES_GCM),
        Err(EnvelopeError::Crypto(
            CryptoError::CryptographicOperationFailed
        ))
    );
}

#[test]
fn cbc_padding_round_trips_for_every_block_boundary() {
    let key = [0x55; 16];
    let iv = [0x66; 16];
    for length in 0..=64 {
        let plaintext: Vec<u8> = (0..length).map(|index| index as u8).collect();
        let ciphertext = aes_cbc_encrypt(&key, &iv, &plaintext).expect("encrypt");
        assert_eq!(ciphertext.len() % 16, 0);
        assert_eq!(
            aes_cbc_decrypt(&key, &iv, &ciphertext).expect("decrypt"),
            plaintext
        );
    }
}

proptest! {
    #[test]
    fn cbc_round_trips_arbitrary_plaintext(plaintext in proptest::collection::vec(any::<u8>(), 0..512)) {
        let key = [0x77; 32];
        let iv = [0x88; 16];
        let ciphertext = aes_cbc_encrypt(&key, &iv, &plaintext).expect("encrypt");
        prop_assert_eq!(aes_cbc_decrypt(&key, &iv, &ciphertext).expect("decrypt"), plaintext);
    }

    #[test]
    fn gcm_round_trips_arbitrary_plaintext_with_both_nonce_sizes(
        plaintext in proptest::collection::vec(any::<u8>(), 0..512),
        nonce_length in prop_oneof![Just(12_usize), Just(16_usize)],
    ) {
        let key = [0x99; 24];
        let iv: Vec<u8> = (0..nonce_length).map(|index| index as u8).collect();
        let ciphertext = aes_gcm_encrypt(&key, &iv, &plaintext).expect("encrypt");
        prop_assert_eq!(ciphertext.len(), plaintext.len() + 16);
        prop_assert_eq!(aes_gcm_decrypt(&key, &iv, &ciphertext).expect("decrypt"), plaintext);
    }

    #[test]
    fn envelope_round_trips_arbitrary_plaintext(plaintext in proptest::collection::vec(any::<u8>(), 0..512)) {
        let key = [0xab; 16];
        let iv = [0xcd; 12];
        let envelope = encrypt_envelope(&plaintext, &key, METHOD_AES_GCM, &iv).expect("encrypt");
        prop_assert_eq!(decrypt_envelope(&envelope, &key, METHOD_AES_GCM).expect("decrypt"), plaintext);
    }
}

#[test]
fn method_dispatch_checks_the_method_before_the_key() {
    assert_eq!(
        primitives::encrypt(b"x", &[0x01, 0x02], 0x05, &[0x00; 16]),
        Err(CryptoError::UnsupportedEncryptionMethod(0x05))
    );
    assert_eq!(
        primitives::encrypt(b"x", &[0x01, 0x02], METHOD_AES_CBC, &[0x00; 16]),
        Err(CryptoError::InvalidKeyLength)
    );
    assert_eq!(
        primitives::encrypt(b"x", &[0x01; 16], METHOD_AES_CBC, &[0x00; 15]),
        Err(CryptoError::InvalidIvLength)
    );
    assert_eq!(
        primitives::encrypt(b"x", &[0x01; 16], METHOD_AES_GCM, &[0x00; 13]),
        Err(CryptoError::InvalidIvLength)
    );
}
