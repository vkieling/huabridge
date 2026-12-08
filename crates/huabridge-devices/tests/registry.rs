//! Registry behaviour, checked against the documented model names.
//!
//! Every expectation here comes from the documented name prefixes and the matching rule
//! (full-name,
//! case-insensitive regex `<prefix>.*`), which is why each real name below is spelled
//! `<prefix>-<serial>`.
//!
//! The tests return `Result` instead of unwrapping: this is an integration-test crate, so
//! `cfg(test)` is not set and clippy's `unwrap_used`/`expect_used`/`panic` lints stay on.

use std::collections::HashSet;
use std::fs;

use huabridge_devices::registry::{
    self, DeviceMatch, HONOR_SDP_SERVICE_UUID, HUAWEI_SDP_SERVICE_UUID, Registry, RegistryEntry,
    SdpService, UNKNOWN_ID,
};
use huabridge_devices::{
    AuthHint, DeviceProfile, ModelFamily, Quirks, QuirksSource, Support, TransportKind,
};

/// Real Bluetooth names, one per coordinator family, spelled the way the watches advertise them.
const REAL_NAMES: &[(&str, &str)] = &[
    ("HUAWEI WATCH FIT 4-1A2B", "watch-fit-4"),
    ("huawei watch fit 4 pro-1A2B", "huawei-watch-fit-4-pro"),
    ("HUAWEI WATCH FIT 3-1A2B", "huawei-watch-fit-3"),
    ("HUAWEI WATCH FIT 5-1A2B", "huawei-watch-fit-5"),
    ("HUAWEI WATCH FIT 5 PRO-1A2B", "huawei-watch-fit-5-pro"),
    ("HUAWEI WATCH GT 6 PRO-0F11", "huawei-watch-gt-6"),
    ("HUAWEI WATCH GT RUNNER 2-1B", "huawei-watch-gt-runner-2"),
    ("WATCH ULTIMATE 2-2C", "huawei-watch-ultimate-2"),
    ("HUAWEI WATCH D2-3D", "huawei-watch-d2"),
    ("huawei b6-4E", "huawei-talk-band-b6"),
    ("HUAWEI BAND 2 PRO-5F", "huawei-band-2"),
    ("huawei band 3e-60", "huawei-band-aw70"),
    ("HONOR BAND 9-61", "honor-band-9"),
    ("honor Watch-62", "honor-magic-watch"),
    ("HONOR MAGICWATCH 2-63", "honor-magic-watch-2"),
    ("HONOR WATCH 4 PRO-64", "honor-watch-4"),
    ("honor watch gs pro-65", "honor-watch-gs-pro"),
    ("HUAWEI WATCH FIT 2-66", "huawei-watch-fit-2"),
    ("HUAWEI WATCH FIT-67", "huawei-watch-fit"),
    ("HUAWEI WATCH GT 3 SE-68", "huawei-watch-gt-3"),
    ("HUAWEI WATCH GT-69", "huawei-watch-gt"),
];

fn entry<'a>(registry: &'a Registry, name: &str) -> Result<&'a RegistryEntry, String> {
    match registry.resolve(name) {
        DeviceMatch::Known(entry) => Ok(entry),
        DeviceMatch::Unknown(unknown) => Err(format!("{name:?} resolved to unknown {unknown:?}")),
    }
}

fn id_for<'a>(registry: &'a Registry, name: &str) -> Option<&'a str> {
    registry.lookup(name).map(|profile| profile.id.as_str())
}

#[test]
fn table_has_one_row_per_known_watch_or_band_model() {
    let registry = Registry::new();
    // 53 watch and band models (headphones excluded); the Fit 4 Pro has its own row.
    assert_eq!(registry.entries().len(), 54);

    let mut ids = HashSet::new();
    let mut display_names = HashSet::new();
    let mut patterns = HashSet::new();
    for entry in registry.entries() {
        assert!(
            ids.insert(entry.profile.id.as_str()),
            "duplicate id {}",
            entry.profile.id
        );
        assert!(
            display_names.insert(entry.profile.display_name.as_str()),
            "duplicate display name {}",
            entry.profile.display_name
        );
        assert!(
            !entry.profile.name_patterns.is_empty(),
            "{} has no name pattern",
            entry.profile.id
        );
        for pattern in &entry.profile.name_patterns {
            assert!(
                patterns.insert(pattern.as_str()),
                "pattern {pattern:?} is claimed by two entries"
            );
        }
    }
}

#[test]
fn every_entry_has_provenance_and_a_usable_pattern() {
    let registry = Registry::new();
    for entry in registry.entries() {
        let source = entry.source;
        assert!(
            source.starts_with("devices/huawei/"),
            "{} has no source under devices/huawei/: {source:?}",
            entry.profile.id
        );
        assert!(
            source.ends_with("Coordinator.java"),
            "{} source is not a coordinator: {source:?}",
            entry.profile.id
        );
        assert!(!entry.profile.display_name.is_empty());
        for pattern in &entry.profile.name_patterns {
            assert_eq!(
                *pattern,
                pattern.to_lowercase(),
                "{} pattern {pattern:?} must be a lowercase literal",
                entry.profile.id
            );
            assert!(
                pattern.ends_with('-'),
                "{} pattern {pattern:?} must keep the trailing dash",
                entry.profile.id
            );
            assert_eq!(
                *pattern,
                pattern.trim(),
                "{} pattern {pattern:?} has stray whitespace",
                entry.profile.id
            );
        }
    }
}

#[test]
fn lookup_recognises_real_model_names() -> Result<(), String> {
    let registry = Registry::new();
    for (name, expected_id) in REAL_NAMES {
        let profile = registry
            .lookup(name)
            .ok_or_else(|| format!("{name:?} did not match any model"))?;
        assert_eq!(&profile.id, expected_id, "{name:?} matched the wrong model");
    }
    // At least ten distinct models are covered, so the registry exercises the matched-name set.
    let ids: HashSet<&str> = REAL_NAMES.iter().map(|(_, id)| *id).collect();
    assert!(ids.len() >= 10);
    Ok(())
}

#[test]
fn lookup_is_case_insensitive() {
    let registry = Registry::new();
    for name in [
        "HUAWEI BAND 9-AB12",
        "huawei band 9-ab12",
        "HuAwEi BaNd 9-aB12",
    ] {
        assert_eq!(id_for(&registry, name), Some("huawei-band-9"), "{name}");
    }
}

#[test]
fn lookup_prefers_the_longest_pattern() {
    let registry = Registry::new();
    // Each real name contains a shorter model's prefix; the specific model must win.
    for (name, expected_id) in [
        ("HUAWEI WATCH FIT 2-1A2B", "huawei-watch-fit-2"),
        ("HUAWEI WATCH FIT 5 PRO-1A2B", "huawei-watch-fit-5-pro"),
        ("HUAWEI WATCH FIT 5-1A2B", "huawei-watch-fit-5"),
        ("HUAWEI WATCH GT 7 PRO-1A2B", "huawei-watch-gt-7-pro"),
        ("HUAWEI WATCH GT 7-1A2B", "huawei-watch-gt-7"),
        ("honor watch 5 pro-1A2B", "honor-watch-5-pro"),
        ("honor watch 5-1A2B", "honor-watch-5"),
        ("huawei watch 4 pro-1A2B", "huawei-watch-4"),
    ] {
        assert_eq!(id_for(&registry, name), Some(expected_id), "{name:?}");
    }
}

#[test]
fn headphones_and_headset_names_do_not_match() -> Result<(), String> {
    let registry = Registry::new();
    for name in [
        "HUAWEI FreeBuds Pro 3",
        "HUAWEI FreeBuds 5i-1A2B",
        "HUAWEI FreeBuds 6",
        "HUAWEI FreeClip 2-1A2B",
        "huawei freearc-1A2B",
    ] {
        assert_eq!(registry.lookup(name), None, "{name:?} must stay unknown");
        match registry.resolve(name) {
            DeviceMatch::Unknown(unknown) => {
                assert_eq!(unknown.name, name);
                assert_eq!(unknown.transport, None);
            }
            DeviceMatch::Known(known) => {
                return Err(format!("{name:?} matched {}", known.profile.id));
            }
        }
    }
    Ok(())
}

#[test]
fn unknown_names_resolve_to_an_unknown_device() -> Result<(), String> {
    let registry = Registry::new();
    // The trailing dash is required: a watch advertised without a serial suffix is not
    // recognised, and claiming it here would be a guess.
    for name in ["HUAWEI WATCH FIT 3", "HUAWEI", "Speaker-1A2B", ""] {
        assert_eq!(registry.lookup(name), None, "{name:?}");
        match registry.resolve(name) {
            DeviceMatch::Unknown(unknown) => {
                assert_eq!(unknown.transport, None);
                assert_eq!(unknown.name, name);
                assert_eq!(UNKNOWN_ID, "unknown");
                assert_eq!(DeviceMatch::Unknown(unknown).profile(), None);
            }
            DeviceMatch::Known(known) => {
                return Err(format!("{name:?} matched {}", known.profile.id));
            }
        }
    }
    let unknown = Registry::unknown("Speaker-1A2B");
    assert_eq!(unknown.transport, None);
    assert_eq!(unknown.name, "Speaker-1A2B");
    Ok(())
}

#[test]
fn the_verified_rows_are_the_fit_family_and_the_magicwatch2() -> Result<(), String> {
    let registry = Registry::new();
    let fit4 = entry(&registry, "HUAWEI WATCH FIT 4-1A2B")?;
    assert_eq!(fit4.profile.id, "watch-fit-4");
    assert_eq!(fit4.profile.display_name, "Huawei Watch Fit 4");
    assert_eq!(fit4.profile.family, ModelFamily::HarmonyFit);
    assert_eq!(fit4.profile.transport, TransportKind::Classic);
    assert_eq!(fit4.profile.auth_hint, AuthHint::HiChainClassic);
    assert_eq!(fit4.profile.quirks, Quirks::WATCH_FIT_4);
    assert_eq!(fit4.profile.quirks_source, QuirksSource::Observed);
    assert_eq!(fit4.profile.quirks.enabled_count(), 11);
    assert_eq!(fit4.profile.support, Support::Verified);
    assert!(fit4.profile.verified());
    assert_eq!(fit4.sdp, SdpService::Huawei);
    assert_eq!(fit4.sdp_service_uuid(), Some(HUAWEI_SDP_SERVICE_UUID));
    assert_eq!(
        HUAWEI_SDP_SERVICE_UUID,
        "82FF3820-8411-400C-B85A-55BDB32CF060"
    );
    assert_eq!(
        fit4.profile.name_patterns,
        vec!["huawei watch fit 4-".to_owned()]
    );
    assert_eq!(
        fit4.source,
        "devices/huawei/huaweiwatchfit4pro/HuaweiWatchFit4ProCoordinator.java"
    );

    let magicwatch2 = entry(&registry, "HONOR MAGICWATCH 2-1A2B")?;
    assert_eq!(magicwatch2.profile.id, "honor-magic-watch-2");
    assert_eq!(magicwatch2.profile.family, ModelFamily::Other);
    assert_eq!(magicwatch2.profile.transport, TransportKind::Classic);
    assert_eq!(magicwatch2.profile.auth_hint, AuthHint::Legacy);
    assert_eq!(
        magicwatch2.profile.quirks,
        Quirks::HONOR_MAGICWATCH_2,
        "the live observations are the row's own quirk set"
    );
    assert_eq!(magicwatch2.profile.quirks_source, QuirksSource::Observed);
    assert_eq!(magicwatch2.profile.support, Support::Verified);
    assert!(magicwatch2.profile.verified());
    assert!(
        magicwatch2
            .profile
            .quirks
            .link_parameters_without_support_type
    );
    assert!(magicwatch2.profile.quirks.no_account_service);
    assert!(magicwatch2.profile.quirks.set_time_once_at_pair);
    assert!(
        magicwatch2
            .profile
            .quirks
            .long_pause_between_area_connections
    );
    assert_eq!(magicwatch2.sdp, SdpService::Huawei);

    let verified: HashSet<&str> = registry
        .entries()
        .iter()
        .filter(|entry| entry.profile.support == Support::Verified)
        .map(|entry| entry.profile.id.as_str())
        .collect();
    assert_eq!(
        verified,
        HashSet::from([
            "watch-fit-4",
            "huawei-watch-fit-3",
            "huawei-watch-fit-4-pro",
            "huawei-watch-fit-5",
            "huawei-watch-fit-5-pro",
            "honor-magic-watch-2",
        ])
    );

    // The Watch GT 2 is the only experimental row: it borrows the MagicWatch 2's observations.
    let gt2 = registry.lookup("HUAWEI WATCH GT 2-XXX").expect("GT 2 row");
    assert_eq!(gt2.support, Support::Experimental);
    assert_eq!(gt2.quirks, Quirks::HONOR_MAGICWATCH_2);
    assert_eq!(
        gt2.quirks_source,
        QuirksSource::InheritedFrom("honor-magic-watch-2".to_owned())
    );
    // The reference client keeps the GT 2's envelope; only the MagicWatch 2 overrides it.
    assert!(gt2.transactions_encrypted);

    for other in registry.entries() {
        if other.profile.id == "huawei-watch-gt-2" {
            continue;
        }
        if other.profile.support == Support::Verified {
            continue;
        }
        assert_eq!(
            other.profile.support,
            Support::Unverified,
            "{} must stay unverified",
            other.profile.id
        );
        assert_eq!(
            other.profile.quirks,
            Quirks::NONE,
            "{} claims undocumented quirks",
            other.profile.id
        );
        assert_eq!(other.profile.family, ModelFamily::Other);
        assert_eq!(other.profile.quirks_source, QuirksSource::Observed);
    }
    Ok(())
}

#[test]
fn every_fit_row_inherits_the_fit4_behaviour_without_its_measured_values() -> Result<(), String> {
    let registry = Registry::new();
    for (name, id) in [
        ("HUAWEI WATCH FIT 3-1A2B", "huawei-watch-fit-3"),
        ("HUAWEI WATCH FIT 4 PRO-1A2B", "huawei-watch-fit-4-pro"),
        ("HUAWEI WATCH FIT 5-1A2B", "huawei-watch-fit-5"),
        ("HUAWEI WATCH FIT 5 PRO-1A2B", "huawei-watch-fit-5-pro"),
    ] {
        let model = entry(&registry, name)?;
        assert_eq!(model.profile.id, id, "{name}");
        assert_eq!(model.profile.family, ModelFamily::HarmonyFit, "{name}");
        // Verified by the owner's decision, without a hardware run of its own.
        assert_eq!(model.profile.support, Support::Verified, "{name}");
        assert!(model.profile.verified(), "{name}");
        assert!(model.profile.support.can_write(), "{name}");
        assert_eq!(
            model.profile.quirks_source,
            QuirksSource::InheritedFrom("watch-fit-4".to_owned()),
            "{name}"
        );
        assert_eq!(model.profile.quirks, Quirks::WATCH_FIT_4, "{name}");
        assert!(
            model.profile.quirks.music_metadata_name_can_differ,
            "{name}"
        );
        assert!(model.profile.transactions_encrypted, "{name}");
        assert_eq!(model.profile.upload_rate_hint, None, "{name}");
        assert_eq!(model.profile.connection_time_limit, None, "{name}");
        assert_eq!(
            model.profile.watchface_screen,
            Some(huabridge_devices::profile::ScreenResolution {
                width: 408,
                height: 480
            }),
            "{name}"
        );
        assert_eq!(model.sdp, SdpService::Huawei, "{name}");
    }
    Ok(())
}

#[test]
fn fit4_pro_has_its_own_row_and_the_longest_match_selects_it() -> Result<(), String> {
    let registry = Registry::new();
    let pro = entry(&registry, "huawei watch fit 4 pro-1A2B")?;
    assert_eq!(pro.profile.id, "huawei-watch-fit-4-pro");
    assert_eq!(pro.profile.display_name, "Huawei Watch Fit 4 Pro");
    assert_eq!(pro.profile.name_patterns, vec!["huawei watch fit 4 pro-"]);
    // The Fit 4 row must not claim the Pro name.
    let fit4 = entry(&registry, "HUAWEI WATCH FIT 4-1A2B")?;
    assert!(!fit4.profile.matches_name("HUAWEI WATCH FIT 4 PRO-1A2B"));
    // Longest match wins for real advertised names.
    assert_eq!(
        id_for(&registry, "HUAWEI WATCH FIT 4 PRO-1A2B"),
        Some("huawei-watch-fit-4-pro")
    );
    assert_eq!(
        id_for(&registry, "huawei watch fit 4-1A2B"),
        Some("watch-fit-4")
    );
    Ok(())
}

#[test]
fn registry_profile_agrees_with_the_contract_helper() -> Result<(), String> {
    let registry = Registry::new();
    let contract = DeviceProfile::watch_fit_4();
    let fit4 = entry(&registry, "HUAWEI WATCH FIT 4-1A2B")?;
    assert_eq!(fit4.profile.id, contract.id);
    assert_eq!(fit4.profile.display_name, contract.display_name);
    assert_eq!(fit4.profile.transport, contract.transport);
    assert_eq!(fit4.profile.auth_hint, contract.auth_hint);
    assert_eq!(fit4.profile.quirks, contract.quirks);
    assert_eq!(fit4.profile.quirks_source, contract.quirks_source);
    assert_eq!(fit4.profile.support, contract.support);
    assert_eq!(fit4.profile.verified(), contract.verified());
    assert_eq!(
        fit4.profile.transactions_encrypted,
        contract.transactions_encrypted
    );
    assert_eq!(fit4.profile.upload_rate_hint, contract.upload_rate_hint);
    assert_eq!(
        fit4.profile.connection_time_limit,
        contract.connection_time_limit
    );
    assert_eq!(fit4.profile.watchface_screen, contract.watchface_screen);
    Ok(())
}

#[test]
fn only_the_coordinators_that_override_it_disable_transaction_encryption() -> Result<(), String> {
    let registry = Registry::new();
    // Source: `isTransactionCrypted()` overrides under `devices/huawei/*/*Coordinator.java`.
    let plaintext = [
        "HONOR MAGICWATCH 2-1A2B",
        "HONOR WATCH 4-1A2B",
        "honor watch 5-1A2B",
        "honor watch 5 pro-1A2B",
        "honor watch 6-1A2B",
        "honor watch gs 3-1A2B",
        "honor watch gs pro-1A2B",
        "huawei b6-1A2B",
    ];
    for name in plaintext {
        let model = entry(&registry, name)?;
        assert!(
            !model.profile.transactions_encrypted,
            "{} ({name}) must use plaintext transactions",
            model.profile.id
        );
    }
    // Every other row keeps the base coordinator's `true`.
    for entry in registry.entries() {
        if plaintext
            .iter()
            .any(|name| entry.profile.matches_name(name))
        {
            continue;
        }
        assert!(
            entry.profile.transactions_encrypted,
            "{} must default to encrypted transactions",
            entry.profile.id
        );
    }
    Ok(())
}

#[test]
fn transport_and_sdp_follow_the_coordinator_superclass() -> Result<(), String> {
    let registry = Registry::new();
    // HuaweiLECoordinator: BLE, no SDP record.
    for name in [
        "HUAWEI BAND 9-1A2B",
        "HUAWEI BAND 3E-1A2B",
        "HUAWEI WATCH FIT-1A2B",
        "huawei watch gt 2e-1A2B",
        "HONOR BAND 7-1A2B",
        "honor Watch-1A2B",
    ] {
        let model = entry(&registry, name)?;
        assert_eq!(
            model.profile.transport,
            TransportKind::Le,
            "{} ({name})",
            model.profile.id
        );
        assert_eq!(model.sdp, SdpService::None, "{}", model.profile.id);
        assert_eq!(model.sdp_service_uuid(), None);
    }

    // HonorBRCoordinator: Classic over the Honor SDP UUID.
    for name in [
        "HONOR WATCH 4-1A2B",
        "honor watch 5-1A2B",
        "honor watch 5 pro-1A2B",
        "honor watch 6-1A2B",
    ] {
        let model = entry(&registry, name)?;
        assert_eq!(model.profile.transport, TransportKind::Classic);
        assert_eq!(model.sdp, SdpService::Honor, "{}", model.profile.id);
        assert_eq!(model.sdp_service_uuid(), Some(HONOR_SDP_SERVICE_UUID));
    }

    // HuaweiBRCoordinator (including the Honor models that still extend it): Classic over the
    // Huawei SDP UUID.
    for name in [
        "HUAWEI WATCH GT 5-1A2B",
        "HUAWEI B6-1A2B",
        "HONOR MAGICWATCH 2-1A2B",
        "honor watch gs 3-1A2B",
        "honor watch gs pro-1A2B",
    ] {
        let model = entry(&registry, name)?;
        assert_eq!(model.profile.transport, TransportKind::Classic);
        assert_eq!(model.sdp, SdpService::Huawei, "{}", model.profile.id);
        assert_eq!(model.sdp_service_uuid(), Some(HUAWEI_SDP_SERVICE_UUID));
    }
    assert_eq!(
        HONOR_SDP_SERVICE_UUID,
        "C9770A18-4C3D-453A-8AAF-D7EC7BBD2785"
    );
    Ok(())
}

#[test]
fn auth_hints_only_claim_what_a_source_states() {
    let registry = Registry::new();
    // The Fit 4 trace documents HiChain 3 (docs/fit4-connection-flow.md step 3).
    assert_eq!(
        registry
            .lookup("HUAWEI WATCH FIT 4-1A2B")
            .map(|profile| profile.auth_hint),
        Some(AuthHint::HiChainClassic)
    );
    // The MagicWatch 2's reply omits the support type and the legacy digest answered
    // (docs/devices/honor-magicwatch-2.md).
    assert_eq!(
        registry
            .lookup("HONOR MAGICWATCH 2-1A2B")
            .map(|profile| profile.auth_hint),
        Some(AuthHint::Legacy)
    );
    // Honor PAKE models: `AuthHint` has no PAKE variant, so the table must not claim classic
    // HiChain for them.
    for name in [
        "honor watch 5-1A2B",
        "honor watch 5 pro-1A2B",
        "honor watch 6-1A2B",
    ] {
        assert_eq!(
            registry.lookup(name).map(|profile| profile.auth_hint),
            Some(AuthHint::Unknown),
            "{name}"
        );
    }
    // Everything else negotiates its mode from LinkParams' device support type at runtime. The Fit
    // 4's HiChain and the MagicWatch 2's legacy path are the two stated hints.
    let unknown_auth = registry
        .entries()
        .iter()
        .filter(|entry| entry.profile.auth_hint == AuthHint::Unknown)
        .count();
    assert_eq!(unknown_auth, registry.entries().len() - 2);
}

#[test]
fn global_table_and_free_functions_agree() -> Result<(), String> {
    let global = Registry::global();
    assert_eq!(global.entries().len(), Registry::new().entries().len());
    let profile: &'static DeviceProfile = registry::lookup("HUAWEI WATCH GT 4-1A2B")
        .ok_or_else(|| "global lookup must find a documented model".to_owned())?;
    assert_eq!(profile.id, "huawei-watch-gt-4");
    match registry::resolve("Not A Watch-1A2B") {
        DeviceMatch::Unknown(unknown) => assert_eq!(unknown.transport, None),
        DeviceMatch::Known(known) => {
            return Err(format!("unexpected match {}", known.profile.id));
        }
    }
    Ok(())
}

/// A row may only borrow behaviour from a row real hardware has confirmed, so the page and the
/// code never present an unverified profile as the source of a shipped one.
#[test]
fn inherited_quirks_come_from_a_verified_row() -> Result<(), String> {
    let registry = Registry::new();
    let mut inherited = 0;
    for entry in registry.entries() {
        let Some(source_id) = entry.profile.quirks_source.inherited_from() else {
            continue;
        };
        inherited += 1;
        let source = registry
            .entries()
            .iter()
            .find(|candidate| candidate.profile.id == source_id)
            .ok_or_else(|| {
                format!(
                    "{} inherits its quirks from {source_id}, which is not a registry row",
                    entry.profile.id
                )
            })?;
        assert!(
            source.profile.support.verified(),
            "{} inherits its quirks from {source_id}, which is not verified",
            entry.profile.id
        );
        assert!(
            entry.profile.support != Support::Unverified,
            "{} borrows quirks but is an unverified row",
            entry.profile.id
        );
    }
    // The four non-Fit-4 HarmonyOS Watch Fit rows and the Watch GT 2 still exercise the rule.
    assert_eq!(
        inherited, 5,
        "the Fit rows and the GT 2 must keep recording where their quirks came from"
    );
    Ok(())
}

/// The generated table on `docs/devices/README.md` must equal [`registry::markdown_table`], so the
/// page cannot drift from the code.
#[test]
fn docs_model_table_matches_the_registry() -> Result<(), String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/devices/README.md");
    let docs = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let section = model_table_section(&docs)?;
    assert_eq!(
        section,
        registry::markdown_table(),
        "docs/devices/README.md is stale; regenerate it with \
         `scripts/cargo run -q -p huabridge-devices --example registry-docs`"
    );
    Ok(())
}

/// The text between the registry markers, without the newlines that fence it.
fn model_table_section(docs: &str) -> Result<&str, String> {
    let start = docs.find(registry::MODEL_TABLE_BEGIN).ok_or_else(|| {
        format!(
            "docs/devices/README.md has no {} marker",
            registry::MODEL_TABLE_BEGIN
        )
    })? + registry::MODEL_TABLE_BEGIN.len();
    let rest = &docs[start..];
    let end = rest.find(registry::MODEL_TABLE_END).ok_or_else(|| {
        format!(
            "docs/devices/README.md has no {} marker after the table",
            registry::MODEL_TABLE_END
        )
    })?;
    rest[..end]
        .strip_prefix('\n')
        .and_then(|section| section.strip_suffix('\n'))
        .ok_or_else(|| "docs/devices/README.md markers must sit on their own lines".to_owned())
}
