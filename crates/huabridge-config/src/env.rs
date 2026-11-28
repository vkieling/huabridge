//! Environment-variable compatibility with the pre-rename names.
//!
//! Every switch that used to be `HUAWEI_*` or `HUAWEI_FIT_*` now has a `HUABRIDGE_*` name. The
//! old name keeps working, but the new one wins when both are set and the old one logs a single
//! deprecation line per process through `tracing` (never a value, only the two names).

use std::collections::HashSet;
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock};

/// Looks up `current`, falling back to the pre-rename `legacy` name.
///
/// An empty current value counts as unset, exactly like the callers' historical
/// `filter(|value| !value.is_empty())`. The current name wins when both are set; a legacy name
/// logs one deprecation line the first time this process reads it.
#[must_use]
pub fn var(current: &str, legacy: &str) -> Option<OsString> {
    resolve(
        std::env::var_os(current),
        std::env::var_os(legacy),
        current,
        legacy,
    )
}

/// [`var`] for callers that want UTF-8 text; a non-UTF-8 value is treated as unset.
#[must_use]
pub fn string(current: &str, legacy: &str) -> Option<String> {
    var(current, legacy).and_then(|value| value.into_string().ok())
}

/// Logs the one-line deprecation notice for `legacy`, at most once per process and name.
///
/// Public so callers that resolve a value from more than the process environment (the account
/// id's `.env` lookup) can report the same notice.
pub fn warn_deprecated(legacy: &str, current: &str) {
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let warned = WARNED.get_or_init(|| Mutex::new(HashSet::new()));
    let Ok(mut warned) = warned.lock() else {
        return;
    };
    if !warned.insert(legacy.to_owned()) {
        return;
    }
    tracing::warn!("{legacy} is deprecated; use {current}");
}

/// The decision behind [`var`], with both lookups explicit so it can be tested without touching
/// the process environment.
fn resolve(
    current_value: Option<OsString>,
    legacy_value: Option<OsString>,
    current: &str,
    legacy: &str,
) -> Option<OsString> {
    if let Some(value) = current_value.as_deref().filter(|value| !value.is_empty()) {
        return Some(value.to_owned());
    }
    let value = legacy_value
        .as_deref()
        .filter(|value| !value.is_empty())?
        .to_owned();
    warn_deprecated(legacy, current);
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_current_name_wins_when_both_are_set() {
        let value = resolve(
            Some(OsString::from("new")),
            Some(OsString::from("old")),
            "HUABRIDGE_TEST_CURRENT",
            "HUAWEI_TEST_LEGACY",
        );
        assert_eq!(value.as_deref(), Some(OsStr::new("new")));
    }

    #[test]
    fn the_legacy_name_is_the_fallback() {
        let value = resolve(
            None,
            Some(OsString::from("old")),
            "HUABRIDGE_TEST_CURRENT",
            "HUAWEI_TEST_LEGACY_FALLBACK",
        );
        assert_eq!(value.as_deref(), Some(OsStr::new("old")));
    }

    #[test]
    fn an_empty_value_counts_as_unset() {
        assert_eq!(
            resolve(
                Some(OsString::new()),
                None,
                "HUABRIDGE_TEST_CURRENT",
                "HUAWEI_TEST_LEGACY_EMPTY"
            ),
            None
        );
    }

    #[test]
    fn the_deprecation_notice_is_recorded_once_per_name() {
        warn_deprecated("HUAWEI_TEST_DEPRECATED", "HUABRIDGE_TEST_DEPRECATED");
        warn_deprecated("HUAWEI_TEST_DEPRECATED", "HUABRIDGE_TEST_DEPRECATED");
        // A second call is a no-op; the observable part is the set inside `warn_deprecated`.
        // No subscriber is installed in tests, so nothing is printed.
    }
}
