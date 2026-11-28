//! Credential slots, the storage trait and the account-scoped credential lifecycle.
//!
//! Port of `HuaweiCredentialSlot`, `HuaweiCredentialStore`, `HuaweiClientIdentity` and
//! `HuaweiCredentialLifecycle` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`), plus the
//! `clientIdentity`/`saveClientIdentity` extension on the store. The record format is the one
//! `FileHuaweiCredentialStore` writes (`fixtures/credentials/file-store.json`) and the auth
//! fixtures record (`fixtures/auth/*.json`, `credentialEvents`):
//!
//! ```json
//! {"version":1,"accountFingerprint":"<sha256 hex>","credential":"<base64>",
//!  "authenticationMode":{"path":"hiChain","supportType":4,"authenticationMode":4}}
//! ```
//!
//! The record codec, the fingerprint and every pending/persistent rule live here rather than in
//! `huabridge-store`, so the session can run without a database (a deliberate layering choice; the
//! store implements only the byte-level [`CredentialStore`]).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::codec::account::is_valid_account_id;
use huabridge_proto::crypto::primitives::{self, AuthToken};
use huabridge_proto::crypto::random::{RandomError, SecureRandom};

/// Prefix every synthetic client address starts with (`FF:FF:FF:xx:xx:xx`).
pub const CLIENT_ADDRESS_PREFIX: &str = "FF:FF:FF:";
/// Length of the synthetic client serial, in ASCII hex bytes.
pub const CLIENT_SERIAL_LENGTH: usize = 6;
/// Length of the synthetic Android ID, in ASCII hex bytes.
pub const CLIENT_ANDROID_ID_LENGTH: usize = 32;
/// Length of the random suffix the synthetic address ends with.
const CLIENT_ADDRESS_SUFFIX_LENGTH: usize = 3;

/// The record format version this crate writes.
pub const CREDENTIAL_RECORD_VERSION: u32 = 1;

/// One credential record slot.
///
/// Port of `HuaweiCredentialSlot` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// The string values are part of the on-disk format
/// (`~/.config/huabridge/credentials.json`, documented in `docs/fit4-connection-flow.md`), so
/// they must not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CredentialSlot {
    /// Synthetic client identity: address, serial and HiChain self auth id.
    ClientIdentity,
    /// The verified authToken, promoted only after the op-2 peer proofs succeed.
    PersistentAuthCredential,
    /// The authToken saved right after op 1, before op 2 completes.
    PendingAuthCredential,
    /// The peer's own recorded identity.
    PeerAuthIdentity,
}

impl CredentialSlot {
    /// Every slot.
    pub const ALL: [CredentialSlot; 4] = [
        CredentialSlot::ClientIdentity,
        CredentialSlot::PersistentAuthCredential,
        CredentialSlot::PendingAuthCredential,
        CredentialSlot::PeerAuthIdentity,
    ];

    /// On-disk slot name, matching the Swift `rawValue`.
    pub fn as_str(self) -> &'static str {
        match self {
            CredentialSlot::ClientIdentity => "client-identity",
            CredentialSlot::PersistentAuthCredential => "persistent-auth-credential",
            CredentialSlot::PendingAuthCredential => "pending-auth-credential",
            CredentialSlot::PeerAuthIdentity => "peer-auth-identity",
        }
    }

    /// Parses an on-disk slot name.
    pub fn parse_name(name: &str) -> Option<CredentialSlot> {
        CredentialSlot::ALL
            .into_iter()
            .find(|slot| slot.as_str() == name)
    }
}

/// Storage for credential records, keyed by slot and an optional device address.
///
/// Port of `HuaweiCredentialStore` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// `device_address` is `None` for global records and `Some("AA:BB:CC:DD:EE:FF")` for per-watch
/// records. Credential values are opaque bytes; callers never log them.
pub trait CredentialStore: Send + Sync {
    /// Reads a record; `None` when it is absent.
    fn read(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<Option<Vec<u8>>, CredentialError>;

    /// Writes or replaces a record.
    fn write(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialError>;

    /// Deletes a record; deleting an absent record is not an error.
    fn delete(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialError>;

    /// Copies the whole store aside before a stale pairing is retired.
    ///
    /// Returns the backup's file name when the store made one, or `None` when it has nothing to
    /// back up or no file to copy. The default is a no-op so an in-memory store can run without
    /// implementing backups; the file store writes a mode-0600 sibling of the credential file.
    ///
    /// # Errors
    ///
    /// Any store failure. The caller aborts without deleting anything.
    fn backup(&self, _label: &str) -> Result<Option<String>, CredentialError> {
        Ok(None)
    }
}

/// Errors from a credential store.
///
/// Port of `HuaweiCredentialStoreError` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// The lifecycle mistakes live in [`CredentialLifecycleError`], as in Swift.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum CredentialError {
    /// The stored record belongs to a different configured Huawei account.
    #[error("the stored credential belongs to a different Huawei account")]
    AccountMismatch,
    /// A record exists but is malformed.
    #[error("the stored credential record is malformed")]
    InvalidRecord,
    /// The store could not read or write its backing file.
    #[error("credential store failure: {0}")]
    Storage(String),
    /// Reserved for stores that cannot implement an operation yet.
    #[error("not implemented yet: {0}")]
    Unimplemented(&'static str),
}

/// A credential lifecycle rule was violated.
///
/// Port of `HuaweiCredentialLifecycleError`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). The descriptions match the Swift
/// `errorDescription` strings.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum CredentialLifecycleError {
    /// The stored credential belongs to a different configured Huawei account.
    #[error(
        "The stored Huawei credential belongs to a different configured account; reconnect stopped."
    )]
    AccountMismatch,
    /// A verified credential exists, so a bind must not start.
    #[error(
        "A verified Huawei credential already exists; use reconnect instead of starting another bind."
    )]
    CredentialAlreadyVerified,
    /// The verified credential predates the authentication-mode record.
    #[error(
        "The verified Huawei credential has no recorded authentication mode; reconnect stopped."
    )]
    AuthenticationModeUnavailable,
    /// The watch negotiates a different mode than the stored credential.
    #[error(
        "The watch selected a different Huawei authentication mode than the stored credential; reconnect stopped."
    )]
    CredentialModeMismatch,
    /// The evidence cannot promote a credential registered through this mode.
    #[error(
        "The evidence cannot promote a credential registered through this authentication mode."
    )]
    PromotionEvidenceDoesNotMatchMode,
    /// An interrupted registration is still pending, so no new bind starts.
    #[error("An interrupted Huawei credential registration is pending; no new bind was started.")]
    PendingCredentialExists,
    /// There is no pending record to promote.
    #[error("There is no matching pending Huawei credential to promote.")]
    NoPendingCredential,
    /// A stored record is not a version-1 credential record.
    #[error("A stored Huawei credential record is malformed; no pairing action was attempted.")]
    InvalidRecord,
    /// The saved client identity does not satisfy the synthetic-address rules.
    #[error("The saved Huawei client identity is malformed; no pairing action was attempted.")]
    InvalidClientIdentity,
    /// The account id is not 1–64 ASCII decimal digits.
    #[error("not a valid Huawei account ID")]
    InvalidAccountID,
    /// The store failed.
    #[error(transparent)]
    Store(#[from] CredentialError),
    /// The random source failed.
    #[error(transparent)]
    Random(#[from] RandomError),
}

/// The proof that lets a pending credential become the verified one.
///
/// Port of `HuaweiCredentialPromotionEvidence`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). Only the classic HiChain op-2
/// exchange produces it, and only after both peer proofs verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotionEvidence {
    /// The classic shared-HiChain bind exchange completed after both peer proofs were verified.
    ClassicHiChainBindProofsVerified,
}

/// The synthetic identity this host presents to the watch.
///
/// Port of `HuaweiClientIdentity` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// Encoded with the Swift property names, so a file written by either implementation decodes in
/// the other.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientIdentity {
    /// `FF:FF:FF:xx:xx:xx`, the address Gadgetbridge pretends to be bonded to.
    #[serde(rename = "syntheticAddress")]
    pub synthetic_address: String,
    /// The six ASCII hex digits that follow the prefix.
    pub serial: String,
    /// 32 uppercase hex ASCII bytes used as the HiChain self auth id.
    #[serde(rename = "androidID")]
    pub android_id: String,
}

impl std::fmt::Debug for ClientIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClientIdentity")
            .field("synthetic_address", &"<redacted>")
            .field("serial", &"<redacted>")
            .field("android_id", &"<redacted>")
            .finish()
    }
}

impl ClientIdentity {
    /// Draws a fresh identity from `random`.
    ///
    /// Port of `HuaweiClientIdentity.generate()`; the 3-byte address suffix and the 16-byte
    /// Android ID are drawn in that order, as Swift does.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidClientIdentity`] when the source returns the wrong
    /// length, and [`CredentialLifecycleError::Random`] when it fails.
    pub fn generate(random: &dyn SecureRandom) -> Result<Self, CredentialLifecycleError> {
        let suffix = random.bytes(CLIENT_ADDRESS_SUFFIX_LENGTH)?;
        let android_id = random.bytes(16)?;
        Self::make(&suffix, &android_id)
    }

    /// Builds an identity from its random parts.
    ///
    /// Port of `HuaweiClientIdentity.make(addressSuffix:androidIDBytes:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidClientIdentity`] when the suffix is not three bytes or
    /// the Android ID is not sixteen.
    pub fn make(
        address_suffix: &[u8],
        android_id: &[u8],
    ) -> Result<Self, CredentialLifecycleError> {
        if address_suffix.len() != CLIENT_ADDRESS_SUFFIX_LENGTH || android_id.len() != 16 {
            return Err(CredentialLifecycleError::InvalidClientIdentity);
        }
        let suffix = hex_upper(address_suffix);
        let address = format!("{CLIENT_ADDRESS_PREFIX}{}", colon_separated(address_suffix));
        Ok(Self {
            synthetic_address: address,
            serial: suffix,
            android_id: hex_upper(android_id),
        })
    }

    /// The `01/33` device UUID: the Android ID's ASCII bytes.
    ///
    /// Port of `HuaweiClientIdentity.securityNegotiationUUID`.
    #[must_use]
    pub fn security_negotiation_uuid(&self) -> Vec<u8> {
        self.android_id.clone().into_bytes()
    }

    /// The HiChain self auth id, the same 32 ASCII bytes.
    #[must_use]
    pub fn self_auth_id(&self) -> Vec<u8> {
        self.android_id.clone().into_bytes()
    }

    /// The `01/0e` bond address: the synthetic Bluetooth address as ASCII.
    ///
    /// Port of `HuaweiClientIdentity.bondAddress`.
    #[must_use]
    pub fn bond_address(&self) -> Vec<u8> {
        self.synthetic_address.clone().into_bytes()
    }

    /// The `01/0e` bond serial as ASCII.
    ///
    /// Port of `HuaweiClientIdentity.bondSerial`.
    #[must_use]
    pub fn bond_serial(&self) -> Vec<u8> {
        self.serial.clone().into_bytes()
    }

    /// Checks the shape and the serial/address agreement.
    ///
    /// Port of `HuaweiClientIdentity.validate()`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidClientIdentity`] when any rule fails.
    pub fn validate(&self) -> Result<(), CredentialLifecycleError> {
        let address = self.synthetic_address.as_bytes();
        let serial = self.serial.as_bytes();
        let android = self.android_id.as_bytes();
        let uppercase_hex = |byte: &u8| byte.is_ascii_digit() || matches!(byte, b'A'..=b'F');
        let valid = address.len() == 17
            && self.synthetic_address.starts_with(CLIENT_ADDRESS_PREFIX)
            && serial.len() == CLIENT_SERIAL_LENGTH
            && android.len() == CLIENT_ANDROID_ID_LENGTH
            && serial.iter().chain(android).all(uppercase_hex)
            && self.serial == self.synthetic_address[9..].replace(':', "");
        if valid {
            Ok(())
        } else {
            Err(CredentialLifecycleError::InvalidClientIdentity)
        }
    }
}

/// Account-scoped credential lifecycle over the injected store.
///
/// Port of `HuaweiCredentialLifecycle` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// Verified credentials are never overwritten at bind start; a pending record survives an
/// interruption until it is explicitly promoted.
pub struct CredentialLifecycle<'a> {
    store: &'a dyn CredentialStore,
}

impl<'a> CredentialLifecycle<'a> {
    /// Wraps a credential store.
    #[must_use]
    pub fn new(store: &'a dyn CredentialStore) -> Self {
        Self { store }
    }

    /// The verified auth token, or `None` when this watch has none.
    ///
    /// Port of `verifiedCredential(accountID:deviceAddress:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::AccountMismatch`] when the record belongs to another account,
    /// [`CredentialLifecycleError::InvalidRecord`] for a malformed record, or a store failure.
    pub fn verified_credential(
        &self,
        account_id: &str,
        device_address: Option<&str>,
    ) -> Result<Option<AuthToken>, CredentialLifecycleError> {
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PersistentAuthCredential, device_address)?
        else {
            return Ok(None);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        Ok(Some(AuthToken::new(record.credential)))
    }

    /// Registers a fresh credential as pending.
    ///
    /// Port of `beginRegistration(credential:accountID:deviceAddress:authenticationMode:)`. Called
    /// the moment HiChain op 1 yields the auth token, before the next message is sent.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidRecord`] for an empty credential,
    /// [`CredentialLifecycleError::AccountMismatch`] when an existing verified record belongs to
    /// another account, [`CredentialLifecycleError::CredentialAlreadyVerified`] when one exists at
    /// all, [`CredentialLifecycleError::PendingCredentialExists`] for an interrupted registration,
    /// or a store failure.
    pub fn begin_registration(
        &self,
        credential: &AuthToken,
        account_id: &str,
        device_address: Option<&str>,
        authentication_mode: Option<&AuthenticationMode>,
    ) -> Result<(), CredentialLifecycleError> {
        if credential.is_empty() {
            return Err(CredentialLifecycleError::InvalidRecord);
        }
        let fingerprint = fingerprint(account_id)?;
        if let Some(encoded) = self
            .store
            .read(CredentialSlot::PersistentAuthCredential, device_address)?
        {
            let verified = decode_record(&encoded)?;
            if verified.account_fingerprint != fingerprint {
                return Err(CredentialLifecycleError::AccountMismatch);
            }
            return Err(CredentialLifecycleError::CredentialAlreadyVerified);
        }
        if self
            .store
            .read(CredentialSlot::PendingAuthCredential, device_address)?
            .is_some()
        {
            return Err(CredentialLifecycleError::PendingCredentialExists);
        }
        let record = CredentialRecord {
            version: CREDENTIAL_RECORD_VERSION,
            account_fingerprint: fingerprint,
            credential: credential.as_bytes().to_vec(),
            authentication_mode: authentication_mode.copied(),
        };
        self.store.write(
            CredentialSlot::PendingAuthCredential,
            device_address,
            &record.encode()?,
        )?;
        Ok(())
    }

    /// Replaces the credential inside an existing pending record.
    ///
    /// Port of `replacePending(credential:accountID:deviceAddress:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::NoPendingCredential`] without a pending record,
    /// [`CredentialLifecycleError::AccountMismatch`] for another account, or a store failure.
    pub fn replace_pending(
        &self,
        credential: &AuthToken,
        account_id: &str,
        device_address: Option<&str>,
    ) -> Result<(), CredentialLifecycleError> {
        if credential.is_empty() {
            return Err(CredentialLifecycleError::NoPendingCredential);
        }
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PendingAuthCredential, device_address)?
        else {
            return Err(CredentialLifecycleError::NoPendingCredential);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        let updated = CredentialRecord {
            version: record.version,
            account_fingerprint: record.account_fingerprint,
            credential: credential.as_bytes().to_vec(),
            authentication_mode: record.authentication_mode,
        };
        self.store.write(
            CredentialSlot::PendingAuthCredential,
            device_address,
            &updated.encode()?,
        )?;
        Ok(())
    }

    /// Promotes the pending credential to the verified one and deletes the pending record.
    ///
    /// Port of `promotePending(accountID:deviceAddress:evidence:)`. Only called after
    /// [`PromotionEvidence::ClassicHiChainBindProofsVerified`].
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::NoPendingCredential`],
    /// [`CredentialLifecycleError::AccountMismatch`],
    /// [`CredentialLifecycleError::PromotionEvidenceDoesNotMatchMode`] for a non-HiChain record,
    /// [`CredentialLifecycleError::CredentialAlreadyVerified`], or a store failure.
    pub fn promote_pending(
        &self,
        account_id: &str,
        device_address: Option<&str>,
        evidence: PromotionEvidence,
    ) -> Result<AuthToken, CredentialLifecycleError> {
        let _ = evidence;
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PendingAuthCredential, device_address)?
        else {
            return Err(CredentialLifecycleError::NoPendingCredential);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        if record.authentication_mode.map(|mode| mode.path) != Some(AuthPath::HiChain) {
            return Err(CredentialLifecycleError::PromotionEvidenceDoesNotMatchMode);
        }
        if let Some(encoded_verified) = self
            .store
            .read(CredentialSlot::PersistentAuthCredential, device_address)?
        {
            let verified = decode_record(&encoded_verified)?;
            if verified.account_fingerprint != record.account_fingerprint {
                return Err(CredentialLifecycleError::AccountMismatch);
            }
            return Err(CredentialLifecycleError::CredentialAlreadyVerified);
        }
        self.store.write(
            CredentialSlot::PersistentAuthCredential,
            device_address,
            &encoded,
        )?;
        self.store
            .delete(CredentialSlot::PendingAuthCredential, device_address)?;
        Ok(AuthToken::new(record.credential))
    }

    /// Removes the verified and pending auth credentials for one watch.
    ///
    /// Used only by the stale-pairing recovery in `pair`, after the store has been backed up: a
    /// watch that no longer accepts the stored token must be able to start a first bind, and a
    /// first bind refuses while either auth record exists. The client identity and every other
    /// device's records stay untouched. Unlike [`Self::promote_pending`] this is not part of the
    /// Swift credential lifecycle; it is the Rust recovery path requested in
    /// `docs/fit4-connection-flow.md`.
    ///
    /// # Errors
    ///
    /// A store failure while deleting either slot.
    pub fn retire_verified(
        &self,
        device_address: Option<&str>,
    ) -> Result<(), CredentialLifecycleError> {
        self.store
            .delete(CredentialSlot::PersistentAuthCredential, device_address)?;
        self.store
            .delete(CredentialSlot::PendingAuthCredential, device_address)?;
        Ok(())
    }

    /// The pending auth token, or `None`.
    ///
    /// Port of `pendingCredential(accountID:deviceAddress:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::AccountMismatch`] or a store failure.
    pub fn pending_credential(
        &self,
        account_id: &str,
        device_address: Option<&str>,
    ) -> Result<Option<AuthToken>, CredentialLifecycleError> {
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PendingAuthCredential, device_address)?
        else {
            return Ok(None);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        Ok(Some(AuthToken::new(record.credential)))
    }

    /// The mode the pending credential was registered with.
    ///
    /// Port of `pendingAuthenticationMode(accountID:deviceAddress:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::AccountMismatch`] or a store failure.
    pub fn pending_authentication_mode(
        &self,
        account_id: &str,
        device_address: Option<&str>,
    ) -> Result<Option<AuthenticationMode>, CredentialLifecycleError> {
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PendingAuthCredential, device_address)?
        else {
            return Ok(None);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        Ok(record.authentication_mode)
    }

    /// The mode the verified credential was registered with.
    ///
    /// Port of `verifiedAuthenticationMode(accountID:deviceAddress:)`.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::AccountMismatch`] or a store failure.
    pub fn verified_authentication_mode(
        &self,
        account_id: &str,
        device_address: Option<&str>,
    ) -> Result<Option<AuthenticationMode>, CredentialLifecycleError> {
        let Some(encoded) = self
            .store
            .read(CredentialSlot::PersistentAuthCredential, device_address)?
        else {
            return Ok(None);
        };
        let record = decode_record(&encoded)?;
        self.check_account(&record, account_id)?;
        Ok(record.authentication_mode)
    }

    /// The stored client identity, if any.
    ///
    /// Port of the `clientIdentity(deviceAddress:)` store extension.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidClientIdentity`] for a malformed record, or a store
    /// failure.
    pub fn client_identity(
        &self,
        device_address: Option<&str>,
    ) -> Result<Option<ClientIdentity>, CredentialLifecycleError> {
        let Some(data) = self
            .store
            .read(CredentialSlot::ClientIdentity, device_address)?
        else {
            return Ok(None);
        };
        let identity: ClientIdentity = serde_json::from_slice(&data)
            .map_err(|_| CredentialLifecycleError::InvalidClientIdentity)?;
        identity.validate()?;
        Ok(Some(identity))
    }

    /// Saves a validated client identity.
    ///
    /// Port of the `saveClientIdentity(_:deviceAddress:)` store extension.
    ///
    /// # Errors
    ///
    /// [`CredentialLifecycleError::InvalidClientIdentity`] or a store failure.
    pub fn save_client_identity(
        &self,
        identity: &ClientIdentity,
        device_address: Option<&str>,
    ) -> Result<(), CredentialLifecycleError> {
        identity.validate()?;
        let data = serde_json::to_vec(identity)
            .map_err(|_| CredentialLifecycleError::InvalidClientIdentity)?;
        self.store
            .write(CredentialSlot::ClientIdentity, device_address, &data)?;
        Ok(())
    }

    /// The stored client identity, or a freshly generated and saved one.
    ///
    /// Port of the branch in `WatchConnection.open` (`macos/Sources/HuaweiFitCLI/WatchConnection.swift`).
    ///
    /// # Errors
    ///
    /// As [`Self::client_identity`], [`Self::save_client_identity`] and
    /// [`ClientIdentity::generate`].
    pub fn ensure_client_identity(
        &self,
        device_address: Option<&str>,
        random: &dyn SecureRandom,
    ) -> Result<ClientIdentity, CredentialLifecycleError> {
        if let Some(identity) = self.client_identity(device_address)? {
            return Ok(identity);
        }
        let identity = ClientIdentity::generate(random)?;
        self.save_client_identity(&identity, device_address)?;
        Ok(identity)
    }

    /// Rejects a record written for another configured account.
    fn check_account(
        &self,
        record: &CredentialRecord,
        account_id: &str,
    ) -> Result<(), CredentialLifecycleError> {
        if record.account_fingerprint == fingerprint(account_id)? {
            Ok(())
        } else {
            Err(CredentialLifecycleError::AccountMismatch)
        }
    }
}

/// The stored credential record.
///
/// Port of the private `HuaweiCredentialRecord` (`HuaweiCredentials.swift`). Swift encodes
/// `credential: Data` as standard base64 and omits a `nil` authentication mode.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CredentialRecord {
    version: u32,
    #[serde(rename = "accountFingerprint")]
    account_fingerprint: String,
    #[serde(with = "base64_bytes")]
    credential: Vec<u8>,
    #[serde(
        rename = "authenticationMode",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    authentication_mode: Option<AuthenticationMode>,
}

impl CredentialRecord {
    fn encode(&self) -> Result<Vec<u8>, CredentialLifecycleError> {
        serde_json::to_vec(self).map_err(|_| CredentialLifecycleError::InvalidRecord)
    }
}

/// Decodes one credential record and applies the shape checks.
///
/// Port of the private `decode` method of `HuaweiCredentialLifecycle`.
fn decode_record(encoded: &[u8]) -> Result<CredentialRecord, CredentialLifecycleError> {
    let record: CredentialRecord =
        serde_json::from_slice(encoded).map_err(|_| CredentialLifecycleError::InvalidRecord)?;
    if record.version != CREDENTIAL_RECORD_VERSION
        || record.account_fingerprint.is_empty()
        || record.credential.is_empty()
    {
        return Err(CredentialLifecycleError::InvalidRecord);
    }
    Ok(record)
}

/// SHA-256 of the account id, lowercase hex, as Swift's `fingerprint` computes it.
fn fingerprint(account_id: &str) -> Result<String, CredentialLifecycleError> {
    if !is_valid_account_id(account_id) {
        return Err(CredentialLifecycleError::InvalidAccountID);
    }
    Ok(hex_lower(&primitives::sha256(account_id.as_bytes())))
}

/// Uppercase hexadecimal, the form Swift's `hex` helper writes.
fn hex_upper(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from_digit(u32::from(*byte) >> 4, 16).unwrap_or('0'));
        text.push(char::from_digit(u32::from(*byte) & 0x0f, 16).unwrap_or('0'));
    }
    text.make_ascii_uppercase();
    text
}

/// Lowercase hexadecimal, the form Swift's fingerprint uses.
fn hex_lower(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from_digit(u32::from(*byte) >> 4, 16).unwrap_or('0'));
        text.push(char::from_digit(u32::from(*byte) & 0x0f, 16).unwrap_or('0'));
    }
    text
}

/// `AA:BB:CC` for the three-byte address suffix.
fn colon_separated(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Standard base64 for the credential field, matching Foundation's `Data` encoding.
///
/// Written here rather than pulling a dependency into this crate: the record codec is the only
/// place that needs it, and the fixture suite checks the round trip.
mod base64_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const PADDING: u8 = b'=';

    /// Encodes bytes with standard padding.
    pub(super) fn encode(bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let first = chunk[0];
            let second = chunk.get(1).copied().unwrap_or(0);
            let third = chunk.get(2).copied().unwrap_or(0);
            text.push(char::from(ALPHABET[usize::from(first >> 2)]));
            text.push(char::from(
                ALPHABET[usize::from((first & 0x03) << 4 | second >> 4)],
            ));
            if chunk.len() > 1 {
                text.push(char::from(
                    ALPHABET[usize::from((second & 0x0f) << 2 | third >> 6)],
                ));
            } else {
                text.push(char::from(PADDING));
            }
            if chunk.len() > 2 {
                text.push(char::from(ALPHABET[usize::from(third & 0x3f)]));
            } else {
                text.push(char::from(PADDING));
            }
        }
        text
    }

    /// Decodes standard base64, tolerating a missing final padding.
    pub(super) fn decode(text: &str) -> Option<Vec<u8>> {
        let bytes = text.as_bytes();
        let unpadded = bytes
            .iter()
            .rposition(|byte| *byte != PADDING)
            .map_or(0, |last| last + 1);
        let significant = &bytes[..unpadded];
        if significant.len() % 4 == 1 {
            return None;
        }
        let mut output = Vec::with_capacity(significant.len() / 4 * 3 + 2);
        for chunk in significant.chunks(4) {
            let mut value = 0_u32;
            for (index, byte) in chunk.iter().enumerate() {
                let digit = ALPHABET.iter().position(|c| c == byte)?;
                value |= u32::try_from(digit).ok()? << (18 - 6 * index);
            }
            let produced = chunk.len() - 1;
            for index in 0..produced {
                output.push(u8::try_from((value >> (16 - 8 * index)) & 0xff).ok()?);
            }
        }
        Some(output)
    }

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).ok_or_else(|| serde::de::Error::custom("invalid base64 credential"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Key used by the in-memory store: slot name plus optional device address.
    type RecordKey = (String, Option<String>);

    /// In-memory store mirroring the Swift test double.
    pub(crate) struct MemoryStore(Mutex<HashMap<RecordKey, Vec<u8>>>);

    impl MemoryStore {
        fn new() -> Self {
            Self(Mutex::new(HashMap::new()))
        }
    }

    impl CredentialStore for MemoryStore {
        fn read(
            &self,
            slot: CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<Option<Vec<u8>>, CredentialError> {
            let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
            let guard = self
                .0
                .lock()
                .map_err(|_| CredentialError::Storage("poisoned".into()))?;
            Ok(guard.get(&key).cloned())
        }

        fn write(
            &self,
            slot: CredentialSlot,
            device_address: Option<&str>,
            value: &[u8],
        ) -> Result<(), CredentialError> {
            let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
            let mut guard = self
                .0
                .lock()
                .map_err(|_| CredentialError::Storage("poisoned".into()))?;
            guard.insert(key, value.to_vec());
            Ok(())
        }

        fn delete(
            &self,
            slot: CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<(), CredentialError> {
            let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
            let mut guard = self
                .0
                .lock()
                .map_err(|_| CredentialError::Storage("poisoned".into()))?;
            guard.remove(&key);
            Ok(())
        }
    }

    const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";
    const ACCOUNT: &str = "12345678901234567890";

    #[test]
    fn slot_names_match_the_credential_file_format() {
        assert_eq!(
            CredentialSlot::PersistentAuthCredential.as_str(),
            "persistent-auth-credential"
        );
        for slot in CredentialSlot::ALL {
            assert_eq!(CredentialSlot::parse_name(slot.as_str()), Some(slot));
        }
        assert_eq!(CredentialSlot::parse_name("session-key"), None);
    }

    #[test]
    fn records_are_scoped_by_device_address() {
        let store = MemoryStore::new();
        store
            .write(
                CredentialSlot::PendingAuthCredential,
                Some("AA:BB:CC:DD:EE:FF"),
                b"record",
            )
            .expect("write succeeds");
        assert_eq!(
            store
                .read(
                    CredentialSlot::PendingAuthCredential,
                    Some("AA:BB:CC:DD:EE:FF")
                )
                .expect("read succeeds"),
            Some(b"record".to_vec())
        );
        assert_eq!(
            store
                .read(
                    CredentialSlot::PendingAuthCredential,
                    Some("FF:FF:FF:00:00:01")
                )
                .expect("read succeeds"),
            None
        );
        store
            .delete(
                CredentialSlot::PendingAuthCredential,
                Some("AA:BB:CC:DD:EE:FF"),
            )
            .expect("delete succeeds");
        assert_eq!(
            store
                .read(
                    CredentialSlot::PendingAuthCredential,
                    Some("AA:BB:CC:DD:EE:FF")
                )
                .expect("read succeeds"),
            None
        );
    }

    #[test]
    fn base64_matches_the_foundation_encoding() {
        assert_eq!(base64_bytes::encode(&[]), "");
        assert_eq!(base64_bytes::encode(&[1, 2, 3]), "AQID");
        assert_eq!(
            base64_bytes::encode(&[0x5a; 32]),
            "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo="
        );
        for length in 0..40 {
            let bytes: Vec<u8> = (0..length).map(|index| index as u8).collect();
            let encoded = base64_bytes::encode(&bytes);
            assert_eq!(base64_bytes::decode(&encoded), Some(bytes));
            let unpadded = encoded.trim_end_matches('=');
            assert_eq!(
                base64_bytes::decode(unpadded),
                Some(encoded_round_trip(&encoded))
            );
        }
        assert_eq!(base64_bytes::decode("!!!!"), None);
        assert_eq!(base64_bytes::decode("A"), None);
    }

    /// The unpadded form must decode to the same bytes as the padded form.
    fn encoded_round_trip(encoded: &str) -> Vec<u8> {
        base64_bytes::decode(encoded).expect("padded input decodes")
    }

    #[test]
    fn client_identity_matches_the_gadgetbridge_wire_values() {
        // AuthenticationAndAccountTests.testClientIdentityMatchesGadgetbridgeWireRepresentations.
        let identity = ClientIdentity::make(&[0x12, 0xab, 0xff], &(0..16_u8).collect::<Vec<_>>())
            .expect("valid identity");
        assert_eq!(identity.synthetic_address, "FF:FF:FF:12:AB:FF");
        assert_eq!(identity.serial, "12ABFF");
        assert_eq!(identity.android_id, "000102030405060708090A0B0C0D0E0F");
        assert_eq!(
            identity.security_negotiation_uuid(),
            b"000102030405060708090A0B0C0D0E0F".to_vec()
        );
        assert_eq!(identity.bond_address(), b"FF:FF:FF:12:AB:FF".to_vec());
        assert_eq!(identity.bond_serial(), b"12ABFF".to_vec());
        identity.validate().expect("valid identity");
    }

    #[test]
    fn client_identity_validation_rejects_lower_case_and_mismatched_serials() {
        let mut identity =
            ClientIdentity::make(&[0x12, 0xab, 0xff], &(0..16_u8).collect::<Vec<_>>())
                .expect("valid identity");
        identity.serial = "12abff".to_owned();
        assert_eq!(
            identity.validate(),
            Err(CredentialLifecycleError::InvalidClientIdentity)
        );
        let mut identity =
            ClientIdentity::make(&[0x12, 0xab, 0xff], &(0..16_u8).collect::<Vec<_>>())
                .expect("valid identity");
        identity.serial = "000000".to_owned();
        assert_eq!(
            identity.validate(),
            Err(CredentialLifecycleError::InvalidClientIdentity)
        );
        assert_eq!(
            ClientIdentity::make(&[0x12, 0xab], &(0..16_u8).collect::<Vec<_>>()).map(|_| ()),
            Err(CredentialLifecycleError::InvalidClientIdentity)
        );
    }

    #[test]
    fn a_valid_record_round_trips_through_the_lifecycle() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 1,
            authentication_mode: 2,
        };
        let credential = AuthToken::new(vec![0x73; 32]);
        lifecycle
            .begin_registration(&credential, ACCOUNT, Some(ADDRESS), Some(&mode))
            .expect("registration");
        assert_eq!(
            lifecycle
                .pending_credential(ACCOUNT, Some(ADDRESS))
                .expect("pending"),
            Some(credential.clone())
        );
        assert_eq!(
            lifecycle
                .pending_authentication_mode(ACCOUNT, Some(ADDRESS))
                .expect("pending mode"),
            Some(mode)
        );
        assert_eq!(
            lifecycle
                .promote_pending(
                    ACCOUNT,
                    Some(ADDRESS),
                    PromotionEvidence::ClassicHiChainBindProofsVerified
                )
                .expect("promotion"),
            credential
        );
        assert_eq!(
            lifecycle
                .verified_authentication_mode(ACCOUNT, Some(ADDRESS))
                .expect("verified mode"),
            Some(mode)
        );
        assert!(
            lifecycle
                .pending_credential(ACCOUNT, Some(ADDRESS))
                .expect("pending cleared")
                .is_none()
        );
    }

    #[test]
    fn records_hold_only_the_fingerprint_and_base64_credential() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 4,
            authentication_mode: 4,
        };
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x5a; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&mode),
            )
            .expect("registration");
        let raw = store
            .read(CredentialSlot::PendingAuthCredential, Some(ADDRESS))
            .expect("read")
            .expect("record");
        let text = String::from_utf8(raw.clone()).expect("record is JSON");
        assert!(!text.contains(ACCOUNT));
        assert!(text.contains("\"accountFingerprint\":\""));
        assert!(text.contains("\"credential\":\"WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo=\""));
        assert!(text.contains("\"authenticationMode\":{\"path\":\"hiChain\",\"supportType\":4,\"authenticationMode\":4}"));
        let decoded: CredentialRecord = serde_json::from_slice(&raw).expect("decodes");
        assert_eq!(decoded.version, CREDENTIAL_RECORD_VERSION);
        assert_eq!(decoded.credential, vec![0x5a; 32]);
    }

    #[test]
    fn account_mismatch_stops_every_read() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 1,
            authentication_mode: 2,
        };
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x73; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&mode),
            )
            .expect("registration");
        assert_eq!(
            lifecycle
                .pending_credential("98765432109876543210", Some(ADDRESS))
                .map(|_| ()),
            Err(CredentialLifecycleError::AccountMismatch)
        );
        assert_eq!(
            lifecycle
                .pending_authentication_mode("98765432109876543210", Some(ADDRESS))
                .map(|_| ()),
            Err(CredentialLifecycleError::AccountMismatch)
        );
        // A different account cannot promote the pending record either.
        assert_eq!(
            lifecycle
                .promote_pending(
                    "98765432109876543210",
                    Some(ADDRESS),
                    PromotionEvidence::ClassicHiChainBindProofsVerified
                )
                .map(|_| ()),
            Err(CredentialLifecycleError::AccountMismatch)
        );
        // Once verified, a different account is refused before the already-verified check, as in
        // `beginRegistration`.
        lifecycle
            .promote_pending(
                ACCOUNT,
                Some(ADDRESS),
                PromotionEvidence::ClassicHiChainBindProofsVerified,
            )
            .expect("promotion");
        assert_eq!(
            lifecycle
                .begin_registration(
                    &AuthToken::new(vec![0x11; 16]),
                    "98765432109876543210",
                    Some(ADDRESS),
                    Some(&mode)
                )
                .map(|_| ()),
            Err(CredentialLifecycleError::AccountMismatch)
        );
    }

    #[test]
    fn a_malformed_or_wrong_version_record_is_rejected() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        for record in [
            r#"{"version":2,"accountFingerprint":"ab","credential":"AQID"}"#,
            r#"{"version":1,"accountFingerprint":"","credential":"AQID"}"#,
            r#"{"version":1,"accountFingerprint":"ab","credential":""}"#,
            r#"not json"#,
        ] {
            store
                .write(
                    CredentialSlot::PersistentAuthCredential,
                    Some(ADDRESS),
                    record.as_bytes(),
                )
                .expect("seed");
            assert_eq!(
                lifecycle
                    .verified_credential(ACCOUNT, Some(ADDRESS))
                    .map(|_| ()),
                Err(CredentialLifecycleError::InvalidRecord),
                "record {record}"
            );
        }
    }

    #[test]
    fn a_verified_record_blocks_another_registration() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 1,
            authentication_mode: 2,
        };
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x11; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&mode),
            )
            .expect("registration");
        lifecycle
            .replace_pending(&AuthToken::new(vec![0x22; 32]), ACCOUNT, Some(ADDRESS))
            .expect("replace");
        lifecycle
            .promote_pending(
                ACCOUNT,
                Some(ADDRESS),
                PromotionEvidence::ClassicHiChainBindProofsVerified,
            )
            .expect("promotion");
        assert_eq!(
            lifecycle
                .begin_registration(
                    &AuthToken::new(vec![0x33; 32]),
                    ACCOUNT,
                    Some(ADDRESS),
                    Some(&mode)
                )
                .map(|_| ()),
            Err(CredentialLifecycleError::CredentialAlreadyVerified)
        );
        assert_eq!(
            lifecycle
                .replace_pending(&AuthToken::new(vec![0x33; 32]), ACCOUNT, Some(ADDRESS))
                .map(|_| ()),
            Err(CredentialLifecycleError::NoPendingCredential)
        );
    }

    #[test]
    fn promotion_requires_a_hi_chain_record() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        let lite = AuthenticationMode {
            path: AuthPath::HiChainLite,
            support_type: 2,
            authentication_mode: 2,
        };
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x73; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&lite),
            )
            .expect("registration");
        assert_eq!(
            lifecycle
                .promote_pending(
                    ACCOUNT,
                    Some(ADDRESS),
                    PromotionEvidence::ClassicHiChainBindProofsVerified
                )
                .map(|_| ()),
            Err(CredentialLifecycleError::PromotionEvidenceDoesNotMatchMode)
        );
        assert!(
            lifecycle
                .verified_credential(ACCOUNT, Some(ADDRESS))
                .expect("read")
                .is_none()
        );
    }

    #[test]
    fn an_invalid_account_id_never_reaches_the_store() {
        let store = MemoryStore::new();
        let lifecycle = CredentialLifecycle::new(&store);
        assert_eq!(
            lifecycle
                .begin_registration(&AuthToken::new(vec![1; 16]), "", Some(ADDRESS), None)
                .map(|_| ()),
            Err(CredentialLifecycleError::InvalidAccountID)
        );
        // Reads fingerprint only an existing record; with none stored there is nothing to compare.
        assert_eq!(
            lifecycle
                .verified_credential("12ab", Some(ADDRESS))
                .map(|_| ()),
            Ok(())
        );
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(ADDRESS),
                br#"{"version":1,"accountFingerprint":"ab","credential":"AQID"}"#,
            )
            .expect("seed");
        assert_eq!(
            lifecycle
                .verified_credential("12ab", Some(ADDRESS))
                .map(|_| ()),
            Err(CredentialLifecycleError::InvalidAccountID)
        );
    }
}
