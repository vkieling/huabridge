//! The desktop bundle's Content Security Policy stays strict and still names the hosts the UI
//! really loads. This is an offline config check; the browser mock run is a separate manual step.

use std::fs;

fn config() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json");
    let text = fs::read_to_string(path).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
}

fn csp(value: &serde_json::Value, key: &str) -> String {
    value["app"]["security"][key]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn directive<'a>(policy: &'a str, name: &str) -> &'a str {
    policy
        .split(';')
        .map(str::trim)
        .find(|part| part.split_whitespace().next() == Some(name))
        .unwrap_or_default()
}

#[test]
fn the_production_policy_does_not_execute_remote_or_inline_scripts() {
    let value = config();
    assert!(!value["app"]["security"]["csp"].is_null());
    let policy = csp(&value, "csp");
    assert!(!policy.is_empty(), "csp must not be null");
    let scripts = directive(&policy, "script-src");

    assert!(scripts.contains("'self'"), "{scripts}");
    assert!(!scripts.contains("'unsafe-eval'"), "{scripts}");
    assert!(!scripts.contains("'unsafe-inline'"), "{scripts}");
    assert!(directive(&policy, "object-src").contains("'none'"));
    assert!(directive(&policy, "frame-src").contains("'none'"));
}

#[test]
fn the_policy_allows_the_image_hosts_the_music_rows_use() {
    let policy = csp(&config(), "csp");
    let images = directive(&policy, "img-src");
    for host in [
        "https://*.ytimg.com",
        "https://i.scdn.co",
        "https://*.scdn.co",
        "https://*.spotifycdn.com",
        "https://static.pocketcasts.com",
        "data:",
        "blob:",
    ] {
        assert!(images.contains(host), "img-src is missing {host}: {images}");
    }
    assert!(directive(&policy, "style-src").contains("'unsafe-inline'"));
    assert!(directive(&policy, "font-src").contains("'self'"));
}

#[test]
fn the_policy_reaches_ipc_and_the_map_tile_hosts() {
    let policy = csp(&config(), "csp");
    let connect = directive(&policy, "connect-src");
    for source in [
        "ipc:",
        "http://ipc.localhost",
        "https://tile.openstreetmap.org",
    ] {
        assert!(
            connect.contains(source),
            "connect-src is missing {source}: {connect}"
        );
    }
    // The custom tile host is user-set, so the policy carries the justified general HTTPS source.
    assert!(connect.split_whitespace().any(|source| source == "https:"));

    let workers = directive(&policy, "worker-src");
    assert!(workers.contains("blob:"), "{workers}");
}

#[test]
fn development_keeps_a_separate_relaxed_policy() {
    let value = config();
    let dev = csp(&value, "devCsp");
    assert!(dev.contains("'unsafe-eval'"), "{dev}");
    assert!(dev.contains("ws://localhost:1420"), "{dev}");
    assert_ne!(dev, csp(&value, "csp"));
}
