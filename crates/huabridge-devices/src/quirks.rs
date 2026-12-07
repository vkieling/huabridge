//! Documented per-model protocol deviations.
//!
//! Every flag names the Fit 4 behaviour recorded in `docs/data/fit4-observed.md` or
//! `docs/fit4-connection-flow.md`. Flags stay off for models where the behaviour was not
//! observed; the documented behaviour stays the spec until a real-watch trace says otherwise.

use serde::{Deserialize, Serialize};

/// Declares [`Quirks`] from one entry per flag: field doc, field name, source document.
///
/// The struct, its serde shape, [`Quirks::NONE`], [`Quirks::ALL_ON`], [`Quirks::WATCH_FIT_4`],
/// [`Quirks::enabled_count`] and [`Quirks::iter`] all come from the same list, so a flag cannot
/// be added, counted or reported without naming the document that records it.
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

            /// Every quirk observed on the development Watch Fit 4.
            pub const WATCH_FIT_4: Quirks = Quirks::ALL_ON;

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
