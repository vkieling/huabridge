//! Watchface area (`27/01`, `27/02`, `27/06`): parameters, installed faces and their names.
//!
//! Port of `HuaweiWatchfaceReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
//! `devices/huawei/packets/Watchface.java` and `docs/data/other.md`.
//!
//! The parameter read is best effort (`parametersError`), the face list is required, and display
//! names are only requested when a face was listed (`try? … ?? [:]`), exactly like the Swift
//! reader. The gate is the watchface service; the `01/03` bitmap only covers Gadgetbridge's own
//! command table and does not advertise `27/02`/`27/06`, so a command-level gate would skip a
//! watch that answers them (the observed Fit 4 lists 19 faces).

use huawei_proto::codec::watchface::{self, WatchfaceFace, WatchfacesRead};

use super::{AreaError, exchange};
use crate::connect::AuthenticatedSession;

/// Reads parameters, installed faces and their display names.
///
/// Port of `HuaweiWatchfaceReader.read(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when neither `0x27` nor `0x0f` is advertised, a channel failure, or
/// a rejection of the face list. Parameter and name failures are recorded in the result.
pub async fn read(session: &mut AuthenticatedSession) -> Result<WatchfacesRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !(capabilities.supports_service(0x27) || capabilities.supports_service(0x0f)) {
        return Err(AreaError::Unsupported("service 0x27/0x0f".to_owned()));
    }

    let mut result = WatchfacesRead::default();
    let request = watchface::parameters_request();
    match exchange(session, request.service, request.command, &request.payload).await {
        Ok(payload) => match watchface::parse_parameters(&payload) {
            Ok(parameters) => result.parameters = Some(parameters),
            Err(error) => result.parameters_error = Some(AreaError::from(error).to_string()),
        },
        Err(error) if error.is_session_too_long() => return Err(error),
        Err(error) => result.parameters_error = Some(error.to_string()),
    }

    let request = watchface::installed_request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    let faces: Vec<WatchfaceFace> = watchface::parse_installed(&payload)?;
    if !faces.is_empty() {
        let names = names(session, &faces).await;
        result.names = Some(names.unwrap_or_default());
    }
    result.faces = faces;
    Ok(result)
}

/// `27/06`: display names for the listed faces.
///
/// Port of `HuaweiWatchfaceReader.names(using:faces:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a reply that is not the expected shape; the area falls back to `{}`.
async fn names(
    session: &mut AuthenticatedSession,
    faces: &[WatchfaceFace],
) -> Result<std::collections::BTreeMap<String, String>, AreaError> {
    let request = watchface::names_request(faces);
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    Ok(watchface::parse_names(&payload)?)
}
