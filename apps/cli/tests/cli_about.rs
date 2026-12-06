#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The CLI's identity text: licence, non-affiliation and source repository.
//!
//! Both `--version` and `--help` must name the licence the project ships under and the fact that it
//! is unofficial, so a copied binary carries the same information as its `NOTICE.md`. Nothing here
//! connects to a watch.

mod support;

use support::TempHome;

fn stdout_of(home: &TempHome, args: &[&str]) -> String {
    let output = support::command(home)
        .args(args)
        .output()
        .expect("run huabridge-cli");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

#[test]
fn version_and_help_name_the_license_the_source_and_no_affiliation() {
    let version_home = TempHome::new("about-version");
    let version = stdout_of(&version_home, &["--version"]);

    assert!(version.contains(env!("CARGO_PKG_VERSION")), "{version}");
    assert!(version.contains("License: AGPL-3.0-or-later"), "{version}");
    assert!(
        version.contains(
            "Unofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts."
        ),
        "{version}"
    );
    assert!(
        version.contains("Source code: https://github.com/vkieling/huabridge"),
        "{version}"
    );

    let help_home = TempHome::new("about-help");
    let help = stdout_of(&help_home, &["--help"]);

    assert!(help.contains("License: AGPL-3.0-or-later"), "{help}");
    assert!(help.contains("not affiliated with Huawei"), "{help}");
    assert!(
        help.contains("Source code: https://github.com/vkieling/huabridge"),
        "{help}"
    );
}
