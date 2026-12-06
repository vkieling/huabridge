//! Faults and refusals a virtual watch can play.

use super::{ACCOUNT_COMMAND, ACCOUNT_SERVICE, SimWatch};

/// One arbitrary unsolicited watch push injected into a request's reply batch.
///
/// The live Fit 4 pushes messages the host never asked for: `34/01` arrived during the music
/// capability read (2026-11-29), and DataSync events (`37/02`) arrive on ordinary connections.
/// Each entry names the request whose batch carries the push and the pushed service/command, so a
/// test can reproduce one exact live interleaving without a new fault variant. The default is no
/// injected push, so every scenario and the fixture export stay byte-identical.
///
/// The push body is a synthetic, empty TLV field: the host must skip it without parsing, and the
/// real bodies were never captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectedPush {
    /// Service of the host request whose reply batch carries the push.
    pub request_service: u8,
    /// Command of that request.
    pub request_command: u8,
    /// Service of the pushed watch message.
    pub service: u8,
    /// Command of the pushed watch message.
    pub command: u8,
    /// Copies injected into every matching reply batch.
    pub count: u32,
}

impl InjectedPush {
    /// One copy of `push` after every reply to `request`.
    #[must_use]
    pub const fn new(request: (u8, u8), push: (u8, u8)) -> Self {
        Self {
            request_service: request.0,
            request_command: request.1,
            service: push.0,
            command: push.1,
            count: 1,
        }
    }

    /// Sets how many copies every matching reply batch carries.
    #[must_use]
    pub const fn with_count(mut self, count: u32) -> Self {
        self.count = count;
        self
    }
}

/// A connection stage a [`LinkFault`] can end the link after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStage {
    /// `01/01` link parameters.
    LinkParameters,
    /// `01/16` device status.
    DeviceStatus,
    /// `01/33` security negotiation.
    Negotiation,
    /// Any HiChain classic, Lite or legacy authentication command.
    Authentication,
    /// The `01/02`/`01/03`/`01/37` capability discovery.
    Capabilities,
    /// The `1a/05` account submission.
    Account,
    /// Any other post-authentication command, including the first area read.
    Session,
}

impl LinkStage {
    /// The stage a host request belongs to.
    #[must_use]
    pub fn of(service: u8, command: u8) -> Self {
        match (service, command) {
            (crate::auth::SERVICE, crate::auth::LINK_PARAMETERS) => Self::LinkParameters,
            (crate::auth::SERVICE, crate::auth::DEVICE_STATUS) => Self::DeviceStatus,
            (crate::auth::SERVICE, crate::auth::SECURITY_NEGOTIATION) => Self::Negotiation,
            (crate::auth::SERVICE, 0x2c | 0x13 | 0x28 | 0x0e | 0x0f) => Self::Authentication,
            (0x01, 0x02 | 0x03 | 0x37) => Self::Capabilities,
            (ACCOUNT_SERVICE, ACCOUNT_COMMAND) => Self::Account,
            _ => Self::Session,
        }
    }
}

/// Where a virtual watch drops its link.
///
/// Every fault is deterministic: it depends only on the bytes and commands this connection
/// received, never on the clock. A drop closes the link after the reply already produced for the
/// triggering request, so the host sees the reply and then a clean end of stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFault {
    /// Deliver at most this many host-to-watch bytes, then close. The tail of the crossing write is
    /// lost, so a partial frame can reach the watch, exactly like a cut RFCOMM link.
    AfterBytes(usize),
    /// Reply to this many decoded host messages, then close.
    AfterFrames(u32),
    /// Reply to the first request of this stage, then close.
    AfterStage(LinkStage),
}

/// The one-shot corruption a virtual watch applies to its first reply batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFault {
    /// Write only this many bytes of the batch and then go silent. The link stays open, so the host
    /// must reach its own deadline instead of seeing end of stream.
    Truncate(usize),
    /// Write the batch, then write it again.
    Duplicate,
}

/// Where an unsolicited `37/02` DataSync push lands relative to the session reply it accompanies.
///
/// The push is a well-formed message the host must skip without answering. The default (no fault)
/// is no push at all, and [`InjectedPush`] keeps its own placement for named requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushFault {
    /// The push precedes the reply in the same read batch, so the host sees it while it waits.
    BeforeReply,
    /// The push is held and prepended to the next session reply batch.
    NextBatch,
}

/// One command the engine refused because the policy does not allow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Violation {
    /// Service of the refused command.
    pub service: u8,
    /// Command that was refused.
    pub command: u8,
}

impl Violation {
    /// Records one refused host-to-watch command.
    #[must_use]
    pub fn new(service: u8, command: u8) -> Self {
        Self { service, command }
    }
}

impl SimWatch {
    /// Applies the one-shot [`ReplyFault`] to a non-empty batch.
    pub(super) fn apply_reply_fault(&mut self, mut bytes: Vec<u8>) -> Vec<u8> {
        if self.reply_fault_used || bytes.is_empty() {
            return bytes;
        }
        let Some(fault) = self.config.reply_fault else {
            return bytes;
        };
        self.reply_fault_used = true;
        match fault {
            ReplyFault::Truncate(length) => {
                bytes.truncate(length);
                bytes
            }
            ReplyFault::Duplicate => {
                let copy = bytes.clone();
                bytes.extend_from_slice(&copy);
                bytes
            }
        }
    }
}
