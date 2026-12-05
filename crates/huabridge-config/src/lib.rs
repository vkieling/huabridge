//! Shared configuration for every HuaBridge front end.
//!
//! [`env`] reads the `HUABRIDGE_*` environment variables, and the helpers below name the
//! configuration and platform-data directories. Front ends and libraries ask this crate for
//! variables and paths instead of hardcoding a name.

#![forbid(unsafe_code)]

pub mod env;

use std::path::{Path, PathBuf};

/// Directory name of the per-user configuration tree.
pub const CONFIG_DIRECTORY: &str = "huabridge";

/// Directory name of the platform data tree (database, raw files, cache, music library).
pub const DATA_DIRECTORY: &str = "huabridge";

/// The HuaBridge configuration directory under `home`.
#[must_use]
pub fn config_directory(home: &Path) -> PathBuf {
    home.join(".config").join(CONFIG_DIRECTORY)
}

/// The HuaBridge data directory inside `base` (the platform data directory).
#[must_use]
pub fn data_directory(base: &Path) -> PathBuf {
    base.join(DATA_DIRECTORY)
}
