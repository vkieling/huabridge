//! Architecture check: the simulator must not import the client's auth or codec modules.
//!
//! `docs/architecture.md` forbids `huabridge-sim` from using `huabridge_proto::auth` or
//! `huabridge_proto::codec`; Cargo only sees the crate edge, so this guard follows the simulator's
//! import convention instead: imports are `use`/`pub use`/`pub(crate) use` statements, and the
//! modules are named directly rather than through a renamed `huabridge_proto` crate root.
//!
//! It is a line/statement scan, not a Rust parser, and it does not resolve names:
//!
//! - A `use` statement naming `huabridge_proto` and containing the `auth` or `codec` word is a
//!   violation. Statements are accumulated until `;`, so grouped and multi-line imports count.
//! - A conventional direct path (`huabridge_proto::auth`, `huabridge_proto::codec`) on a line that
//!   does not start with `//`, `/*` or `*` is a violation.
//! - Comments and strings are not lexed: lines starting with `//`, `/*` or `*` are skipped, so a
//!   trailing comment or string containing the path can false-positive, a block-comment body
//!   without a leading `*` is scanned as code, and a code line starting with `*` is skipped.
//! - Out of scope: aliased crate roots (`use huabridge_proto as p`), glob imports, non-conventional
//!   spacing (`huabridge_proto :: auth`), `#[...] use ...` on one line, inline paths built by
//!   macros or `include!`, and re-exports hiding the module behind another name. Crate edges are
//!   Cargo's job; this guard covers the module-level half. Passing it is evidence, not proof.
//!
//! Offline and dependency-free; `cargo test --workspace` runs it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MODULES: [&str; 2] = ["auth", "codec"];

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|token| token == word)
}

/// Checks one accumulated import statement.
fn forbidden_import(statement: &str) -> Option<String> {
    if !has_word(statement, "huabridge_proto") {
        return None;
    }
    let modules: Vec<&str> = MODULES
        .into_iter()
        .filter(|module| has_word(statement, module))
        .collect();
    (!modules.is_empty()).then(|| format!("imports huabridge_proto::{}", modules.join(", ")))
}

/// Line number -> finding detail.
fn violations(source: &str) -> BTreeMap<usize, String> {
    let mut findings = BTreeMap::new();
    let mut statement: Option<(usize, String)> = None;
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("use ")
            || trimmed.starts_with("pub use ")
            || trimmed.starts_with("pub(crate) use ")
        {
            statement = Some((index + 1, String::new()));
        }
        if let Some((start, mut text)) = statement.take() {
            text.push_str(line);
            text.push(' ');
            if line.contains(';') {
                if let Some(detail) = forbidden_import(&text) {
                    findings.insert(start, detail);
                }
            } else {
                statement = Some((start, text));
            }
        }
    }
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        for module in MODULES {
            let path = format!("huabridge_proto::{module}");
            if line.contains(&path) {
                findings.entry(index + 1).or_insert(path);
            }
        }
    }
    findings
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if !matches!(entry.file_name().to_str(), Some("target" | ".git")) {
                rust_files(&path, files)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/architecture")
        .join(name);
    fs::read_to_string(&path).expect("fixture must be readable")
}

#[test]
fn simulator_sources_do_not_import_client_auth_or_codec() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(root, &mut files).expect("walk simulator sources");
    files.sort();
    let mut findings = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).expect("read simulator source");
        for (line, detail) in violations(&source) {
            findings.push(format!("{}:{line}: {detail}", file.display()));
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
fn flagged_fixture_covers_imports_and_direct_paths() {
    let lines: Vec<usize> = violations(&fixture("forbidden.txt"))
        .keys()
        .copied()
        .collect();
    assert_eq!(lines, vec![1, 2, 3, 7, 8, 9]);
}

#[test]
fn allowed_fixture_covers_comments_and_permitted_modules() {
    assert!(violations(&fixture("allowed.txt")).is_empty());
}
