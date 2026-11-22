//! Credential slots and the storage trait the session uses.

use thiserror::Error;

/// One credential record slot.
///
/// Port of `HuaweiCredentialSlot` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
/// The string values are part of the on-disk format
/// (`~/.config/huawei-fit/credentials.json`, documented in `docs/fit4-connection-flow.md`), so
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
}

/// Errors from a credential store or from credential validation.
///
/// Port of `HuaweiCredentialStoreError` and `HuaweiCredentialLifecycleError`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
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
    /// Declared for a later lane and intentionally empty today.
    #[error("not implemented yet: {0}")]
    Unimplemented(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Key used by the in-memory store: slot name plus optional device address.
    type RecordKey = (String, Option<String>);

    /// In-memory store mirroring the Swift test double.
    struct MemoryStore(Mutex<HashMap<RecordKey, Vec<u8>>>);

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
        let store = MemoryStore(Mutex::new(HashMap::new()));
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
                    Some("11:22:33:44:55:66")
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
}
