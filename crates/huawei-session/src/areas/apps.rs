//! App area (`2A/06`, `2A/03`): platform parameters and installed apps.
//!
//! Port of `HuaweiAppReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
//! `devices/huawei/packets/App.java` and `docs/data/other.md`.
//!
//! Parameters are best effort (`parametersError`), the app list is required. The gate is the app
//! service: the observed Fit 4 advertises `2A/01` and `2A/06` only, yet answers `2A/03`, so a
//! command-level gate would skip it.

use huawei_proto::codec::apps::{self, AppsRead};

use super::{AreaError, exchange};
use crate::connect::AuthenticatedSession;

/// Reads platform parameters and the installed app list.
///
/// Port of `HuaweiAppReader.read(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when neither `0x2a` nor `0x0d` is advertised, a channel failure, or a
/// rejection of the app list. A failing parameter read is recorded as `parametersError`.
pub async fn read(session: &mut AuthenticatedSession) -> Result<AppsRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !(capabilities.supports_service(0x2a) || capabilities.supports_service(0x0d)) {
        return Err(AreaError::Unsupported("service 0x2a/0x0d".to_owned()));
    }

    let mut result = AppsRead::default();
    let request = apps::parameters_request();
    match exchange(session, request.service, request.command, &request.payload).await {
        Ok(payload) => match apps::parse_parameters(&payload) {
            Ok(parameters) => result.parameters = Some(parameters),
            Err(error) => result.parameters_error = Some(AreaError::from(error).to_string()),
        },
        Err(error) if error.is_session_too_long() => return Err(error),
        Err(error) => result.parameters_error = Some(error.to_string()),
    }

    let request = apps::installed_request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    result.apps = apps::parse_installed(&payload)?;
    Ok(result)
}
