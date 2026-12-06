//! Display names and model-profile resolution.

use super::*;

/// Where a display name came from.
///
/// The shell only ever renders [`DisplayName::text`]; the source exists so callers can tell a real
/// name from a cosmetic fallback. A cosmetic label must never be written back as the watch's name,
/// and it must never drive a capability or transport decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSource {
    /// No watch is selected.
    None,
    /// A selected watch with no usable name and no recognized model.
    Generic,
    /// The registry label of a recognized model.
    RegistryModel,
    /// The last name resolved for this same watch.
    LastKnown,
    /// A name the Bluetooth layer reported for this watch.
    Bluetooth,
}

impl NameSource {
    /// True when this name is a real identity worth keeping for the next run.
    #[must_use]
    pub fn persistable(self) -> bool {
        matches!(self, Self::Bluetooth | Self::LastKnown)
    }
}

/// A display name plus the evidence it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayName {
    /// The safe string the shell may show. Never an address, raw or masked.
    pub text: String,
    /// Which source the text came from.
    pub source: NameSource,
}

impl DisplayName {
    /// True when this name may be stored as the watch's last known name.
    #[must_use]
    pub fn persistable(&self) -> bool {
        self.source.persistable()
    }
}

/// The safe name the shell shows for one watch.
///
/// Precedence, highest first:
///
/// 1. a usable Bluetooth name the helper's paired-device list reports for this address;
/// 2. the last known name stored for this same address;
/// 3. the registry label of a recognized model (advertised name, registry display name/id, or a
///    documented hardware model alias such as the Fit 4's `SYA-B19`);
/// 4. `Huawei watch`.
///
/// With no selected address the result is `No watch`. Raw and masked Bluetooth addresses, empty
/// strings, `No watch` and `Huawei watch` are placeholders, never names. A stored product model
/// (`SYA-B19`) is not a name either, but it can resolve to a recognized model label.
#[must_use]
pub fn resolve_device_name(
    paired: Option<&str>,
    stored: Option<&str>,
    model: Option<&str>,
    address: &str,
) -> DisplayName {
    if address.trim().is_empty() {
        return DisplayName {
            text: "No watch".to_owned(),
            source: NameSource::None,
        };
    }
    let model = model.map(str::trim).filter(|model| !model.is_empty());
    let is_model = |name: &str| model.is_some_and(|model| model.eq_ignore_ascii_case(name.trim()));
    if let Some(name) = paired
        .map(str::trim)
        .filter(|name| is_usable_device_name(name) && !is_model(name))
    {
        return DisplayName {
            text: name.to_owned(),
            source: NameSource::Bluetooth,
        };
    }
    if let Some(name) = stored
        .map(str::trim)
        .filter(|name| is_usable_device_name(name) && !is_model(name))
    {
        return DisplayName {
            text: name.to_owned(),
            source: NameSource::LastKnown,
        };
    }
    if let Some(label) = model.and_then(model_label) {
        return DisplayName {
            text: label,
            source: NameSource::RegistryModel,
        };
    }
    DisplayName {
        text: "Huawei watch".to_owned(),
        source: NameSource::Generic,
    }
}

/// [`resolve_device_name`]'s text, for callers that render but never persist an identity.
#[must_use]
pub fn device_name(
    paired: Option<&str>,
    stored: Option<&str>,
    model: Option<&str>,
    address: &str,
) -> String {
    resolve_device_name(paired, stored, model, address).text
}

/// A value that can stand in for a watch name.
///
/// Rejects empty strings, the two placeholder sentences the shell itself writes, and any raw or
/// masked Bluetooth address (`AA:BB:CC:DD:EE:FF`, `AA:BB:CC:xx:xx:xx`). Older builds stored the
/// masked address as a name, so records have to be filtered rather than trusted.
#[must_use]
pub fn is_usable_device_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && !trimmed.eq_ignore_ascii_case("No watch")
        && !trimmed.eq_ignore_ascii_case("Huawei watch")
        && !is_address_like(trimmed)
}

/// True when a string is the shell's neutral fallback or a registry display label rather than a
/// learned name.
///
/// The registry label is a useful cosmetic fallback when nothing better exists, but it must not
/// replace a name the sidebar already learned for the same watch.
#[must_use]
pub fn is_cosmetic_label(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("Huawei watch")
        || Registry::global()
            .entries()
            .iter()
            .any(|entry| entry.profile.display_name.eq_ignore_ascii_case(trimmed))
}

/// True when a string is a raw or masked Bluetooth address rather than a name.
///
/// Accepts the colon and hyphen forms with six two-character groups, each a hex pair or a mask
/// (`xx`, `**`), plus the unseparated twelve-digit form.
#[must_use]
pub fn is_address_like(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() == 12
        && trimmed
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return true;
    }
    [':', '-'].iter().any(|separator| {
        let mut groups = trimmed.split(*separator);
        let count = groups.clone().count();
        count == 6
            && groups.all(|group| {
                group.len() == 2
                    && group.chars().all(|character| {
                        character.is_ascii_hexdigit() || matches!(character, 'x' | 'X' | '*')
                    })
            })
    })
}

/// The registry profile for a stored model string.
///
/// The model inputs the store and the pairing flow hold are not always advertised names:
///
/// - a pair records the profile's display name (`Huawei Watch Fit 4`);
/// - the device document records the hardware product model (`SYA-B19`);
/// - the registry id itself is a valid stored value (`watch-fit-4`).
///
/// All three map back to the registry row without treating the value as a Bluetooth name. This is
/// the one model-resolution table used by both [`model_label`] (display) and
/// `AppState::profile_for` (protocol behaviour), so a name can never show one model while the
/// session runs another.
#[must_use]
pub fn profile_for_model(model: &str) -> Option<huabridge_devices::DeviceProfile> {
    let registry = Registry::global();
    if let Some(profile) = registry.lookup(model) {
        return Some(profile.clone());
    }
    let model = model.trim();
    if let Some(entry) = registry.entries().iter().find(|entry| {
        entry.profile.id.eq_ignore_ascii_case(model)
            || entry.profile.display_name.eq_ignore_ascii_case(model)
    }) {
        return Some(entry.profile.clone());
    }
    // Only documented hardware aliases belong here. `SYA-B19` is the Fit 4's product model in
    // `persist.rs`; it is the one real-watch product code this build has seen.
    const PRODUCT_MODEL_ALIASES: &[(&str, &str)] =
        &[("SYA-B19", "watch-fit-4"), ("Seiya-B19F", "watch-fit-4")];
    PRODUCT_MODEL_ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(model))
        .and_then(|(_, id)| {
            registry
                .entries()
                .iter()
                .find(|entry| entry.profile.id == *id)
        })
        .map(|entry| entry.profile.clone())
}

/// The registry label for a recognized model string.
pub(super) fn model_label(model: &str) -> Option<String> {
    profile_for_model(model).map(|profile| profile.display_name)
}

/// The watch name a live session shows: the registry label, or the advertised name.
#[must_use]
pub fn model_name(device_name: &str) -> String {
    model_label(device_name).unwrap_or_else(|| "Unknown".to_owned())
}

/// The advertised name to pass to the model registry, kept apart from the cosmetic display name.
///
/// Only an address, `No watch`, `Huawei watch` and an empty string are rejected. A genuine
/// Bluetooth name is evidence even when it is identical to a registry label, so callers pass it
/// through; whether it selects a wire profile is decided by the registry's original matching rules.
#[must_use]
pub fn profile_input_name(advertised: Option<&str>, stored: Option<&str>) -> Option<String> {
    [advertised, stored]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| is_usable_device_name(name))
        .map(str::to_owned)
}
