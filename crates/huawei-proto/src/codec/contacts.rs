//! Contact capacity (`03/02`). Lane C4.
//!
//! Read-only port of `HuaweiContactsReader`
//! (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
//! `devices/huawei/packets/Contacts.java` (`ContactsCount`) and `docs/data/other.md`. Rendering
//! contacts (`03/01`) is a write path in Gadgetbridge and is not ported.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the contacts family.
pub const SERVICE: u8 = 0x03;

/// Command id of the contact capacity.
pub const CAPACITY: u8 = 0x02;

/// The `0x7f` result code that means "OK".
const SUCCESS: u64 = 100_000;

/// Contact capacity reported by `03/02`.
///
/// Port of `HuaweiContactsReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/Contacts.java` (`ContactsCount.Response`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactCapacity {
    /// Tag `01`: maximum number of contacts the watch stores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_contacts: Option<u64>,
}

/// Everything that can go wrong while reading the contact capacity.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ContactsError {
    /// The watch does not advertise the service or command.
    #[error("This watch does not advertise {0}.")]
    Unsupported(String),
    /// The reply is not the expected TLV shape.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The reply carried a `0x7f` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError { code: u32, request: String },
    /// The reply is not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
}

impl ContactsError {
    /// Stable fixture kind, matching `FixtureErrorKind.name` in the Swift exporter.
    #[must_use]
    pub fn kind(&self) -> String {
        match self {
            Self::Unsupported(_) => "unsupported".to_owned(),
            Self::Malformed(_) | Self::Protocol(_) => "malformed".to_owned(),
            Self::WatchError { code, .. } => format!("watchError({code})"),
        }
    }

    /// The Swift `localizedDescription` text for this error.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Builds the `03/02` request: empty `01` and `02` tags.
///
/// Port of `ContactsCount.Request` (`devices/huawei/packets/Contacts.java`) as used by
/// `HuaweiContactsReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn request() -> Message {
    Message::new(
        SERVICE,
        CAPACITY,
        Tlv::encode(&[
            TlvField::new(0x01, Vec::new()),
            TlvField::new(0x02, Vec::new()),
        ]),
    )
}

/// Parses a `03/02` reply into the contact capacity.
///
/// Port of `HuaweiContactsReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/Contacts.java` (`ContactsCount.Response`).
pub fn parse(payload: &[u8]) -> Result<ContactCapacity, ContactsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "03/02")?;

    let mut capacity = ContactCapacity::default();
    if let Some(value) = tlv.first(0x01) {
        capacity.max_contacts = value_u64(value);
    }
    Ok(capacity)
}

/// Reads the contact capacity when the watch advertises `03/02`.
///
/// Port of `HuaweiContactsReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`). `supports(service, command)` is
/// called exactly like `HuaweiCapabilities.supports(_:in:)`; `request` sends one message and
/// returns the decrypted reply payload, leaving framing and encryption to the caller.
pub fn read<F>(
    supports: impl Fn(u8, u8) -> bool,
    mut request: F,
) -> Result<ContactCapacity, ContactsError>
where
    F: FnMut(&Message) -> Result<Vec<u8>, ContactsError>,
{
    if !supports(SERVICE, CAPACITY) {
        return Err(ContactsError::Unsupported(
            "03/02 contact capacity".to_owned(),
        ));
    }

    let payload = request(&self::request())?;
    parse(&payload)
}

/// Value of `0x7f`, rejecting anything but the documented success code.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), ContactsError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = value_u64(raw) else {
        return Ok(());
    };
    if code == SUCCESS {
        Ok(())
    } else {
        Err(ContactsError::WatchError {
            code: u32::try_from(code).unwrap_or(u32::MAX),
            request: request.to_owned(),
        })
    }
}

/// Big-endian unsigned integer, or `None` when empty or longer than eight bytes.
///
/// Port of `HuaweiDataEncoding.int`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`). The Swift reader uses this helper,
/// so a two-byte capacity such as `00 64` reads as 100 even though `Contacts.java` only reads one
/// byte.
fn value_u64(value: &[u8]) -> Option<u64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u64, |number, byte| (number << 8) | u64::from(*byte)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn request_matches_the_gadgetbridge_layout() {
        // Contacts.java ContactsCount.Request: empty 01 and 02.
        let request = request();
        assert_eq!(request.service, 0x03);
        assert_eq!(request.command, 0x02);
        assert_eq!(request.payload, vec![0x01, 0x00, 0x02, 0x00]);
    }

    #[test]
    fn two_byte_capacity_reads_as_big_endian_integer() {
        let capacity = parse(&[0x01, 0x02, 0x00, 0x64]).expect("valid reply");
        assert_eq!(capacity.max_contacts, Some(100));
    }

    #[test]
    fn empty_reply_has_no_capacity_key() {
        assert_eq!(parse(&[]).expect("empty reply"), ContactCapacity::default());
    }

    #[test]
    fn missing_command_capability_is_rejected_before_any_request() {
        let calls = Cell::new(0_u32);
        let error = read(
            |_, _| false,
            |_| {
                calls.set(calls.get() + 1);
                Ok(Vec::new())
            },
        )
        .expect_err("must be unsupported");
        assert_eq!(calls.get(), 0, "the gate must run first");
        assert_eq!(error.kind(), "unsupported");
        assert_eq!(
            error.description(),
            "This watch does not advertise 03/02 contact capacity."
        );
    }

    #[test]
    fn advertised_command_is_requested_and_parsed() {
        let capacity = read(
            |service, command| (service, command) == (0x03, 0x02),
            |message| {
                assert_eq!((message.service, message.command), (0x03, 0x02));
                Ok(vec![0x01, 0x01, 0x64])
            },
        )
        .expect("advertised");
        assert_eq!(capacity.max_contacts, Some(100));
    }
}
