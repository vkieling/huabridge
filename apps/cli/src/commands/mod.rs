//! Command bodies.
//!
//! Every command keeps the documented output: the same JSON key names (camelCase), the same human
//! summary lines, and the same safety prompts. `fetch` and `pair` open sessions through
//! [`huabridge_session`]; `probe` sends its one `01/01` request through [`huabridge_session::channel`].
//! No command writes a time, settings, sync, reset or account-switch command — the policy refuses
//! them before the transport sees a byte.

mod account;
mod device;
mod evidence;
mod fetch;
mod music;
mod pair;
mod util;
mod watchface;

pub use account::{account_status, credentials};
pub use device::{devices, diagnose, doctor, probe, scan, services};
pub use evidence::{EvidenceArgs, evidence};
pub use fetch::{FetchArgs, fetch};
pub use music::{MusicDeleteArgs, MusicUploadArgs, music_delete, music_upload};
pub use pair::pair;
pub use util::{DEFAULT_MAX_RECORDS, DEFAULT_SAMPLE_ROOT};
pub use watchface::{WatchfaceManageArgs, watchface_manage};
