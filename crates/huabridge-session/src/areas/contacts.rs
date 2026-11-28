//! Contacts area (`03/02`): the watch only exposes its contact capacity.
//!
//! Port of `HuaweiContactsReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
//! `devices/huawei/packets/Contacts.java` (`ContactsCount`) and `docs/data/other.md`. Writing
//! contacts (`03/01`) is a Gadgetbridge write path and is not ported.
//!
//! The observed Fit 4 does not advertise service `0x03`, so this area is normally skipped.

use huabridge_proto::codec::contacts::{self, ContactCapacity};

use super::{AreaError, exchange};
use crate::connect::AuthenticatedSession;

/// Reads the contact capacity when the watch advertises `03/02`.
///
/// Port of `HuaweiContactsReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when `03/02` is not advertised, a channel failure, or a rejection of
/// the request.
pub async fn read(session: &mut AuthenticatedSession) -> Result<ContactCapacity, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !capabilities.supports_command(contacts::SERVICE, contacts::CAPACITY) {
        return Err(AreaError::Unsupported("03/02 contact capacity".to_owned()));
    }
    let request = contacts::request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    Ok(contacts::parse(&payload)?)
}
