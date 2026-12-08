//! Documented per-model protocol deviations.
//!
//! Every flag names the behaviour recorded in the document it cites: the Fit 4 documents
//! (`docs/data/fit4-observed.md`, `docs/fit4-connection-flow.md`), the music-upload notes or the
//! Honor MagicWatch 2 observations (`docs/devices/honor-magicwatch-2.md`). Flags stay off for
//! models where the behaviour was not observed; the documented behaviour stays the spec until a
//! real-watch trace says otherwise.

use serde::{Deserialize, Serialize};

/// Declares [`Quirks`] from one entry per flag: field doc, field name, source document.
///
/// The struct, its serde shape, [`Quirks::NONE`], [`Quirks::ALL_ON`], [`Quirks::enabled_count`]
/// and [`Quirks::iter`] all come from the same list, so a flag cannot be added, counted or
/// reported without naming the document that records it. The per-model constants below the
/// invocation (`WATCH_FIT_4`, `HONOR_MAGICWATCH_2`) name their flags explicitly: a model's
/// observed set is not "every flag" once two models have their own observations.
macro_rules! quirks {
    ($(
        $(#[$field_doc:meta])*
        $field:ident => $source:literal,
    )*) => {
        /// Quirks of one watch model. Each field is documented with the observation it encodes.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Quirks {
            $(
                $(#[$field_doc])*
                pub $field: bool,
            )*
        }

        impl Quirks {
            /// No documented deviations: the documented behaviour applies unchanged.
            pub const NONE: Quirks = Quirks {
                $($field: false,)*
            };

            /// Every documented deviation enabled.
            pub const ALL_ON: Quirks = Quirks {
                $($field: true,)*
            };

            /// Counts enabled flags; useful for registry tests and `--json` output.
            pub fn enabled_count(&self) -> usize {
                [$(self.$field,)*]
                    .into_iter()
                    .filter(|flag| *flag)
                    .count()
            }

            /// Every flag as `(field name, source document, current value)`, in declaration order.
            pub fn iter(&self) -> impl Iterator<Item = (&'static str, &'static str, bool)> {
                [$( (stringify!($field), $source, self.$field), )*].into_iter()
            }
        }
    };
}

quirks! {
    /// LinkParams replies omit tags `08` (authentication algorithm) and `0c` (encryption
    /// method); both must default to `0x00`.
    missing_link_parameter_security_tags => "docs/fit4-connection-flow.md",
    /// HiChain JSON payloads are NUL-terminated. The trailing zeros must be stripped before
    /// parsing, unlike Android's `org.json`.
    hichain_json_nul_terminated => "docs/fit4-connection-flow.md",
    /// The op-2 HiChain result frame echoes request id `0000000000000000` instead of the
    /// request's id; the non-JSON result frame is matched by its tag-`02` operation code.
    hichain_op2_result_zero_request_id => "docs/fit4-connection-flow.md",
    /// Unsolicited pushes (`01/3d`, `37/04`, `0f/04`) arrive in the same read batch as the
    /// reply to the request in flight.
    unsolicited_pushes_share_read_batch => "docs/fit4-connection-flow.md",

    /// `2C/04` block requests for `sequence_data` must repeat dictionary id `700013` in tag
    /// `04`; without it the watch sends no data.
    sequence_data_block_needs_dictionary_id => "docs/data/fit4-observed.md",
    /// `17/07` for a very wide window returns `0x0001E079`; the caller must treat it as "no
    /// workouts" and split the window.
    wide_workout_window_returns_error => "docs/data/fit4-observed.md",
    /// The dictionary sleep file can be stale; recent nights may only exist in `07/0D`.
    dictionary_sleep_file_can_be_stale => "docs/data/fit4-observed.md",
    /// Basic `07/0D` records carry codes other than the sleep codes `6/7` (observed:
    /// `0–4`, short daytime periods). Only `6/7` count as sleep (`codec::sleep::is_sleep`); the
    /// other codes are kept as raw `typeCode` and never shown as sleep (2026-11-22).
    basic_sleep_stage_codes_differ => "docs/data/fit4-observed.md",
    /// A P2P dictionary request answered only with `cmd 3` code `0xCF` means "nothing to send",
    /// not an error.
    p2p_ack_is_not_data => "docs/data/fit4-observed.md",
    /// `<n>_pdr.bin` requests can be answered by a `2C/01` reply without a file id. Not reproduced
    /// after 2026-11-22: the earlier observation was most likely the `0x000186A4` session limit.
    pdr_reply_without_file_id => "docs/data/fit4-observed.md",

    /// The watch can ask for a track's metadata under a different file name (its stored UUID)
    /// than the one announced in `28/02`; the host answers it because exactly one upload is in
    /// flight. The strict rule only answers when the names match.
    music_metadata_name_can_differ => "docs/data/music-upload.md",

    /// The `01/01` LinkParams reply carries tags `01`–`05` only: no `07` support type. The
    /// client defaults the absent type to `0x00` and selects the legacy `01/13` digest
    /// (`docs/devices/honor-magicwatch-2.md`). Informational: the parser default and the session's
    /// LinkParams selector already produce the legacy path, so no consumer reads this flag.
    link_parameters_without_support_type => "docs/devices/honor-magicwatch-2.md",
    /// The watch advertises neither `1a/05` nor `1a/06`, so the account step skips itself from
    /// the capability answer and the pair completes without it
    /// (`docs/devices/honor-magicwatch-2.md`). Informational: the capability gate in
    /// `huabridge_session::connect::flow::submit_account` reads the watch's answer, not this flag.
    no_account_service => "docs/devices/honor-magicwatch-2.md",
    /// A legacy `pair` sets the clock once (`01/05`) after authentication; reads never do
    /// (`docs/devices/honor-magicwatch-2.md`). Informational: `huabridge_proto::policy` allows the
    /// one set-time for `Intent::Pair` on the legacy path, not through a quirk flag.
    set_time_once_at_pair => "docs/devices/honor-magicwatch-2.md",
    /// The watch refuses a new area connection 0.5 s after the previous one closed and accepts it
    /// after 1.5 s (`docs/devices/honor-magicwatch-2.md`). **Gated**: the desktop live sync reads
    /// it in `AppState::live_area_pause`; every other row keeps the session default.
    long_pause_between_area_connections => "docs/devices/honor-magicwatch-2.md",
    /// A music upload that closed ~50 ms after the `25/09` reply was transferred and acknowledged
    /// but never appeared in the watch's library (`docs/devices/honor-magicwatch-2.md`). **Gated**:
    /// the upload keeps the link open for a bounded time after that reply and logs what the watch
    /// sends, as the reference client, which never closes after an upload, would receive it.
    keep_link_after_music_metadata => "docs/devices/honor-magicwatch-2.md",
}

impl Quirks {
    /// Every quirk observed on the development Watch Fit 4.
    ///
    /// Deliberately not [`Quirks::ALL_ON`]: the Honor MagicWatch 2's flags above are its own
    /// observations and do not apply to the Fit family. A new Fit 4 observation must be added
    /// here, which the `enabled_count` test in this module catches.
    pub const WATCH_FIT_4: Quirks = Quirks {
        missing_link_parameter_security_tags: true,
        hichain_json_nul_terminated: true,
        hichain_op2_result_zero_request_id: true,
        unsolicited_pushes_share_read_batch: true,
        sequence_data_block_needs_dictionary_id: true,
        wide_workout_window_returns_error: true,
        dictionary_sleep_file_can_be_stale: true,
        basic_sleep_stage_codes_differ: true,
        p2p_ack_is_not_data: true,
        pdr_reply_without_file_id: true,
        music_metadata_name_can_differ: true,
        link_parameters_without_support_type: false,
        no_account_service: false,
        set_time_once_at_pair: false,
        long_pause_between_area_connections: false,
        keep_link_after_music_metadata: false,
    };

    /// The Honor MagicWatch 2 quirks observed live (`docs/devices/honor-magicwatch-2.md`).
    ///
    /// None of the Fit 4 flags applies: the model has its own legacy handshake, no account
    /// service and a plaintext envelope.
    pub const HONOR_MAGICWATCH_2: Quirks = Quirks {
        link_parameters_without_support_type: true,
        no_account_service: true,
        set_time_once_at_pair: true,
        long_pause_between_area_connections: true,
        keep_link_after_music_metadata: true,
        ..Quirks::NONE
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn fit4_enables_every_documented_quirk() {
        assert_eq!(Quirks::NONE.enabled_count(), 0);
        // Six quirks from docs/data/fit4-observed.md, four from
        // docs/fit4-connection-flow.md and one from docs/data/music-upload.md.
        assert_eq!(Quirks::WATCH_FIT_4.enabled_count(), 11);
    }

    #[test]
    fn magicwatch2_enables_only_its_own_observed_quirks() {
        // The five flags from docs/devices/honor-magicwatch-2.md and no Fit 4 workaround: the Fit
        // family's 0.5 s area pause depends on `long_pause_between_area_connections` staying off.
        assert_eq!(Quirks::HONOR_MAGICWATCH_2.enabled_count(), 5);
        for (magicwatch2, fit4) in Quirks::HONOR_MAGICWATCH_2
            .iter()
            .zip(Quirks::WATCH_FIT_4.iter())
        {
            assert!(
                !(magicwatch2.2 && fit4.2),
                "`{}` would apply one model's observation to the other",
                magicwatch2.0
            );
        }
    }

    #[test]
    fn every_quirk_cites_an_existing_document() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (field, source, _) in Quirks::NONE.iter() {
            assert!(
                root.join(source).is_file(),
                "quirk `{field}` cites a missing document: {source}"
            );
        }
    }
}
