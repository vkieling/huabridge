//! Shared configuration for every HuaBridge front end.
//!
//! Two jobs, both about surviving the rename from the project's working name:
//!
//! - [`env`] reads the `HUABRIDGE_*` environment variables and still accepts the pre-rename
//!   `HUAWEI_*` / `HUAWEI_FIT_*` names. The current name wins when both are set, and a legacy
//!   name logs one deprecation line per process.
//! - [`migration`] copies the pre-rename configuration directory (`~/.config/huawei-fit`) and
//!   platform data directory to their HuaBridge locations once, without moving or deleting
//!   anything, so an existing credential and history keep working.
//!
//! Neither module reads, writes or migrates anything unless a front end asks for a path or a
//! variable; tests use temporary homes only.

#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]

pub mod env;
pub mod migration;

pub use migration::{adopt_config_directory, adopt_data_directory, adopt_legacy_directory};
