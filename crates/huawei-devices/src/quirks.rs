//! Documented per-model protocol deviations.
//!
//! Every flag names the Fit 4 behaviour recorded in `docs/data/fit4-observed.md` or
//! `docs/fit4-connection-flow.md`. Flags stay off for models where the behaviour was not
//! observed; Gadgetbridge stays the spec until a real-watch trace says otherwise.

use serde::{Deserialize, Serialize};

/// Quirks of one watch model. Each field is documented with the observation it encodes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quirks {
    // --- docs/fit4-connection-flow.md -------------------------------------------------------
    /// LinkParams replies omit tags `08` (authentication algorithm) and `0c` (encryption
    /// method); both must default to `0x00` as Gadgetbridge's `DeviceConfig.LinkParams` does.
    pub missing_link_parameter_security_tags: bool,
    /// HiChain JSON payloads are NUL-terminated. The trailing zeros must be stripped before
    /// parsing, unlike Android's `org.json`.
    pub hichain_json_nul_terminated: bool,
    /// The op-2 HiChain result frame echoes request id `0000000000000000` instead of the
    /// request's id; the non-JSON result frame is matched by its tag-`02` operation code.
    pub hichain_op2_result_zero_request_id: bool,
    /// Unsolicited pushes (`01/3d`, `37/04`, `0f/04`) arrive in the same read batch as the
    /// reply to the request in flight.
    pub unsolicited_pushes_share_read_batch: bool,

    // --- docs/data/fit4-observed.md ---------------------------------------------------------
    /// `01/07` (product info) and `01/08` (battery) are refused with `7F = 0x000186AA` unless
    /// sent inside the transaction envelope; Gadgetbridge sends them unencrypted.
    pub device_reads_must_be_encrypted: bool,
    /// `2C/04` block requests for `sequence_data` must repeat dictionary id `700013` in tag
    /// `04`; without it the watch sends no data.
    pub sequence_data_block_needs_dictionary_id: bool,
    /// `17/07` for a very wide window returns `0x0001E079`; the caller must treat it as "no
    /// workouts" and split the window.
    pub wide_workout_window_returns_error: bool,
    /// The dictionary sleep file can be stale; recent nights may only exist in `07/0D`.
    pub dictionary_sleep_file_can_be_stale: bool,
    /// Basic `07/0D` records carry codes other than Gadgetbridge's sleep codes `6/7` (observed:
    /// `0–4`, short daytime periods). Only `6/7` count as sleep (`codec::sleep::is_sleep`); the
    /// other codes are kept as raw `typeCode` and never shown as sleep (2026-11-22).
    pub basic_sleep_stage_codes_differ: bool,
    /// A P2P dictionary request answered only with `cmd 3` code `0xCF` means "nothing to send",
    /// not an error.
    pub p2p_ack_is_not_data: bool,
    /// `<n>_pdr.bin` requests can be answered by a `2C/01` reply without a file id. Not reproduced
    /// after 2026-11-22: the earlier observation was most likely the `0x000186A4` session limit.
    pub pdr_reply_without_file_id: bool,

    // --- docs/data/music-upload.md ----------------------------------------------------------
    /// The watch can ask for a track's metadata under a different file name (its stored UUID)
    /// than the one announced in `28/02`; the host answers it because exactly one upload is in
    /// flight. Gadgetbridge only answers when the names match.
    pub music_metadata_name_can_differ: bool,
}

impl Quirks {
    /// No documented deviations: Gadgetbridge behaviour applies unchanged.
    pub const NONE: Quirks = Quirks {
        missing_link_parameter_security_tags: false,
        hichain_json_nul_terminated: false,
        hichain_op2_result_zero_request_id: false,
        unsolicited_pushes_share_read_batch: false,
        device_reads_must_be_encrypted: false,
        sequence_data_block_needs_dictionary_id: false,
        wide_workout_window_returns_error: false,
        dictionary_sleep_file_can_be_stale: false,
        basic_sleep_stage_codes_differ: false,
        p2p_ack_is_not_data: false,
        pdr_reply_without_file_id: false,
        music_metadata_name_can_differ: false,
    };

    /// Every quirk observed on the development Watch Fit 4.
    pub const WATCH_FIT_4: Quirks = Quirks {
        missing_link_parameter_security_tags: true,
        hichain_json_nul_terminated: true,
        hichain_op2_result_zero_request_id: true,
        unsolicited_pushes_share_read_batch: true,
        device_reads_must_be_encrypted: true,
        sequence_data_block_needs_dictionary_id: true,
        wide_workout_window_returns_error: true,
        dictionary_sleep_file_can_be_stale: true,
        basic_sleep_stage_codes_differ: true,
        p2p_ack_is_not_data: true,
        pdr_reply_without_file_id: true,
        music_metadata_name_can_differ: true,
    };

    /// Counts enabled flags; useful for registry tests and `--json` output.
    pub fn enabled_count(&self) -> usize {
        [
            self.missing_link_parameter_security_tags,
            self.hichain_json_nul_terminated,
            self.hichain_op2_result_zero_request_id,
            self.unsolicited_pushes_share_read_batch,
            self.device_reads_must_be_encrypted,
            self.sequence_data_block_needs_dictionary_id,
            self.wide_workout_window_returns_error,
            self.dictionary_sleep_file_can_be_stale,
            self.basic_sleep_stage_codes_differ,
            self.p2p_ack_is_not_data,
            self.pdr_reply_without_file_id,
            self.music_metadata_name_can_differ,
        ]
        .into_iter()
        .filter(|flag| *flag)
        .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit4_enables_every_documented_quirk() {
        assert_eq!(Quirks::NONE.enabled_count(), 0);
        // Seven quirks from docs/data/fit4-observed.md, four from
        // docs/fit4-connection-flow.md and one from docs/data/music-upload.md.
        assert_eq!(Quirks::WATCH_FIT_4.enabled_count(), 12);
    }

    #[test]
    fn fit4_flags_are_individually_documented() {
        let fit4 = Quirks::WATCH_FIT_4;
        assert!(fit4.missing_link_parameter_security_tags);
        assert!(fit4.hichain_json_nul_terminated);
        assert!(fit4.hichain_op2_result_zero_request_id);
        assert!(fit4.unsolicited_pushes_share_read_batch);
        assert!(fit4.device_reads_must_be_encrypted);
        assert!(fit4.sequence_data_block_needs_dictionary_id);
        assert!(fit4.wide_workout_window_returns_error);
        assert!(fit4.dictionary_sleep_file_can_be_stale);
        assert!(fit4.basic_sleep_stage_codes_differ);
        assert!(fit4.p2p_ack_is_not_data);
        assert!(fit4.pdr_reply_without_file_id);
        assert!(fit4.music_metadata_name_can_differ);
    }
}
