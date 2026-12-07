//! One decrypted session request routed to the account reply or an area responder.

use std::sync::Arc;

use huabridge_proto::crypto::envelope::is_encrypted_envelope;
use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;

use crate::areas::{
    self,
    activity::ActivityResponder,
    capabilities::CapabilitiesResponder,
    device::DeviceResponder,
    files::FilesResponder,
    other::{self, OtherResponder},
    p2p::P2pResponder,
    sleep::SleepResponder,
    workouts::WorkoutsResponder,
};
use crate::dataset::SimDataset;
use crate::{Responder, Scenario};

use super::upload::{UPLOAD_CHUNK_COMMAND, UPLOAD_SERVICE};
use super::{
    ACCOUNT_COMMAND, ACCOUNT_SERVICE, Batch, DATASYNC_CONFIG_COMMAND, DATASYNC_EVENT_COMMAND,
    DATASYNC_SERVICE, DropState, EngineError, INJECTED_PUSH_PAYLOAD, PushFault, SimConfig,
    SimWatch,
};

/// Cut-out point for the `drop-mid-file` scenario: half the first file's size.
const DROP_FRACTION_DENOMINATOR: u32 = 2;

/// Service/command of the synthetic push used by [`PushFault`]: the DataSync event `37/02`.
const PUSH_FAULT_PUSH: (u8, u8) = (DATASYNC_SERVICE, DATASYNC_EVENT_COMMAND);

/// `01/10` PhoneInfo: a watch-initiated request the host may answer.
const PHONE_INFO_COMMAND: u8 = 0x10;

impl SimWatch {
    /// One post-authentication request: decrypt, dispatch and seal the replies.
    pub(super) fn dispatch_session(&mut self, request: &Message) -> Result<Batch, EngineError> {
        let encrypted = is_encrypted_envelope(&request.payload);
        if encrypted && !self.config.model.transactions_encrypted() {
            // The MagicWatch 2 reads plaintext requests; a sealed one is a client that ignored
            // the profile. Flag it and close instead of inventing a watch-side decryption.
            self.sealed_on_plaintext_model = true;
            return Ok(Batch::closing());
        }
        let payload = if encrypted {
            let cipher = self.cipher.as_ref().ok_or(EngineError::NotAuthenticated)?;
            cipher.open(&request.payload)?
        } else {
            request.payload.clone()
        };
        let message = Message::new(request.service, request.command, payload);
        self.context.encrypted = encrypted;
        // The one time write this host may send: `pair` on a legacy watch. Recorded before the
        // reply is built, so a test sees the command even when the responder is configured off.
        if message.service == 0x01 && message.command == 0x05 {
            self.time_set = true;
        }

        let mut replies = if self.session_limit_cut(&message) {
            self.session_limit_replies(&message)
        } else if self.config.ignore_command == Some((message.service, message.command)) {
            Vec::new()
        } else {
            self.answer(&message)
        };
        let delayed = std::mem::take(&mut self.pending_pushes);
        self.injected_pushes_sent = self
            .injected_pushes_sent
            .saturating_add(u32::try_from(delayed.len()).unwrap_or(u32::MAX));
        replies.splice(0..0, delayed);
        self.apply_scenario_push(&mut replies);
        let close = self.apply_drop_mid_file(&message, &mut replies);
        self.inject_upload_pushes(&message, &mut replies);
        self.inject_unsolicited(&message, &mut replies);
        self.context.commands_served = self.context.commands_served.saturating_add(1);
        self.served.push((message.service, message.command));

        // The Fit 4's upload cut-off burst goes out clear even on an encrypted session (live trace
        // 2026-11-22: plaintext `28/06` frames with a `7f` tag). Only an armed upload fault
        // produces watch-to-host `28/06` messages, so no other reply can take this path.
        let plaintext_burst = self.upload_fault_armed()
            && replies.iter().any(|reply| {
                reply.service == UPLOAD_SERVICE && reply.command == UPLOAD_CHUNK_COMMAND
            });
        if encrypted && !plaintext_burst {
            let cipher = self.cipher.as_mut().ok_or(EngineError::NotAuthenticated)?;
            let mut sealed = Vec::with_capacity(replies.len());
            for reply in replies {
                let payload = cipher.seal(&reply.payload, &self.reply_random)?;
                sealed.push(Message::new(reply.service, reply.command, payload));
            }
            replies = sealed;
        }

        Ok(Batch {
            messages: replies,
            close,
        })
    }

    /// Routes one decrypted session request to the account reply or an area responder.
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        if request.service == 0x01 && request.command == PHONE_INFO_COMMAND {
            // The host's `01/10` answer is not answered either.
            return Vec::new();
        }
        if request.service == DATASYNC_SERVICE && request.command == DATASYNC_CONFIG_COMMAND {
            // The host's `37/01` answer to the watch's own config request; the watch records it and
            // says nothing back (`SendDataSyncConfigCommand` sets `addToResponse = false`).
            return Vec::new();
        }
        if request.service == ACCOUNT_SERVICE && request.command == ACCOUNT_COMMAND {
            // The reply itself was never captured (`docs/fit4-connection-flow.md`, open points),
            // so the default answer is an empty TLV body plus the two pushes the Fit 4 sends in
            // the same batch. Documented as a gap in `docs/sim.md`; a diagnostic evidence run can
            // arm a synthetic body to prove the bundle records its shape.
            let mut replies = vec![Message::new(
                ACCOUNT_SERVICE,
                ACCOUNT_COMMAND,
                other::account_reply_body(self.config.account_reply),
            )];
            if self.config.model.account_pushes() {
                let pushes = other::account_pushes();
                self.account_pushes_sent = self
                    .account_pushes_sent
                    .saturating_add(u32::try_from(pushes.len()).unwrap_or(0));
                replies.extend(pushes);
            }
            return replies;
        }
        if let Some(replies) = self.capabilities.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.device.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.activity.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.sleep.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.workouts.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.files.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.p2p.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.other.handle(request, &mut self.context) {
            return replies;
        }
        // Policy allows the command but the virtual watch does not implement it (contacts on the
        // observed Fit 4, for example). Answer with the no-data result instead of hanging the
        // client; `areas::other` leaves unadvertised services to the engine for exactly this.
        vec![areas::error_reply(request, areas::RESULT_NO_DATA)]
    }

    /// Records the `1a/05` submission and reports whether the modelled session window is spent.
    ///
    /// The window is the Fit 4's account judgment: without the submission every live connection
    /// was cut about 26 s after it opened, and the cut disappeared once `1a/05` was sent
    /// (`docs/data/fit4-observed.md` quirk 8). The synchronous engine counts served commands
    /// instead of seconds. Once the count is reached and no `1a/05` arrived, the connection ends
    /// like the live cut: an upload gets the plaintext `28/06` burst and goes silent, every other
    /// command a `7f = 100004` refusal that a resumable reader reconnects from.
    fn session_limit_cut(&mut self, message: &Message) -> bool {
        if message.service == ACCOUNT_SERVICE && message.command == ACCOUNT_COMMAND {
            self.account_submitted = true;
            return false;
        }
        self.config
            .session_limit
            .is_some_and(|limit| !self.account_submitted && self.context.commands_served >= limit)
    }

    /// The reply the modelled session window sends once it is spent.
    fn session_limit_replies(&mut self, message: &Message) -> Vec<Message> {
        if message.service == UPLOAD_SERVICE {
            self.other.session_cut()
        } else {
            vec![areas::error_reply(message, areas::RESULT_SESSION_TOO_LONG)]
        }
    }

    /// Applies the `drop-mid-file` fault and reports whether the link must close.
    fn apply_drop_mid_file(&mut self, request: &Message, replies: &mut Vec<Message>) -> bool {
        if self.config.scenario != Scenario::DropMidFile {
            return false;
        }
        if request.service == 0x2c
            && request.command == 0x01
            && self.drop_state.is_none()
            && let Some(reply) = replies.first()
            && let Ok(tlv) = Tlv::parse(&reply.payload)
            && let (Some(file_id), Some(size)) = (
                tlv.first(0x03).and_then(areas::be_int),
                tlv.first(0x04).and_then(areas::be_int),
            )
            && let Ok(file_id) = u8::try_from(file_id)
        {
            self.drop_state = Some(DropState {
                file_id,
                size,
                sent: 0,
            });
            return false;
        }

        let Some(mut state) = self.drop_state else {
            return false;
        };
        if request.service != 0x2c || request.command != 0x04 {
            return false;
        }
        let requested_file = Tlv::parse(&request.payload)
            .ok()
            .and_then(|tlv| tlv.first(0x01).and_then(areas::be_int))
            .and_then(|value| u8::try_from(value).ok());
        if requested_file != Some(state.file_id) {
            return false;
        }

        let half = state.size / DROP_FRACTION_DENOMINATOR;
        let mut keep = 0_usize;
        for reply in replies.iter() {
            keep += 1;
            if reply.service == 0x2c && reply.command == 0x05 {
                let data = reply
                    .payload
                    .len()
                    .saturating_sub(areas::files::PUSH_HEADER_LEN);
                state.sent = state
                    .sent
                    .saturating_add(u32::try_from(data).unwrap_or(u32::MAX));
            }
            if state.sent >= half {
                break;
            }
        }
        replies.truncate(keep);
        self.drop_state = Some(state);
        state.sent >= half
    }

    /// True when an upload fault may produce the plaintext cut-off burst.
    fn upload_fault_armed(&self) -> bool {
        self.config.upload_cutoff.is_some() || self.config.session_limit.is_some()
    }

    /// Appends the configured arbitrary pushes to the batch answering `request`.
    ///
    /// The message travels sealed in the same batch as the reply, exactly like the live watch's
    /// unprompted pushes, and the host must skip it without answering. Nothing is injected unless
    /// [`SimConfig::injected_pushes`] names this request.
    fn inject_unsolicited(&mut self, request: &Message, replies: &mut Vec<Message>) {
        let mut pushed = 0_u32;
        for injection in &self.config.injected_pushes {
            if injection.request_service != request.service
                || injection.request_command != request.command
            {
                continue;
            }
            for _ in 0..injection.count {
                replies.push(Message::new(
                    injection.service,
                    injection.command,
                    INJECTED_PUSH_PAYLOAD.to_vec(),
                ));
                pushed = pushed.saturating_add(1);
            }
        }
        self.injected_pushes_sent = self.injected_pushes_sent.saturating_add(pushed);
    }

    /// Places the scenario's unsolicited `37/02` push relative to this reply batch.
    ///
    /// `BeforeReply` inserts it at the front of the batch the host is already waiting on;
    /// `NextBatch` holds it until the next session request, which is what a watch that interleaves
    /// a delayed push looks like. Both travel sealed with the batch they join.
    fn apply_scenario_push(&mut self, replies: &mut Vec<Message>) {
        let Some(fault) = self.config.push_fault else {
            return;
        };
        // A host answer (`01/10`, the `37/01` reply) is not a watch reply batch; a real watch does
        // not start its push stream because the host answered one of its requests.
        if replies.is_empty() {
            return;
        }
        let push = Message::new(
            PUSH_FAULT_PUSH.0,
            PUSH_FAULT_PUSH.1,
            INJECTED_PUSH_PAYLOAD.to_vec(),
        );
        match fault {
            PushFault::BeforeReply => {
                replies.insert(0, push);
                self.injected_pushes_sent = self.injected_pushes_sent.saturating_add(1);
            }
            PushFault::NextBatch => self.pending_pushes.push(push),
        }
    }
}

/// Area responders in dispatch order.
pub(super) fn responders(
    dataset: Arc<SimDataset>,
    config: &SimConfig,
) -> (
    CapabilitiesResponder,
    DeviceResponder,
    ActivityResponder,
    SleepResponder,
    WorkoutsResponder,
    FilesResponder,
    P2pResponder,
    OtherResponder,
) {
    let ecg = dataset.capabilities.expanded.contains(&106);
    let mut files =
        FilesResponder::new(Arc::clone(&dataset), config.link_parameters.slice_size).with_ecg(ecg);
    if let Some(replay) = config.replay.clone() {
        files = files.with_replay(replay);
    }
    (
        CapabilitiesResponder::new(Arc::clone(&dataset)),
        DeviceResponder::new(Arc::clone(&dataset)),
        ActivityResponder::new(Arc::clone(&dataset)),
        SleepResponder::new(Arc::clone(&dataset)),
        WorkoutsResponder::new(Arc::clone(&dataset)),
        files,
        P2pResponder::new(),
        OtherResponder::new(dataset)
            .with_upload(config.upload_cutoff, config.upload_resume.clone())
            .with_upload_round(config.upload_round.unwrap_or_default())
            .with_music_metadata(config.music_metadata_timing, config.music_stored_name)
            .with_music_library(config.music_library.clone())
            .with_music_operation_echo(config.music_operation_echo)
            .with_music_page_fault(config.music_page_fault)
            .with_watchfaces(config.watchfaces.clone())
            .with_watchface_operation(config.watchface_operation)
            .with_watchface_reread_fault(config.watchface_reread_fault)
            .with_event_alarms(config.event_alarms.clone())
            .with_alarm_write(config.alarm_write),
    )
}
