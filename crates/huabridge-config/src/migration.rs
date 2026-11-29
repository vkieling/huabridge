//! One-time, non-destructive adoption of the pre-rename storage locations.
//!
//! The project's working name put its configuration in `~/.config/huawei-fit` and its SQLite
//! history, cache and music library in `<platform data dir>/huawei-fit`. HuaBridge uses
//! `~/.config/huabridge` and `<platform data dir>/huabridge`.
//!
//! On first access, when the new directory does not exist and the legacy one does, the legacy
//! tree is **copied** to the new location. Nothing is moved or deleted: an older build keeps
//! working, and a failed or interrupted copy leaves the legacy tree untouched. The copy is built
//! in a sibling staging directory and renamed into place, so a reader ever only sees the old
//! location or the complete new one. An existing new directory is never overwritten.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Directory name of the per-user configuration tree.
pub const CONFIG_DIRECTORY: &str = "huabridge";

/// Pre-rename configuration directory name.
pub const LEGACY_CONFIG_DIRECTORY: &str = "huawei-fit";

/// Directory name of the platform data tree (database, raw files, cache, music library).
pub const DATA_DIRECTORY: &str = "huabridge";

/// Pre-rename platform data directory name.
pub const LEGACY_DATA_DIRECTORY: &str = "huawei-fit";

/// Counter that keeps two copies in one process from sharing a staging name.
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The HuaBridge configuration directory under `home`, adopting `~/.config/huawei-fit` once.
///
/// `home/.config` is left alone; only the application directory and its contents are created.
pub fn adopt_config_directory(home: &Path) -> PathBuf {
    adopt(
        &home.join(".config"),
        CONFIG_DIRECTORY,
        LEGACY_CONFIG_DIRECTORY,
    )
}

/// The HuaBridge data directory inside `base` (the platform data directory), adopting
/// `<base>/huawei-fit` once.
pub fn adopt_data_directory(base: &Path) -> PathBuf {
    adopt(base, DATA_DIRECTORY, LEGACY_DATA_DIRECTORY)
}

/// Resolves `<parent>/<current>`, copying `<parent>/<legacy>` when the current one is absent.
///
/// Best effort: a copy failure is logged (without paths) and the current directory is still
/// returned, so the app starts with an empty new location instead of refusing to run.
fn adopt(parent: &Path, current: &str, legacy: &str) -> PathBuf {
    let current_path = parent.join(current);
    let legacy_path = parent.join(legacy);
    if let Err(error) = adopt_legacy_directory(&legacy_path, &current_path) {
        tracing::warn!("could not copy the pre-HuaBridge data to the HuaBridge location: {error}");
    }
    current_path
}

/// Copies `legacy` to `current` once, when `current` does not exist yet.
///
/// Returns `true` when a copy happened. A missing or non-directory legacy tree, an existing
/// current directory and a lost race with another process are all `Ok(false)`. File modes are
/// tightened to 0600 and directory modes to 0700, matching the writers in the store and the
/// session.
///
/// # Errors
///
/// Any I/O error while staging or copying, after removing the partial staging tree.
pub fn adopt_legacy_directory(legacy: &Path, current: &Path) -> io::Result<bool> {
    if current.exists() {
        return Ok(false);
    }
    // Follow a symlinked legacy root: the tree the user meant is the one it points at.
    match fs::metadata(legacy) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let root = fs::canonicalize(legacy)?;

    let staging = staging_path(current);
    let _ = fs::remove_dir_all(&staging);
    let mut ancestors = vec![root.clone()];
    let result = copy_tree(legacy, &staging, &root, &mut ancestors);
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    match fs::rename(&staging, current) {
        Ok(()) => {
            tracing::info!("migrated the pre-HuaBridge data to the HuaBridge location");
            Ok(true)
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            // Another process may have created the destination while this one copied. That is
            // not a failure: the destination wins and nothing is overwritten.
            if current.exists() {
                Ok(false)
            } else {
                Err(error)
            }
        }
    }
}

/// A unique sibling of `path` for the staging copy.
fn staging_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "huabridge".into(), |name| name.to_string_lossy());
    let counter = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{counter}.tmp", std::process::id()))
}

/// Copies one directory tree, tightening modes.
///
/// Symlinks are followed when they resolve inside `root`: a config file or directory kept behind
/// a link is copied as its real content, so the new tree never depends on a link into a location
/// that may disappear. A broken link, a link that resolves outside `root` and a link that loops
/// back to a directory being copied are skipped with one path-free warning. Special files are
/// skipped too, which keeps a device or socket out of the copied tree.
fn copy_tree(
    source: &Path,
    target: &Path,
    root: &Path,
    ancestors: &mut Vec<PathBuf>,
) -> io::Result<()> {
    fs::create_dir_all(target)?;
    set_mode(target, 0o700);
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        let resolved = match fs::canonicalize(&from) {
            Ok(resolved) if resolved.starts_with(root) => resolved,
            _ => {
                warn_skipped_entry();
                continue;
            }
        };
        let Ok(metadata) = fs::metadata(&resolved) else {
            warn_skipped_entry();
            continue;
        };
        if metadata.is_dir() {
            if ancestors.contains(&resolved) {
                warn_skipped_entry();
                continue;
            }
            ancestors.push(resolved);
            let outcome = copy_tree(&from, &to, root, ancestors);
            ancestors.pop();
            outcome?;
        } else if metadata.is_file() {
            fs::copy(&from, &to)?;
            set_mode(&to, 0o600);
        } else {
            warn_skipped_entry();
        }
    }
    Ok(())
}

/// One warning for every entry the copy leaves out. It names no path, so no home directory or user
/// name can reach a log.
fn warn_skipped_entry() {
    tracing::warn!(
        "skipping a pre-HuaBridge entry that is a broken link, leaves the copied tree or is not a regular file"
    );
}

/// Sets POSIX permissions where the platform has them; a failure is not fatal.
fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn seed(path: &Path, text: &str) {
        let mut file = fs::File::create(path).expect("seed file");
        file.write_all(text.as_bytes()).expect("write seed");
    }

    #[test]
    fn a_missing_legacy_tree_is_a_no_op() {
        let root = tempfile::tempdir().expect("temp dir");
        let current = root.path().join("huabridge");
        assert!(!adopt_legacy_directory(&root.path().join("huawei-fit"), &current).expect("adopt"));
        assert!(!current.exists());
    }

    #[test]
    fn the_legacy_tree_is_copied_and_left_in_place() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        fs::create_dir_all(legacy.join("providers")).expect("legacy dir");
        seed(&legacy.join("credentials.json"), "{}");
        seed(&legacy.join("providers/spotify.json"), "{}");

        let current = root.path().join("huabridge");
        assert!(adopt_legacy_directory(&legacy, &current).expect("adopt"));

        assert_eq!(
            fs::read_to_string(current.join("credentials.json")).expect("copied file"),
            "{}"
        );
        assert!(current.join("providers/spotify.json").is_file());
        // The legacy tree is never moved or deleted.
        assert!(legacy.join("credentials.json").is_file());
        assert!(legacy.join("providers/spotify.json").is_file());
        // Nothing partial is left behind.
        let leftovers: Vec<_> = fs::read_dir(root.path())
            .expect("root listing")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn an_existing_new_location_is_never_overwritten() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        let current = root.path().join("huabridge");
        fs::create_dir_all(&legacy).expect("legacy dir");
        fs::create_dir_all(&current).expect("current dir");
        seed(&legacy.join("credentials.json"), "old");
        seed(&current.join("credentials.json"), "new");

        assert!(!adopt_legacy_directory(&legacy, &current).expect("adopt"));
        assert_eq!(
            fs::read_to_string(current.join("credentials.json")).expect("kept file"),
            "new"
        );
    }

    #[test]
    fn a_second_call_after_a_copy_does_nothing() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        fs::create_dir_all(&legacy).expect("legacy dir");
        seed(&legacy.join("credentials.json"), "{}");
        let current = root.path().join("huabridge");

        assert!(adopt_legacy_directory(&legacy, &current).expect("first adopt"));
        seed(&legacy.join("credentials.json"), "changed");
        assert!(!adopt_legacy_directory(&legacy, &current).expect("second adopt"));
        assert_eq!(
            fs::read_to_string(current.join("credentials.json")).expect("kept file"),
            "{}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn copied_files_are_0600_and_directories_0700() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        fs::create_dir_all(legacy.join("providers")).expect("legacy dir");
        seed(&legacy.join("credentials.json"), "{}");
        let current = root.path().join("huabridge");
        assert!(adopt_legacy_directory(&legacy, &current).expect("adopt"));

        let file_mode = fs::metadata(current.join("credentials.json"))
            .expect("file")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        let dir_mode = fs::metadata(current.join("providers"))
            .expect("dir")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
    }

    #[test]
    fn the_config_and_data_helpers_use_their_documented_names() {
        let root = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            adopt_config_directory(root.path()),
            root.path().join(".config").join("huabridge")
        );
        assert_eq!(
            adopt_data_directory(root.path()),
            root.path().join("huabridge")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_legacy_root_is_followed() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().expect("temp dir");
        let real = root.path().join("real-huawei-fit");
        fs::create_dir_all(&real).expect("real tree");
        seed(&real.join("credentials.json"), "{}");
        let legacy = root.path().join("huawei-fit");
        symlink(&real, &legacy).expect("root link");

        let current = root.path().join("huabridge");
        assert!(adopt_legacy_directory(&legacy, &current).expect("adopt"));
        assert_eq!(
            fs::read_to_string(current.join("credentials.json")).expect("copied file"),
            "{}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_files_and_directories_inside_the_legacy_tree_are_copied() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        fs::create_dir_all(legacy.join("real/sub")).expect("legacy dirs");
        seed(&legacy.join("real/file.json"), "inside");
        seed(&legacy.join("real/sub/nested.json"), "nested");
        symlink(
            legacy.join("real/file.json"),
            legacy.join("linked-file.json"),
        )
        .expect("file link");
        symlink(legacy.join("real"), legacy.join("linked-dir")).expect("directory link");

        let current = root.path().join("huabridge");
        assert!(adopt_legacy_directory(&legacy, &current).expect("adopt"));

        assert_eq!(
            fs::read_to_string(current.join("linked-file.json")).expect("copy of the link target"),
            "inside"
        );
        assert!(
            fs::symlink_metadata(current.join("linked-file.json"))
                .expect("copied file")
                .is_file(),
            "the link is copied as its real file, not as a link"
        );
        assert_eq!(
            fs::read_to_string(current.join("linked-dir/sub/nested.json"))
                .expect("copy reachable through the linked directory"),
            "nested"
        );
        assert!(
            fs::symlink_metadata(current.join("linked-dir"))
                .expect("copied directory")
                .is_dir()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_link_or_a_link_outside_the_tree_is_skipped() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join("huawei-fit");
        fs::create_dir_all(&legacy).expect("legacy dir");
        seed(&legacy.join("credentials.json"), "{}");

        let outside = root.path().join("outside");
        fs::create_dir_all(&outside).expect("outside dir");
        seed(&outside.join("secret.json"), "secret");
        symlink(legacy.join("missing.json"), legacy.join("broken.json")).expect("broken link");
        symlink(
            outside.join("secret.json"),
            legacy.join("outside-file.json"),
        )
        .expect("outside file link");
        symlink(&outside, legacy.join("outside-dir")).expect("outside directory link");
        symlink(&legacy, legacy.join("loop")).expect("loop link");

        let current = root.path().join("huabridge");
        assert!(adopt_legacy_directory(&legacy, &current).expect("adopt"));
        assert_eq!(
            fs::read_to_string(current.join("credentials.json")).expect("copied file"),
            "{}"
        );
        for skipped in ["broken.json", "outside-file.json", "outside-dir", "loop"] {
            assert!(
                fs::symlink_metadata(current.join(skipped)).is_err(),
                "{skipped} was copied"
            );
        }
    }
}
