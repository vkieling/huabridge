//! Loader for the synthetic vectors in `fixtures/*.json`.
//!
//! The exporter lives in the frozen Swift reference
//! (`macos/Tests/HuaweiFitCLITests/FixtureExport/`) and writes `fixtures/<group>/<suite>.json`.
//! Every Rust crate loads the same committed files, so a port is checked against the behaviour of
//! the Swift implementation that was verified on the real Watch Fit 4.
//!
//! ```ignore
//! let suite = huabridge_test_fixtures::load("proto", "crc16");
//! suite.assert_all(|case| {
//!     let bytes = case.hex_in("bytesHex");
//!     let expected = case.u64_out("crc16") as u16;
//!     if huabridge_proto::crc::crc16(&bytes) == expected {
//!         Ok(())
//!     } else {
//!         Err("CRC mismatch".into())
//!     }
//! });
//! ```
//!
//! This crate is a dev-dependency only. It is not part of the shipped applications.

#![forbid(unsafe_code)]
#![allow(unused_crate_dependencies)]

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

/// One vector. `input` and `expected` keep the JSON shapes documented by the exporter.
#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub name: String,
    pub source: String,
    pub input: Value,
    pub expected: Value,
}

impl Case {
    /// Bytes from a top-level `input` field whose value is lowercase hex.
    ///
    /// # Panics
    ///
    /// Panics with a descriptive message when the field is missing, not a string, or not hex.
    /// Fixture helpers are test-only and must fail loudly.
    #[must_use]
    pub fn hex_in(&self, key: &str) -> Vec<u8> {
        self.hex_at("input", &self.input, key)
    }

    /// Bytes from a top-level `expected` field whose value is lowercase hex.
    #[must_use]
    pub fn hex_out(&self, key: &str) -> Vec<u8> {
        self.hex_at("expected", &self.expected, key)
    }

    /// JSON value from a top-level `expected` field.
    #[must_use]
    pub fn json_out(&self, key: &str) -> &Value {
        value_at(&self.expected, "expected", key)
    }

    /// JSON value from a top-level `input` field.
    #[must_use]
    pub fn json_in(&self, key: &str) -> &Value {
        value_at(&self.input, "input", key)
    }

    /// String from a top-level `input` field.
    #[must_use]
    pub fn str_in(&self, key: &str) -> &str {
        self.json_in(key)
            .as_str()
            .unwrap_or_else(|| fail(format!("{}: input.{key} is not a string", self.name)))
    }

    /// String from a top-level `expected` field.
    #[must_use]
    pub fn str_out(&self, key: &str) -> &str {
        self.json_out(key)
            .as_str()
            .unwrap_or_else(|| fail(format!("{}: expected.{key} is not a string", self.name)))
    }

    /// Unsigned integer from a top-level `input` field.
    #[must_use]
    pub fn u64_in(&self, key: &str) -> u64 {
        self.json_in(key).as_u64().unwrap_or_else(|| {
            fail(format!(
                "{}: input.{key} is not an unsigned integer",
                self.name
            ))
        })
    }

    /// Unsigned integer from a top-level `expected` field.
    #[must_use]
    pub fn u64_out(&self, key: &str) -> u64 {
        self.json_out(key).as_u64().unwrap_or_else(|| {
            fail(format!(
                "{}: expected.{key} is not an unsigned integer",
                self.name
            ))
        })
    }

    /// Boolean from a top-level `input` field.
    #[must_use]
    pub fn bool_in(&self, key: &str) -> bool {
        self.json_in(key)
            .as_bool()
            .unwrap_or_else(|| fail(format!("{}: input.{key} is not a boolean", self.name)))
    }

    /// Boolean from a top-level `expected` field.
    #[must_use]
    pub fn bool_out(&self, key: &str) -> bool {
        self.json_out(key)
            .as_bool()
            .unwrap_or_else(|| fail(format!("{}: expected.{key} is not a boolean", self.name)))
    }

    fn hex_at(&self, section: &str, object: &Value, key: &str) -> Vec<u8> {
        let text = value_at(object, section, key)
            .as_str()
            .unwrap_or_else(|| fail(format!("{}: {section}.{key} is not a string", self.name)));
        hex::decode(text).unwrap_or_else(|error| {
            fail(format!(
                "{}: {section}.{key} is not valid hex: {error}",
                self.name
            ))
        })
    }
}

/// One JSON file: `fixtures/<group>/<suite>.json`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suite {
    pub schema: u32,
    pub suite: String,
    pub generated_by: String,
    pub cases: Vec<Case>,
    /// Number of cases the file declared; checked against the number that actually ran.
    #[serde(skip)]
    pub case_count: usize,
}

impl Suite {
    /// Loads `fixtures/<group>/<suite>.json`.
    ///
    /// # Panics
    ///
    /// Panics when the file is missing or malformed. Tests use this for a hard failure; use
    /// [`try_load`] when the caller wants to handle the error itself.
    #[must_use]
    pub fn load(group: &str, suite: &str) -> Self {
        match Self::try_load(group, suite) {
            Ok(suite) => suite,
            Err(error) => fail(error.to_string()),
        }
    }

    /// Loads one suite, returning a description of the problem instead of panicking.
    pub fn try_load(group: &str, suite: &str) -> Result<Self, FixtureError> {
        let path = fixture_path(group, suite);
        let text = std::fs::read_to_string(&path).map_err(|source| FixtureError {
            path: path.clone(),
            message: format!("could not read fixture: {source}"),
        })?;
        let mut loaded: Self = serde_json::from_str(&text).map_err(|source| FixtureError {
            path: path.clone(),
            message: format!("invalid fixture JSON: {source}"),
        })?;
        if loaded.schema != 1 {
            return Err(FixtureError {
                path,
                message: format!("unsupported fixture schema {} (expected 1)", loaded.schema),
            });
        }
        let expected_identifier = format!("{group}.{suite}");
        if loaded.suite != expected_identifier {
            return Err(FixtureError {
                path,
                message: format!(
                    "suite field {:?} does not match {expected_identifier:?}",
                    loaded.suite
                ),
            });
        }
        if loaded.cases.is_empty() {
            return Err(FixtureError {
                path,
                message: "fixture has no cases".to_string(),
            });
        }
        loaded.case_count = loaded.cases.len();
        Ok(loaded)
    }

    /// Runs every case and fails once with the names and messages of all failures.
    ///
    /// The closure returns `Ok(())` when the port matches the fixture. A `Err(message)` names the
    /// observed mismatch for that case. The number of invocations is checked against the number of
    /// cases in the file, so a filtered or early-exiting runner cannot pass silently.
    ///
    /// # Panics
    ///
    /// Panics with every failing case name when at least one case fails, and when the closure ran
    /// fewer or more times than the file declares.
    pub fn assert_all<F>(&self, mut check: F)
    where
        F: FnMut(&Case) -> Result<(), String>,
    {
        let mut ran = 0_usize;
        let mut failures = Vec::new();
        for case in &self.cases {
            ran += 1;
            if let Err(message) = check(case) {
                failures.push(format!("{}: {message}", case.name));
            }
        }
        assert_eq!(
            ran, self.case_count,
            "{}: ran {ran} cases but the file declares {}",
            self.suite, self.case_count
        );
        assert!(
            failures.is_empty(),
            "{}: {} of {} fixture cases failed:\n{}",
            self.suite,
            failures.len(),
            self.case_count,
            failures.join("\n")
        );
    }
}

/// A fixture could not be loaded.
#[derive(Debug, Clone)]
pub struct FixtureError {
    pub path: PathBuf,
    pub message: String,
}

impl fmt::Display for FixtureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for FixtureError {}

/// Loads `fixtures/<group>/<suite>.json`. Equivalent to `Suite::load`.
///
/// # Panics
///
/// Panics when the fixture is missing or malformed.
#[must_use]
pub fn load(group: &str, suite: &str) -> Suite {
    Suite::load(group, suite)
}

fn fixture_path(group: &str, suite: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join(group)
        .join(format!("{suite}.json"))
}

fn value_at<'a>(object: &'a Value, section: &str, key: &str) -> &'a Value {
    object
        .get(key)
        .unwrap_or_else(|| fail(format!("{section}.{key} is missing")))
}

/// Fixture helpers are test-only: a missing or malformed vector must stop the test loudly.
fn fail(message: String) -> ! {
    // `assert!` is the deliberate hard failure; every caller passes a non-empty description, so
    // the abort is only a type-level fallback.
    assert!(message.is_empty(), "{message}");
    std::process::abort()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const SUITES: &[(&str, &str)] = &[
        ("proto", "crc16"),
        ("proto", "tlv"),
        ("proto", "frame"),
        ("codec", "link-params"),
        ("codec", "device-status"),
        ("codec", "security-negotiation"),
        ("codec", "capabilities"),
        ("codec", "account"),
        ("codec", "device-info"),
        ("codec", "error-7f"),
        ("crypto", "envelope"),
        ("crypto", "pin"),
        ("crypto", "digest"),
        ("crypto", "bond-key"),
        ("crypto", "next-iv"),
        ("crypto", "pbkdf2-hmac"),
        ("auth", "hichain-classic-first-bind"),
        ("auth", "hichain-classic-reconnect"),
        ("auth", "hichain-classic-resume-bind"),
        ("auth", "hichain-classic-bad-proof"),
        ("auth", "hichain-lite"),
        ("auth", "legacy"),
        ("data", "activity"),
        ("data", "sleep"),
        ("data", "workouts"),
        ("data", "alarms"),
        ("data", "watchfaces"),
        ("data", "apps"),
        ("data", "music"),
        ("data", "contacts"),
        ("data", "p2p"),
        ("data", "file-transfer"),
        ("files", "sequence-data"),
        ("files", "stress"),
        ("files", "ecg"),
        ("files", "gps"),
        ("files", "pdr"),
        ("credentials", "file-store"),
    ];

    #[test]
    fn loads_every_committed_suite() {
        for (group, name) in SUITES {
            let suite = Suite::try_load(group, name).expect("fixture should load");
            assert_eq!(suite.schema, 1);
            assert_eq!(suite.suite, format!("{group}.{name}"));
            assert!(
                suite
                    .generated_by
                    .starts_with("macos/Tests/HuaweiFitCLITests/FixtureExport/"),
                "{}.{} has an unexpected generatedBy",
                group,
                name
            );
            assert_eq!(suite.case_count, suite.cases.len());
            let names: BTreeSet<&str> = suite.cases.iter().map(|case| case.name.as_str()).collect();
            assert_eq!(
                names.len(),
                suite.cases.len(),
                "{group}.{name} has duplicate case names"
            );
            for case in &suite.cases {
                assert!(!case.name.is_empty());
                assert!(
                    !case.source.is_empty(),
                    "{group}.{name} case {} has no source",
                    case.name
                );
            }
        }
    }

    #[test]
    fn reads_hex_from_input_and_expected() {
        let suite = load("proto", "crc16");
        let case = &suite.cases[0];
        assert_eq!(case.hex_in("bytesHex"), Vec::<u8>::new());
        assert_eq!(case.hex_out("crc16Hex"), vec![0x00, 0x00]);
        assert_eq!(case.u64_out("crc16"), 0);
    }

    #[test]
    fn assert_all_reports_every_failure_and_runs_every_case() {
        let suite = load("proto", "crc16");
        let cases: Vec<String> = suite.cases.iter().map(|case| case.name.clone()).collect();
        let result = std::panic::catch_unwind(|| {
            suite.assert_all(|case| Err(format!("boom-{}", case.name)));
        });
        let payload = result.expect_err("failures must panic");
        let message = payload
            .downcast_ref::<String>()
            .expect("failure message is a String")
            .clone();
        assert!(message.contains(&format!(
            "{} of {} fixture cases failed",
            cases.len(),
            cases.len()
        )));
        for name in cases {
            assert!(
                message.contains(&name),
                "message should mention {name}: {message}"
            );
            assert!(message.contains(&format!("boom-{name}")));
        }
    }

    #[test]
    fn missing_suite_returns_an_error_instead_of_panicking() {
        let error = Suite::try_load("proto", "does-not-exist").expect_err("must be missing");
        assert!(error.to_string().contains("does-not-exist.json"));
    }

    #[test]
    fn case_count_mismatch_is_detected() {
        let mut suite = load("proto", "crc16");
        suite.case_count += 1;
        let result = std::panic::catch_unwind(|| suite.assert_all(|_| Ok(())));
        let payload = result.expect_err("count mismatch must panic");
        let message = payload.downcast_ref::<String>().expect("String payload");
        assert!(message.contains("ran"));
    }
}
