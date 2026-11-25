//! A private, throw-away environment for every spotDL subprocess.
//!
//! spotDL 4.x reads and writes its configuration and Spotify token state relative to the user's
//! home directory (`pathlib.Path.home()`, documented in `spotdl/utils/config.py`), and it generates
//! `~/.spotdl/config.json` before the argument parser runs — including for `spotdl --version`.
//! Merely omitting `--config` is therefore not an isolation guarantee: an existing
//! `~/.spotdl/config.json` with `load_config: true` would still be loaded.
//!
//! Every invocation (the version probe and `spotdl save`) gets its own directory containing a
//! private `HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME` and `TMPDIR`. spotDL's
//! `Path.home()` lookup, its generated config, its temp directory, any per-user token cache and any
//! XDG-using dependency resolve inside that directory, which is removed when the guard drops.
//!
//! The environment preserved on purpose:
//!
//! - `PATH`: the executable may be a `#!/usr/bin/env python3` script and spotDL checks for ffmpeg;
//! - the absolute executable path, the absolute `--ffmpeg` path and `--cache-path` are supplied by
//!   the caller, so changing `HOME` cannot hide them;
//! - `PYTHONUSERBASE` is kept (or pinned to the original `~/.local`) so a `pip install --user`
//!   spotDL still finds its own site-packages. That location holds code, not spotDL config or
//!   tokens; the private `HOME` is what isolates state.
//!
//! The environment removed on purpose: module-injection variables (`PYTHONPATH`, `PYTHONHOME`,
//! `PYTHONSTARTUP`), dynamic-loader injection (`DYLD_INSERT_LIBRARIES`, `LD_PRELOAD`), spotipy's
//! credential/cache variables (`SPOTIPY_*`) and any spotDL config/cache path variables. The user's
//! own config is never read by this app and never printed.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Variables removed from every spotDL child.
pub const REMOVED_ENV: &[&str] = &[
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONSTARTUP",
    "SPOTIPY_CLIENT_ID",
    "SPOTIPY_CLIENT_SECRET",
    "SPOTIPY_REDIRECT_URI",
    "SPOTIPY_CACHE_PATH",
    "SPOTDL_CONFIG",
    "SPOTDL_CACHE_PATH",
    "DYLD_INSERT_LIBRARIES",
    "LD_PRELOAD",
];

static ENVIRONMENT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One private directory tree and the variables that point a child into it.
#[derive(Debug)]
pub struct PrivateEnvironment {
    root: PathBuf,
    home: PathBuf,
    config: PathBuf,
    cache: PathBuf,
    data: PathBuf,
    tmp: PathBuf,
    python_user_base: Option<PathBuf>,
}

impl PrivateEnvironment {
    /// Creates a unique environment under `base` and removes it when dropped.
    ///
    /// # Errors
    ///
    /// The I/O error when a directory cannot be created.
    pub fn create(base: &Path) -> io::Result<Self> {
        let root = base.join(format!(
            "spotdl-env-{}-{}",
            std::process::id(),
            ENVIRONMENT_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let home = root.join("home");
        let config = root.join("config");
        let cache = root.join("cache");
        let data = root.join("data");
        let tmp = root.join("tmp");
        for directory in [&root, &home, &config, &cache, &data, &tmp] {
            std::fs::create_dir_all(directory)?;
            set_mode(directory, 0o700);
        }

        // Preserve a pip `--user` installation: its site-packages live under the original
        // `~/.local`, which Python would otherwise look for under the private HOME.
        let python_user_base = std::env::var_os("PYTHONUSERBASE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .map(|home| home.join(".local"))
                    .filter(|base| base.is_dir())
            });

        Ok(Self {
            root,
            home,
            config,
            cache,
            data,
            tmp,
            python_user_base,
        })
    }

    /// The private tree's root. A probe may use it as the child's working directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The explicit spotipy cache file for `--cache-path`.
    #[must_use]
    pub fn spotify_cache_path(&self) -> PathBuf {
        self.cache.join("spotipy-cache")
    }

    /// The private `HOME`.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The private XDG config directory.
    #[must_use]
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// The private XDG cache directory.
    #[must_use]
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// The private XDG data directory.
    #[must_use]
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// The private temp directory.
    #[must_use]
    pub fn tmp(&self) -> &Path {
        &self.tmp
    }

    /// The variables the child receives.
    #[must_use]
    pub fn variables(&self) -> Vec<(&'static str, OsString)> {
        let mut variables = vec![
            ("HOME", self.home.as_os_str().to_owned()),
            ("XDG_CONFIG_HOME", self.config.as_os_str().to_owned()),
            ("XDG_CACHE_HOME", self.cache.as_os_str().to_owned()),
            ("XDG_DATA_HOME", self.data.as_os_str().to_owned()),
            ("TMPDIR", self.tmp.as_os_str().to_owned()),
            ("TMP", self.tmp.as_os_str().to_owned()),
            ("TEMP", self.tmp.as_os_str().to_owned()),
        ];
        if let Some(base) = &self.python_user_base {
            variables.push(("PYTHONUSERBASE", base.as_os_str().to_owned()));
        }
        variables
    }
}

/// Applies the private variables and the removals to a standard-library command.
pub fn apply_std(command: &mut std::process::Command, environment: &PrivateEnvironment) {
    for (name, value) in environment.variables() {
        command.env(name, value);
    }
    for name in REMOVED_ENV {
        command.env_remove(name);
    }
}

/// Applies the private variables and the removals to a Tokio command.
pub fn apply_tokio(command: &mut tokio::process::Command, environment: &PrivateEnvironment) {
    for (name, value) in environment.variables() {
        command.env(name, value);
    }
    for name in REMOVED_ENV {
        command.env_remove(name);
    }
}

impl Drop for PrivateEnvironment {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_directory_is_private_and_inside_the_root() {
        let base = tempfile::tempdir().expect("a temporary directory");
        let environment = PrivateEnvironment::create(base.path()).expect("the environment");
        for directory in [
            environment.home(),
            environment.config(),
            environment.cache(),
            environment.data(),
            environment.tmp(),
        ] {
            assert!(directory.starts_with(environment.root()));
            assert!(directory.is_dir());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(directory)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o700, "{} is not private", directory.display());
            }
        }
        assert!(
            environment
                .spotify_cache_path()
                .starts_with(environment.cache())
        );
    }

    #[test]
    fn dropping_the_guard_removes_the_whole_tree() {
        let base = tempfile::tempdir().expect("a temporary directory");
        let root = {
            let environment = PrivateEnvironment::create(base.path()).expect("the environment");
            environment.root().to_path_buf()
        };
        assert!(!root.exists());
    }

    #[test]
    fn no_module_or_spotipy_variable_is_kept() {
        for name in [
            "PYTHONPATH",
            "PYTHONHOME",
            "SPOTIPY_CLIENT_ID",
            "SPOTIPY_CLIENT_SECRET",
            "SPOTIPY_CACHE_PATH",
        ] {
            assert!(REMOVED_ENV.contains(&name), "{name} is not removed");
        }
    }
}
