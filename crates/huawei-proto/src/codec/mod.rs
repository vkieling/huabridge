//! Command codecs. Lane A owns link/security/device/capability/account codecs; lanes C1–C4
//! own the data-area codecs. Each file is filled in by the lane named in its header.

pub mod account;
pub mod activity;
pub mod alarms;
pub mod apps;
pub mod capabilities;
pub mod contacts;
pub mod device;
pub mod encoding;
pub mod file_transfer;
pub mod link;
pub mod music;
pub mod music_upload;
pub mod p2p;
pub mod security;
pub mod sleep;
pub mod watchface;
pub mod workout;
