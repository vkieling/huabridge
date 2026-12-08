use super::support::*;
use crate::queries::*;

use crate::queries::names::model_label;

#[test]
fn the_paired_bluetooth_name_wins_over_the_stored_record_and_the_address() {
    assert_eq!(
        device_name(
            Some("HUAWEI WATCH FIT 4-EXAMPLE"),
            Some("SYA-B19"),
            Some("SYA-B19"),
            DEVICE
        ),
        "HUAWEI WATCH FIT 4-EXAMPLE"
    );
    assert_eq!(
        device_name(None, Some("My Fit 4"), Some("SYA-B19"), DEVICE),
        "My Fit 4"
    );
    assert_eq!(
        device_name(
            Some("HUAWEI WATCH FIT 4-EXAMPLE"),
            Some("My Fit 4"),
            Some("SYA-B19"),
            DEVICE
        ),
        "HUAWEI WATCH FIT 4-EXAMPLE",
        "the live Bluetooth name is fresher than the last stored one"
    );
}

#[test]
fn a_product_model_resolves_to_its_registry_label_instead_of_an_address() {
    // The device document's `deviceName` is the product model; it must not become the name.
    assert_eq!(
        device_name(None, Some("SYA-B19"), Some("SYA-B19"), DEVICE),
        "Huawei Watch Fit 4"
    );
    assert_eq!(
        device_name(None, None, Some("SYA-B19"), DEVICE),
        "Huawei Watch Fit 4"
    );
    // The registry's own display name and id are safe model labels too.
    assert_eq!(
        device_name(None, None, Some("HUAWEI WATCH FIT 4"), DEVICE),
        "Huawei Watch Fit 4"
    );
    assert_eq!(
        device_name(None, None, Some("huawei-watch-fit-3"), DEVICE),
        "Huawei Watch Fit 3"
    );
    assert_eq!(model_name("SYA-B19"), "Huawei Watch Fit 4");
    assert_eq!(
        model_name("HUAWEI WATCH FIT 4-EXAMPLE"),
        "Huawei Watch Fit 4"
    );
    assert_eq!(model_name("AA:BB:CC:xx:xx:xx"), "Unknown");
}

#[test]
fn the_model_profile_table_is_the_one_the_label_uses() {
    // Every identity `model_label` accepts resolves to the same registry row.
    for model in [
        "SYA-B19",
        "HUAWEI WATCH FIT 4",
        "watch-fit-4",
        "HUAWEI WATCH FIT 4-EXAMPLE",
    ] {
        let profile = profile_for_model(model).expect(model);
        assert_eq!(profile.id, "watch-fit-4", "{model}");
        assert_eq!(Some(profile.display_name), model_label(model), "{model}");
    }
    // A known non-Fit 4 row keeps its own id and its own verified row.
    let magicwatch = profile_for_model("honor magicwatch 2-C0FF").expect("registry name");
    assert_eq!(magicwatch.id, "honor-magic-watch-2");
    assert!(magicwatch.verified());
    assert_eq!(
        profile_for_model("honor-magic-watch-2").map(|profile| profile.id),
        Some("honor-magic-watch-2".to_owned())
    );
    // An unknown value claims nothing.
    assert!(profile_for_model("SIM-XYZZY-9").is_none());
    assert_eq!(model_name("SIM-XYZZY-9"), "Unknown");
}

#[test]
fn raw_and_masked_addresses_are_never_names() {
    assert!(is_address_like("AA:BB:CC:DD:EE:FF"));
    assert!(is_address_like("AA:BB:CC:xx:xx:xx"));
    assert!(is_address_like("AA-BB-CC-DD-EE-FF"));
    assert!(is_address_like("AABBCCDDEEFF"));
    assert!(!is_address_like("HUAWEI WATCH FIT 4-EXAMPLE"));
    assert!(!is_address_like("My Fit 4"));

    assert!(!is_usable_device_name("AA:BB:CC:DD:EE:FF"));
    assert!(!is_usable_device_name("AA:BB:CC:xx:xx:xx"));
    assert!(!is_usable_device_name("No watch"));
    assert!(!is_usable_device_name("Huawei watch"));
    assert!(!is_usable_device_name(""));
    assert!(is_usable_device_name("HUAWEI WATCH FIT 4-EXAMPLE"));

    // Both legacy address-like names fall through to the recognized model label.
    assert_eq!(
        device_name(None, Some("AA:BB:CC:DD:EE:FF"), Some("SYA-B19"), DEVICE),
        "Huawei Watch Fit 4"
    );
    assert_eq!(
        device_name(None, Some("AA:BB:CC:xx:xx:xx"), Some("SYA-B19"), DEVICE),
        "Huawei Watch Fit 4"
    );
    assert_eq!(
        device_name(Some("FF:FF:FF:xx:xx:xx"), None, Some("SYA-B19"), DEVICE),
        "Huawei Watch Fit 4"
    );
}

#[test]
fn an_unknown_watch_falls_back_to_a_neutral_name_not_an_address() {
    assert_eq!(
        device_name(None, Some("No watch"), None, DEVICE),
        "Huawei watch"
    );
    assert_eq!(device_name(Some(""), None, None, DEVICE), "Huawei watch");
    assert_eq!(
        device_name(None, Some("AA:BB:CC:xx:xx:xx"), None, DEVICE),
        "Huawei watch"
    );
    assert_eq!(
        device_name(None, None, Some("SYA-UNKNOWN"), DEVICE),
        "Huawei watch"
    );
}

#[test]
fn no_selected_watch_is_the_only_no_watch_answer() {
    assert_eq!(device_name(None, None, None, ""), "No watch");
    assert_eq!(device_name(None, None, None, "   "), "No watch");
    assert_eq!(
        device_name(None, None, Some("SYA-B19"), ""),
        "No watch",
        "a model cannot invent a selection"
    );
}

#[test]
fn profile_input_keeps_a_genuine_name_even_when_it_matches_a_label() {
    assert_eq!(
        profile_input_name(Some("HUAWEI WATCH FIT 3-EXAMPLE"), None).as_deref(),
        Some("HUAWEI WATCH FIT 3-EXAMPLE")
    );
    assert_eq!(
        profile_input_name(Some("AA:BB:CC:xx:xx:xx"), Some("Saved Fit 4")).as_deref(),
        Some("Saved Fit 4")
    );
    // A Bluetooth name that happens to equal a registry label is still evidence; the registry's
    // original matching rules decide whether it names a wire profile.
    assert_eq!(
        profile_input_name(Some("Huawei Watch Fit 3"), None).as_deref(),
        Some("Huawei Watch Fit 3")
    );
    assert_eq!(
        profile_input_name(Some("HUAWEI WATCH FIT 4"), None).as_deref(),
        Some("HUAWEI WATCH FIT 4")
    );
    assert_eq!(profile_input_name(Some("Huawei watch"), None), None);
    assert_eq!(profile_input_name(None, Some("No watch")), None);
    assert_eq!(profile_input_name(Some(""), None), None);
}

#[test]
fn only_real_names_are_persistable() {
    assert_eq!(
        resolve_device_name(Some("HUAWEI WATCH FIT 4-EXAMPLE"), None, None, DEVICE).source,
        NameSource::Bluetooth
    );
    assert_eq!(
        resolve_device_name(None, Some("My Fit 4"), None, DEVICE).source,
        NameSource::LastKnown
    );
    assert_eq!(
        resolve_device_name(None, None, Some("SYA-B19"), DEVICE).source,
        NameSource::RegistryModel
    );
    assert_eq!(
        resolve_device_name(None, None, None, DEVICE).source,
        NameSource::Generic
    );
    assert_eq!(
        resolve_device_name(None, None, None, "").source,
        NameSource::None
    );
    assert!(resolve_device_name(Some("HUAWEI WATCH FIT 4-X"), None, None, DEVICE).persistable());
    assert!(!resolve_device_name(None, None, Some("SYA-B19"), DEVICE).persistable());
    assert!(!resolve_device_name(None, Some("AA:BB:CC:xx:xx:xx"), None, DEVICE).persistable());
}
