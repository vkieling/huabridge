#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `--json` key comparison against the Swift readers' dictionaries.
//!
//! One `fetch all --sim default --json` run produces every area at once. For each area the test
//! compares the top-level key set with the dictionary `HuaweiWatchDataFetcher.describe` / the
//! area readers build (`macos/Sources/HuaweiWatchData/*.swift`). The gate for each area is also
//! checked against the simulator's ground-truth suite in `fixtures/sim/<area>.json`, which carries
//! the `<area>-dataset` case every area has.

mod support;

use std::collections::BTreeSet;

use support::{TempHome, command, keys, stdout_json};

/// The keys each Swift reader returns for the simulator's dataset.
///
/// Optional sub-reads the virtual Fit 4 does not advertise (`wearStatus`) and optional error keys
/// are absent from both CLIs, so they are absent here too. A gated area is `skipped` in the Rust
/// runner where Swift prints an `error`; the key set is compared, and that one difference is
/// documented in the verification report.
const EXPECTED: &[(&str, &[&str])] = &[
    (
        "capabilities",
        &[
            "areas",
            "expandedCapabilities",
            "expandedCapabilityCount",
            "services",
        ],
    ),
    (
        "device",
        &[
            "battery",
            "connectStatus",
            "productInformation",
            "settingRelated",
        ],
    ),
    (
        "activity",
        &[
            "recordCount",
            "records",
            "recordsTruncated",
            "since",
            "totals",
            "until",
        ],
    ),
    (
        "sleep",
        &[
            "periods",
            "recordCount",
            "records",
            "recordsTruncated",
            "since",
            "until",
        ],
    ),
    (
        "workouts",
        &["count", "since", "supportsNewStep", "until", "workouts"],
    ),
    ("alarms", &["eventAlarms"]),
    ("watchfaces", &["faces", "names", "parameters"]),
    ("apps", &["apps", "parameters"]),
    (
        "music",
        &["capabilities", "frameCount", "playlists", "tracks"],
    ),
    // The virtual Fit 4 does not advertise `03/02`, so the reader is gated. Swift's fetcher
    // reports an `error` for the same gate; the Rust runner reports `skipped`.
    ("contacts", &["skipped"]),
    (
        "files",
        &[
            "ecg",
            "since",
            "sleep",
            "stress",
            "syncSettings",
            "until",
            "workoutFiles",
        ],
    ),
    ("p2p", &["available", "classes", "pingCode"]),
];

#[test]
fn fetch_all_json_keys_match_the_swift_readers() {
    let home = TempHome::new("json-keys");
    home.seed_credential();
    let output = command(&home)
        .args([
            "fetch",
            "all",
            "--sim",
            "default",
            "--since",
            "30d",
            "--max-records",
            "5",
            "--out",
            home.samples().to_str().expect("path"),
            "--json",
        ])
        .output()
        .expect("run fetch all");
    assert!(output.status.success(), "{output:?}");
    let value = stdout_json(&output);

    let expected: BTreeSet<&str> = EXPECTED.iter().map(|(area, _)| *area).collect();
    let actual: BTreeSet<String> = keys(&value)
        .into_iter()
        .filter(|key| key != "meta")
        .collect();
    assert_eq!(
        actual,
        expected.iter().map(|area| (*area).to_owned()).collect(),
        "area set"
    );

    for (area, expected_keys) in EXPECTED {
        let area_value = &value[area];
        let mut expected_keys = expected_keys.to_vec();
        expected_keys.sort_unstable();
        assert_eq!(keys(area_value), expected_keys, "{area} keys");
    }

    // meta keeps the Swift keys and names the run directory.
    assert_eq!(
        keys(&value["meta"]),
        vec![
            "connectionsPerArea",
            "device",
            "intent",
            "sampleDirectory",
            "since",
            "until"
        ]
    );
    let directory = value["meta"]["sampleDirectory"]
        .as_str()
        .expect("directory");
    assert!(std::path::Path::new(directory).is_dir(), "{directory}");
}

#[test]
fn every_area_has_a_sim_ground_truth_suite() {
    for (area, _) in EXPECTED {
        let suite = support::sim_fixture_suite(area);
        assert_eq!(suite["suite"], format!("sim.{area}"));
        let cases = suite["cases"].as_array().expect("cases");
        let dataset = cases.iter().find(|case| {
            case["name"]
                .as_str()
                .is_some_and(|name| name == format!("{area}-dataset"))
        });
        assert!(dataset.is_some(), "{area} has no {area}-dataset case");
    }
}
