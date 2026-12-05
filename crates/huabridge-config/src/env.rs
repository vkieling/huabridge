//! The `HUABRIDGE_*` environment variables.
//!
//! Every switch and override has exactly one name here and at its call site. An empty value
//! counts as unset, matching the callers' historical `filter(|value| !value.is_empty())`.

use std::ffi::OsString;

/// Looks up `name`; an empty value counts as unset.
#[must_use]
pub fn var(name: &str) -> Option<OsString> {
    non_empty(std::env::var_os(name))
}

/// [`var`] for callers that want UTF-8 text; a non-UTF-8 value is treated as unset.
#[must_use]
pub fn string(name: &str) -> Option<String> {
    var(name).and_then(|value| value.into_string().ok())
}

/// Drops an empty value, which every caller treats as an unset variable.
fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_value_counts_as_unset() {
        assert_eq!(non_empty(Some(OsString::new())), None);
        assert_eq!(
            non_empty(Some(OsString::from("value"))),
            Some(OsString::from("value"))
        );
    }
}
