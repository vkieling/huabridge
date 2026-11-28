//! Watchface activation and deletion over `27/03`.
//!
//! Port of `HuaweiWatchfaceManager.setWatchface` and `deleteWatchface`
//! (`service/devices/huawei/HuaweiWatchfaceManager.java`): read the installed faces, send exactly
//! one `Watchface.WatchfaceOperation.Request` for the selected file name and version, then re-read
//! `27/02` to observe the effect. Gadgetbridge never protects a factory face; this client refuses
//! a factory delete and a delete of the current face before anything is sent, and refuses an
//! activation of the face that is already active as a no-op.
//!
//! The session carries [`SessionIntent::WatchfaceManage`](crate::connect::SessionIntent), whose
//! policy table is the only path to `27/03` (`huabridge_proto::policy`); the operation byte is
//! checked again through `is_allowed_watchface_operation`. There is no retry and no second
//! connection. A successful reply is not trusted on its own: the final list is the authority, and
//! the caller reports its active bit. See `docs/data/watchfaces.md` §1.5 and "Phase 3".

use std::collections::BTreeMap;
use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huabridge_proto::codec::watchface::{
    self, WatchfaceError, WatchfaceFace, WatchfaceOperation, WatchfacesRead,
};
use huabridge_proto::policy::{self, Intent};

use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;

/// Deadline for the operation reply. The watch answers at once when it accepts; the reads use the
/// same bound. Nothing is retried, so this is the only wait a caller gets.
pub const OPERATION_TIMEOUT: Duration = Duration::from_secs(10);

/// What a watchface manage reports when the watch never accepted the Bluetooth link.
///
/// Shared by the CLI and the desktop so a change that dies at the helper's `open` step names the
/// Huawei Health hypothesis instead of a bare `transport timed out`, and says that nothing
/// changed and that no retry is attempted.
pub const UNREACHABLE_MANAGE_NOTE: &str = "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then try again. Nothing was changed, and there is no automatic retry.";

/// One manage request: an operation and the face the user named.
///
/// `target` is either the watch's own file name (`27/02` tag `03`) or the display name the watch
/// returned for it (`27/06` tag `05`). The name is user data; nothing in this module writes it to
/// a trace. The CLI and the desktop accept a cached file name and let this module resolve a
/// display name against a fresh read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchfaceManageRequest {
    /// `27/03` operation to send.
    pub operation: WatchfaceOperation,
    /// File name or display name of the face.
    pub target: String,
}

/// What one successful manage operation observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchfaceManageOutcome {
    /// Operation that was sent.
    pub operation: WatchfaceOperation,
    /// The watch's file name for the face.
    pub file_name: String,
    /// The watch's version string for the face.
    pub version: String,
    /// True when the watch answered the operation (any `7f` or an empty TLV, as Gadgetbridge
    /// accepts).
    pub acknowledged: bool,
    /// The watch's `0x7f` code, when it sent one. `0` and `100000` are both acknowledgements; the
    /// re-read decides whether the operation was applied.
    pub result_code: Option<u32>,
    /// The active face's file name after the re-read, when the watch flagged one.
    pub active_after: Option<String>,
    /// The installed faces after the re-read, in listing order.
    pub faces: Vec<WatchfaceFace>,
    /// File name to display name after the re-read.
    pub names: BTreeMap<String, String>,
    /// Time from the first read to the final re-read.
    pub elapsed: Duration,
}

impl WatchfaceManageOutcome {
    /// The post-operation list in the shape the watchfaces cache stores.
    ///
    /// Parameters are not re-read, so the document's `parameters` key is absent; the desktop merges
    /// this list exactly as a read would have produced it, without a second connection.
    #[must_use]
    pub fn read(&self) -> WatchfacesRead {
        read_document(&self.faces, &self.names)
    }
}

/// Builds the cache document from one post-operation read.
fn read_document(faces: &[WatchfaceFace], names: &BTreeMap<String, String>) -> WatchfacesRead {
    WatchfacesRead {
        parameters: None,
        parameters_error: None,
        faces: faces.to_vec(),
        names: if faces.is_empty() {
            None
        } else {
            Some(names.clone())
        },
    }
}

/// The `7f` result in a sentence, for the errors that still hold the re-read list.
fn result_note(result_code: Option<u32>) -> String {
    match result_code {
        Some(code) => format!("7f = 0x{code:08x}"),
        None => "no 7f result".to_owned(),
    }
}

/// A watchface manage request that was refused or did not finish.
#[derive(Debug, Error)]
pub enum WatchfaceManageError {
    /// The watch's capability map does not advertise the watchface service.
    #[error("This watch does not advertise the watchface service (27), so nothing was changed.")]
    Unsupported,
    /// The target was empty.
    #[error("Name a watchface by its file name or display name.")]
    MissingTarget,
    /// No installed face has that file name or display name.
    #[error(
        "No installed watchface matches that name. Read the watchfaces first and use a name from the list."
    )]
    UnknownFace,
    /// More than one installed face has that display name.
    #[error(
        "More than one installed watchface has that display name. Use the face's file name instead."
    )]
    AmbiguousFace,
    /// The face is shipped with the watch and must not be deleted.
    #[error(
        "That is a factory watchface. This build never deletes a factory face; choose a face you installed."
    )]
    FactoryProtected,
    /// The face is the one the watch currently shows; deleting it is refused.
    #[error(
        "That is the watchface the watch is showing. Switch to another face first, then delete this one."
    )]
    CurrentFaceProtected,
    /// The face is already active, so the activation would be a no-op.
    #[error("That watchface is already active. Nothing was sent.")]
    AlreadyActive,
    /// The operation value is not one this build may send.
    #[error("The watchface operation {0} is not activate (1) or delete (2). Nothing was sent.")]
    InvalidOperation(u8),
    /// The channel failed, timed out or refused the command.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// The list or operation reply did not have the documented shape.
    #[error(transparent)]
    Codec(#[from] WatchfaceError),
    /// The watch answered but the re-read list shows the operation was not applied.
    ///
    /// The reply code is not trusted on its own: the Fit 4 answers a successful activation with
    /// `7f = 0`, and Gadgetbridge's manager always re-reads `27/02`. The post-operation list is
    /// carried here so the desktop can still cache the watch's real state.
    #[error(
        "The watch did not apply the {operation} operation ({result}). The list shows no change; read the watchfaces again to see the watch's current state."
    )]
    NotApplied {
        /// Operation that was sent.
        operation: &'static str,
        /// The watch's `0x7f` code, when it sent one.
        code: Option<u32>,
        /// The `code` field phrased as `7f = 0x…` or `no 7f result`.
        result: String,
        /// The list after the operation, for the cache.
        read: Box<WatchfacesRead>,
    },
    /// The watch answered the operation but the follow-up list read failed.
    #[error(
        "The watch answered the {operation} operation ({result}), but the new list could not be read ({detail}). The change may have been applied; use Read watchfaces to see the watch's current state."
    )]
    RereadFailed {
        /// Operation that was sent.
        operation: &'static str,
        /// The `7f` result in a sentence.
        result: String,
        /// Redacted description of the failed read.
        detail: String,
    },
}

impl WatchfaceManageError {
    /// The text the desktop shows.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Activates or deletes one installed face on an authenticated session.
///
/// The current list and its display names are read first; the target is resolved against them and
/// every host-side rule is applied before `27/03` is built. Exactly one operation is sent. On a
/// success the list is read again and returned with the observed active face; the caller opens one
/// session, runs this once and closes the link.
///
/// # Errors
///
/// [`WatchfaceManageError::Unsupported`] when the watch lacks service `0x27`/`0x0f`,
/// [`WatchfaceManageError::UnknownFace`]/[`AmbiguousFace`](WatchfaceManageError::AmbiguousFace)
/// for a target not in the list, [`FactoryProtected`](WatchfaceManageError::FactoryProtected),
/// [`CurrentFaceProtected`](WatchfaceManageError::CurrentFaceProtected) or
/// [`AlreadyActive`](WatchfaceManageError::AlreadyActive) for a refused host-side change,
/// [`InvalidOperation`](WatchfaceManageError::InvalidOperation) for a value policy does not open,
/// the channel/codec errors, [`NotApplied`](WatchfaceManageError::NotApplied) when the re-read list
/// shows no change (whatever the `7f` code was) and
/// [`RereadFailed`](WatchfaceManageError::RereadFailed) when the post-operation read broke.
pub async fn manage(
    session: &mut AuthenticatedSession,
    request: &WatchfaceManageRequest,
) -> Result<WatchfaceManageOutcome, WatchfaceManageError> {
    let capabilities = &session.capabilities().capabilities;
    if !(capabilities.supports_service(0x27) || capabilities.supports_service(0x0f)) {
        return Err(WatchfaceManageError::Unsupported);
    }
    let operation = request.operation;
    if !policy::is_allowed_watchface_operation(Intent::WatchfaceManage, operation.code()) {
        return Err(WatchfaceManageError::InvalidOperation(operation.code()));
    }
    let target = request.target.trim();
    if target.is_empty() {
        return Err(WatchfaceManageError::MissingTarget);
    }

    let started = Instant::now();
    let (faces, names) = read_faces(session).await?;
    let index = resolve(&faces, &names, target)?;
    let face = faces
        .get(index)
        .cloned()
        .ok_or(WatchfaceManageError::UnknownFace)?;
    let file_name = face
        .file_name
        .clone()
        .ok_or(WatchfaceManageError::UnknownFace)?;
    let version = face.version.clone().unwrap_or_default();
    let face_type = face.r#type.unwrap_or(0);
    let active = face_type & 0x01 != 0;
    let factory = face_type & 0x02 != 0;

    match operation {
        WatchfaceOperation::Activate if active => return Err(WatchfaceManageError::AlreadyActive),
        WatchfaceOperation::Delete if active => {
            return Err(WatchfaceManageError::CurrentFaceProtected);
        }
        WatchfaceOperation::Delete if factory => {
            return Err(WatchfaceManageError::FactoryProtected);
        }
        WatchfaceOperation::Activate | WatchfaceOperation::Delete => {}
    }

    tracing::debug!(
        operation = operation.name(),
        file_name_len = file_name.len(),
        version_len = version.len(),
        "sending a watchface operation"
    );
    let message = watchface::operation_request(&file_name, &version, operation);
    let reply = session
        .request(
            EncryptedRequest::new(message.service, message.command, &message.payload)
                .with_timeout(OPERATION_TIMEOUT)
                // The Fit 4 pushes DataSync config requests during long sessions; a push is not
                // the operation reply.
                .ignore_unsolicited(),
        )
        .await?;
    // Gadgetbridge does not parse this reply and always re-reads `27/02`, so neither the code nor
    // a malformed TLV decides the outcome. Keep the code for the message and read the list once.
    let result_code = match watchface::parse_operation_reply(&reply.payload) {
        Ok(reply) => reply.result_code,
        Err(error) => {
            tracing::debug!(
                operation = operation.name(),
                error = %error,
                "the watch's operation reply was not TLV; deciding by the re-read"
            );
            None
        }
    };
    tracing::debug!(
        operation = operation.name(),
        code = ?result_code,
        "the watch answered a watchface operation"
    );

    let (faces, names) =
        read_faces(session)
            .await
            .map_err(|error| WatchfaceManageError::RereadFailed {
                operation: operation.name(),
                result: result_note(result_code),
                detail: error.to_string(),
            })?;
    let applied = match operation {
        WatchfaceOperation::Activate => faces.iter().any(|face| {
            face.file_name.as_deref() == Some(file_name.as_str())
                && face.r#type.unwrap_or(0) & 0x01 != 0
        }),
        WatchfaceOperation::Delete => faces
            .iter()
            .all(|face| face.file_name.as_deref() != Some(file_name.as_str())),
    };
    let active_after = faces
        .iter()
        .find(|face| face.r#type.unwrap_or(0) & 0x01 != 0)
        .and_then(|face| face.file_name.clone());
    if !applied {
        return Err(WatchfaceManageError::NotApplied {
            operation: operation.name(),
            code: result_code,
            result: result_note(result_code),
            read: Box::new(read_document(&faces, &names)),
        });
    }
    Ok(WatchfaceManageOutcome {
        operation,
        file_name,
        version,
        acknowledged: true,
        result_code,
        active_after,
        faces,
        names,
        elapsed: started.elapsed(),
    })
}

/// Reads `27/02` and then `27/06` for the listed faces.
///
/// A push that arrives in the read batch is skipped, like the music operations: the Fit 4 sends
/// DataSync config requests during a long write session and none of them is a list reply.
async fn read_faces(
    session: &mut AuthenticatedSession,
) -> Result<(Vec<WatchfaceFace>, BTreeMap<String, String>), WatchfaceManageError> {
    let request = watchface::installed_request();
    let reply = request_payload(session, &request).await?;
    let faces = watchface::parse_installed(&reply)?;
    let names = if faces.is_empty() {
        BTreeMap::new()
    } else {
        let request = watchface::names_request(&faces);
        let reply = request_payload(session, &request).await?;
        watchface::parse_names(&reply).unwrap_or_default()
    };
    Ok((faces, names))
}

/// Sends one read and returns the decrypted payload, skipping unsolicited pushes.
async fn request_payload(
    session: &mut AuthenticatedSession,
    request: &huabridge_proto::message::Message,
) -> Result<Vec<u8>, WatchfaceManageError> {
    let reply = session
        .request(
            EncryptedRequest::new(request.service, request.command, &request.payload)
                .with_timeout(OPERATION_TIMEOUT)
                .ignore_unsolicited(),
        )
        .await?;
    Ok(reply.payload)
}

/// Finds one face by its exact file name, or by exactly one matching display name.
fn resolve(
    faces: &[WatchfaceFace],
    names: &BTreeMap<String, String>,
    target: &str,
) -> Result<usize, WatchfaceManageError> {
    if let Some(index) = faces
        .iter()
        .position(|face| face.file_name.as_deref() == Some(target))
    {
        return Ok(index);
    }
    let matches: Vec<usize> = faces
        .iter()
        .enumerate()
        .filter(|(_, face)| {
            face.file_name
                .as_deref()
                .and_then(|file_name| names.get(file_name))
                .is_some_and(|display_name| display_name == target)
        })
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [] => Err(WatchfaceManageError::UnknownFace),
        [index] => Ok(*index),
        _ => Err(WatchfaceManageError::AmbiguousFace),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(file_name: &str, version: &str, face_type: u64) -> WatchfaceFace {
        WatchfaceFace {
            file_name: Some(file_name.to_owned()),
            version: Some(version.to_owned()),
            r#type: Some(face_type),
            ..WatchfaceFace::default()
        }
    }

    #[test]
    fn a_file_name_wins_over_a_display_name() {
        let faces = vec![face("face_a", "1.0", 0x01), face("face_b", "1.0", 0x08)];
        let mut names = BTreeMap::new();
        names.insert("face_a".to_owned(), "face_b".to_owned());
        names.insert("face_b".to_owned(), "Name".to_owned());
        assert!(matches!(resolve(&faces, &names, "face_b"), Ok(1)));
    }

    #[test]
    fn a_unique_display_name_resolves_and_an_ambiguous_one_does_not() {
        let faces = vec![
            face("face_a", "1.0", 0x08),
            face("face_b", "1.0", 0x08),
            face("face_c", "1.0", 0x08),
        ];
        let mut names = BTreeMap::new();
        names.insert("face_a".to_owned(), "Same".to_owned());
        names.insert("face_b".to_owned(), "Same".to_owned());
        names.insert("face_c".to_owned(), "Unique".to_owned());
        assert!(matches!(resolve(&faces, &names, "Unique"), Ok(2)));
        assert!(matches!(
            resolve(&faces, &names, "Same"),
            Err(WatchfaceManageError::AmbiguousFace)
        ));
        assert!(matches!(
            resolve(&faces, &names, "Missing"),
            Err(WatchfaceManageError::UnknownFace)
        ));
    }

    #[test]
    fn the_outcome_read_omits_names_for_an_empty_list() {
        let outcome = WatchfaceManageOutcome {
            operation: WatchfaceOperation::Delete,
            file_name: "face_a".to_owned(),
            version: "1.0".to_owned(),
            acknowledged: true,
            result_code: Some(0),
            active_after: None,
            faces: Vec::new(),
            names: BTreeMap::new(),
            elapsed: Duration::ZERO,
        };
        assert_eq!(outcome.read().names, None);
        assert!(outcome.read().faces.is_empty());
    }

    #[test]
    fn a_not_applied_error_names_the_operation_and_code_without_the_face() {
        let error = WatchfaceManageError::NotApplied {
            operation: "delete",
            code: Some(0x0001_e079),
            result: result_note(Some(0x0001_e079)),
            read: Box::new(read_document(
                &[face("face_a", "1.0", 0x01)],
                &BTreeMap::from([("face_a".to_owned(), "Face".to_owned())]),
            )),
        };
        assert_eq!(
            error.description(),
            "The watch did not apply the delete operation (7f = 0x0001e079). The list shows no change; read the watchfaces again to see the watch's current state."
        );
        assert!(!error.description().contains("face_"));
        assert!(!error.description().contains("refused"));
    }

    #[test]
    fn a_zero_code_is_not_called_a_refusal() {
        let error = WatchfaceManageError::NotApplied {
            operation: "activate",
            code: Some(0),
            result: result_note(Some(0)),
            read: Box::new(read_document(&[], &BTreeMap::new())),
        };
        assert!(error.description().contains("did not apply"));
        assert!(error.description().contains("7f = 0x00000000"));
        assert!(!error.description().contains("refused"));
    }

    #[test]
    fn result_notes_missing_and_present_codes() {
        assert_eq!(result_note(None), "no 7f result");
        assert_eq!(result_note(Some(0)), "7f = 0x00000000");
        assert_eq!(result_note(Some(100_000)), "7f = 0x000186a0");
    }
}
