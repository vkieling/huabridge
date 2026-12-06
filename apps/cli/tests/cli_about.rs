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
fn version_names_the_license_the_source_and_no_affiliation() {
    let home = TempHome::new("about-version");
    let text = stdout_of(&home, &["--version"]);

    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    assert!(text.contains("License: AGPL-3.0-or-later"), "{text}");
    assert!(
        text.contains(
            "Unofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts."
        ),
        "{text}"
    );
    assert!(
        text.contains("Source code: https://github.com/vkieling/huabridge"),
        "{text}"
    );
}

#[test]
fn help_names_the_license_the_source_and_no_affiliation() {
    let home = TempHome::new("about-help");
    let text = stdout_of(&home, &["--help"]);

    assert!(text.contains("License: AGPL-3.0-or-later"), "{text}");
    assert!(text.contains("not affiliated with Huawei"), "{text}");
    assert!(
        text.contains("Source code: https://github.com/vkieling/huabridge"),
        "{text}"
    );
}
