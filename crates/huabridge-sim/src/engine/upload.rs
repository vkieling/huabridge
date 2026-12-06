//! Music upload behaviour: cut-offs, rounds, resumes and unsolicited pushes.

use std::sync::{Arc, Mutex, MutexGuard};

use huabridge_proto::message::Message;

use super::{DATASYNC_CONFIG_COMMAND, DATASYNC_SERVICE, SimWatch};

/// Service of the music upload (`28`).
pub(super) const UPLOAD_SERVICE: u8 = 0x28;
/// `28/02` file info.
const FILE_INFO: u8 = 0x02;
/// `28/05` next-chunk request.
const NEXT_CHUNK: u8 = 0x05;
/// `28/06` chunk payload.
pub(super) const UPLOAD_CHUNK_COMMAND: u8 = 0x06;
/// Service of the music metadata exchange (`25`).
const MUSIC_SERVICE: u8 = 0x25;
/// `25/09` track metadata request.
const MUSIC_FILE_INFO: u8 = 0x09;

/// Service of the unsolicited push the virtual watch injects during a music upload: DataSync.
pub const UPLOAD_PUSH_SERVICE: u8 = DATASYNC_SERVICE;
/// Command of that push: `DataSync.ConfigCommand`, watch-initiated.
pub const UPLOAD_PUSH_COMMAND: u8 = DATASYNC_CONFIG_COMMAND;
/// Dummy body of the injected push.
///
/// The Fit 4's `37/01` body was never captured and `docs/data/fit4-observed.md` records no payload
/// details, so the client must ignore the bytes. One empty TLV field keeps it well formed.
pub const UPLOAD_PUSH_PAYLOAD: [u8; 2] = [0x01, 0x00];

/// Where a virtual watch ends an upload connection.
///
/// Mimics the Fit 4's live cut-off (2026-11-22): after this point the watch answers the host with a
/// burst of plaintext `28/06` frames carrying only a `7f` code, and then nothing. The connection is
/// not closed; the host has to notice and reconnect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadCutoff {
    /// Answer the `28/04` consult, then cut instead of asking for the first chunk.
    ///
    /// The connection stores no bytes, which is what a no-progress test needs.
    BeforeFirstChunk,
    /// Accept this many bytes on one connection, then cut.
    ///
    /// Like the Fit 4's 26 s limit, the allowance is per connection: a resumed connection may
    /// carry this many bytes again.
    AfterBytes(u32),
}

/// Size of one `28/06` sub-packet and of one `28/05` request, as the virtual watch asks them.
///
/// The default is the synthetic watch's own 4,096-byte unit and request. [`UploadRound::FIT_4`] is
/// the live Fit 4's pair: 935-byte sub-packets, eight per round (`7480 = 8 × 935`). It exists so
/// the batching path can be exercised with the round shape the live measurement will use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadRound {
    /// `28/04` tag `05`, the largest bytes in one `28/06` sub-packet.
    pub unit_size: u32,
    /// `28/05` tag `03`, the largest bytes one request asks for (`8 × 935` on the Fit 4).
    pub chunk_size: u32,
}

impl UploadRound {
    /// The live Fit 4's observed round.
    pub const FIT_4: Self = Self {
        unit_size: 935,
        chunk_size: 7_480,
    };
}

impl Default for UploadRound {
    fn default() -> Self {
        Self {
            unit_size: crate::areas::other::UPLOAD_UNIT_SIZE,
            chunk_size: crate::areas::other::UPLOAD_CHUNK_SIZE,
        }
    }
}

/// What a virtual watch does with a `28/02` for a file an earlier connection left unfinished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadResumeMode {
    /// Keep the stored bytes: the next `28/04`/`28/05` continue at that offset.
    Continue,
    /// Forget them: the next upload starts at zero.
    Restart,
    /// Refuse the second announcement with `140008` (file already exists).
    Refuse,
}

/// Bytes one cut connection left on the virtual watch, shared by every watch a test starts.
///
/// A fresh [`SimTransport`](crate::transport::SimTransport) builds a fresh [`SimWatch`], so a test
/// that reconnects hands the same carry to both configs; the second watch then behaves like the
/// real one, which remembers a partial upload across connections.
#[derive(Clone, Default)]
pub struct UploadCarry {
    stored: Arc<Mutex<Option<CarriedUpload>>>,
}

/// One partial upload kept between connections.
#[derive(Debug, Clone)]
pub(crate) struct CarriedUpload {
    /// File name announced in `28/02`.
    pub(crate) file_name: String,
    /// Declared size from `28/02`.
    pub(crate) declared_size: u32,
    /// Bytes the watch accepted before the cut.
    pub(crate) bytes: Vec<u8>,
}

impl std::fmt::Debug for UploadCarry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let guard = self.lock();
        match guard.as_ref() {
            Some(upload) => formatter
                .debug_struct("UploadCarry")
                .field("file_name", &upload.file_name)
                .field("declared_size", &upload.declared_size)
                .field("stored_bytes", &upload.bytes.len())
                .finish(),
            None => formatter.write_str("UploadCarry(empty)"),
        }
    }
}

impl UploadCarry {
    /// An empty carry: the first connection has nothing to continue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Option<CarriedUpload>> {
        self.stored
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Bytes the watch kept from the last cut connection, when it kept any.
    #[must_use]
    pub fn stored_bytes(&self) -> Option<usize> {
        self.lock().as_ref().map(|upload| upload.bytes.len())
    }

    /// File name of the kept upload, when there is one.
    #[must_use]
    pub fn stored_file_name(&self) -> Option<String> {
        self.lock().as_ref().map(|upload| upload.file_name.clone())
    }

    /// The kept bytes when they belong to this file, as `28/02` announces it.
    pub(crate) fn matching(&self, file_name: &str, declared_size: u32) -> Option<Vec<u8>> {
        self.lock().as_ref().and_then(|upload| {
            (upload.file_name == file_name && upload.declared_size == declared_size)
                .then(|| upload.bytes.clone())
        })
    }

    /// Records the bytes a cut connection leaves behind.
    pub(crate) fn store(&self, file_name: &str, declared_size: u32, bytes: Vec<u8>) {
        *self.lock() = Some(CarriedUpload {
            file_name: file_name.to_owned(),
            declared_size,
            bytes,
        });
    }

    /// Drops the kept upload, for a restart or a finished file.
    pub(crate) fn clear(&self) {
        *self.lock() = None;
    }
}

/// How a virtual watch resumes an upload, and where it keeps the bytes between connections.
#[derive(Debug, Clone)]
pub struct UploadResume {
    /// What a second `28/02` does.
    pub mode: UploadResumeMode,
    /// Bytes the watch keeps when a connection is cut.
    pub carry: UploadCarry,
}

impl UploadResume {
    /// Builds one resume behaviour over a fresh carry.
    #[must_use]
    pub fn new(mode: UploadResumeMode) -> Self {
        Self {
            mode,
            carry: UploadCarry::new(),
        }
    }
}

/// When a virtual watch asks for the uploaded track's title and artist (`25/09`).
///
/// The 2026-11-23 live upload completed its transfer, and the host closed the connection right
/// after acknowledging `28/07`; **no `25/09` ever arrived** and the watch stored the file under its
/// own UUID name with that name as title and no artist (`docs/data/music-upload.md`, "Track
/// metadata"). A `25/09` can be answered at any point while the connection stays open and the
/// announced track outlives the file-upload state, so both orders are possible; the model starts
/// with the observed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicMetadataTiming {
    /// After the host acknowledged the completed file (`28/07`), the live default.
    #[default]
    AfterCompletion,
    /// Between the file hash (`28/03`) and the upload consult (`28/04`).
    BeforeCompletion,
    /// Never, so the watch stores the track with its own defaults.
    Never,
}

/// What a virtual watch calls the file it stored, which it reports in `25/09` tag `02`.
///
/// The original display name is sent in `28/02` and a strict client matches the request's name
/// against exactly that. The Fit 4 renamed the uploaded file to a
/// UUID (`fetch music` on 2026-11-23 listed `file = <uuid>.mp3`), so a watch can report a name the
/// host never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicStoredName {
    /// The name the host sent in `28/02`.
    Announced,
    /// The watch's own UUID name, the live observation.
    #[default]
    Uuid,
}

/// Where the virtual watch injects its unsolicited `37/01` upload pushes.
///
/// Mirrors the points a real Fit 4 was seen pushing at during a long session: while the host waits
/// for a reply, after the file announcement, between chunks and before the metadata request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadPushPoint {
    /// Before the `28/02` acknowledgement, so the host reads it while waiting for that reply.
    BeforeFileInfoAck,
    /// After the `28/02` acknowledgement, in the same batch as the `28/03` file-id request.
    AfterFileInfo,
    /// Before every `28/05` chunk request, between two chunks.
    BetweenChunks,
    /// Immediately before the `25/09` metadata request.
    BeforeMetadata,
}

/// The unsolicited upload pushes a watch injects: where, and how many each time.
///
/// Follows the `drop-mid-file` fault pattern: [`SimConfig`](super::SimConfig) carries the option and the engine
/// applies it to the reply batch. The default is no push, so every other scenario and the fixture
/// export stay byte-identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadPushes {
    /// Point in the upload where the pushes are injected.
    pub point: UploadPushPoint,
    /// Pushes per injection; a value above the client's skip limit is a flood.
    pub count: u32,
}

impl SimWatch {
    /// Adds the configured unsolicited `37/01` pushes to the batch answering `request`.
    ///
    /// The pushes are ordinary watch-to-host messages, so they travel sealed in the same batch as
    /// the reply they follow (or precede) and the client must skip them without a reply. Nothing is
    /// injected unless [`SimConfig::upload_pushes`](super::SimConfig::upload_pushes) is set.
    pub(super) fn inject_upload_pushes(&self, request: &Message, replies: &mut Vec<Message>) {
        let Some(fault) = self.config.upload_pushes else {
            return;
        };
        if request.service != UPLOAD_SERVICE {
            return;
        }
        let pushes: Vec<Message> = (0..fault.count)
            .map(|_| {
                Message::new(
                    UPLOAD_PUSH_SERVICE,
                    UPLOAD_PUSH_COMMAND,
                    UPLOAD_PUSH_PAYLOAD.to_vec(),
                )
            })
            .collect();
        match fault.point {
            // Same batch, ahead of the acknowledgement: the host is waiting for `28/02` when it
            // reads these.
            UploadPushPoint::BeforeFileInfoAck if request.command == FILE_INFO => {
                insert_pushes(replies, 0, pushes);
            }
            // Same batch, after the acknowledgement and before the `28/03` file-id request.
            UploadPushPoint::AfterFileInfo if request.command == FILE_INFO => {
                let index = replies.len();
                insert_pushes(replies, index, pushes);
            }
            // Between two chunks: only when the host's chunk is answered by the next `28/05`.
            UploadPushPoint::BetweenChunks
                if request.command == UPLOAD_CHUNK_COMMAND
                    && replies.iter().any(|reply| reply.command == NEXT_CHUNK) =>
            {
                insert_pushes(replies, 0, pushes);
            }
            // Immediately ahead of the `25/09` metadata request, whether the watch asks for it
            // before the consult or after the `28/07` completion.
            UploadPushPoint::BeforeMetadata => {
                if let Some(index) = replies.iter().position(|reply| {
                    reply.service == MUSIC_SERVICE && reply.command == MUSIC_FILE_INFO
                }) {
                    insert_pushes(replies, index, pushes);
                }
            }
            _ => {}
        }
    }
}

/// Inserts `pushes` into `replies` at `index`, keeping the order of the existing messages.
fn insert_pushes(replies: &mut Vec<Message>, index: usize, pushes: Vec<Message>) {
    let tail = replies.split_off(index);
    replies.extend(pushes);
    replies.extend(tail);
}
