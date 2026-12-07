//! Rewrite the generated model table in `docs/devices/README.md` from the registry.
//!
//! Run with `scripts/cargo run -q -p huabridge-devices --example registry-docs`. Only the text
//! between the `registry:begin` and `registry:end` markers changes, so hand-written prose around
//! it is preserved.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use huabridge_devices::registry::{MODEL_TABLE_BEGIN, MODEL_TABLE_END, markdown_table};

fn main() -> Result<(), Box<dyn Error>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/devices/README.md");
    let docs = fs::read_to_string(&path)?;
    let updated = replace_model_table(&docs, &markdown_table())?;
    let changed = updated != docs;
    fs::write(&path, updated)?;

    let mut stdout = io::stdout();
    if changed {
        writeln!(stdout, "rewrote the model table in {}", path.display())?;
    } else {
        writeln!(
            stdout,
            "the model table in {} is already current",
            path.display()
        )?;
    }
    Ok(())
}

/// Replace the text between the registry markers with `table`.
fn replace_model_table(docs: &str, table: &str) -> Result<String, Box<dyn Error>> {
    let body_start = docs
        .find(MODEL_TABLE_BEGIN)
        .ok_or_else(|| io::Error::other(format!("no {MODEL_TABLE_BEGIN} marker in the page")))?
        + MODEL_TABLE_BEGIN.len();
    let body_end = docs[body_start..]
        .find(MODEL_TABLE_END)
        .ok_or_else(|| io::Error::other(format!("no {MODEL_TABLE_END} marker in the page")))?
        + body_start;

    let mut updated = String::with_capacity(docs.len() + table.len());
    updated.push_str(&docs[..body_start]);
    updated.push('\n');
    updated.push_str(table);
    updated.push('\n');
    updated.push_str(&docs[body_end..]);
    Ok(updated)
}
