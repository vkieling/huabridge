use chrono::{DateTime, Local, NaiveDate, TimeZone as _, Utc};

use huabridge_devices::Support;
use huabridge_devices::profile::DeviceProfile;
use huabridge_session::account as account_source;

use crate::output::CliError;

/// Default sample root, `SampleStore`'s Swift default.
pub const DEFAULT_SAMPLE_ROOT: &str = "samples";
/// Default cap on indexed records (`HuaweiFetchOptions.maxRecords`).
pub const DEFAULT_MAX_RECORDS: u64 = 2_000;

/// Fails when the simulator refused a host command the intent does not allow.
pub(super) fn check_sim_policy(opener: &crate::backend::CliOpener) -> Result<(), CliError> {
    let violations = opener.violations();
    if violations.is_empty() {
        return Ok(());
    }
    let commands: Vec<String> = violations
        .iter()
        .map(|(service, command)| format!("{service:02x}/{command:02x}"))
        .collect();
    Err(CliError::failure(format!(
        "the simulator refused a command the policy does not allow: {}",
        commands.join(", ")
    )))
}

/// Refuses a watch write the selected model's support tier does not allow.
///
/// Reads, pairing and connecting stay available. A verified model writes as before. An
/// experimental model writes only after the caller passes `--experimental-ok`, which is the CLI's
/// one-time-per-operation acknowledgement that the watch runs a verified model's behaviour without
/// its own trace. An unverified model never writes. The desktop backend applies the same matrix
/// (`AppState::require_write_support`).
pub(super) fn require_write_support(
    profile: &DeviceProfile,
    experimental_ok: bool,
) -> Result<(), CliError> {
    match profile.support {
        Support::Verified => Ok(()),
        Support::Experimental if experimental_ok => Ok(()),
        Support::Experimental => Err(CliError::failure(format!(
            "Experimental support: {} hasn't been tested with this app; it uses a Fit 4 behaviour. \
             Re-run with --experimental-ok to continue.",
            profile.display_name
        ))),
        Support::Unverified => Err(CliError::failure(
            "This model isn't verified yet; changes to the watch are disabled.",
        )),
    }
}

/// Resolves the account or reports the Swift message.
pub(super) fn resolve_account() -> Result<account_source::ResolvedAccount, CliError> {
    account_source::resolve().map_err(|error| CliError::failure(error.to_string()))
}

/// The `WatchConnectionError.credentialRequired` text.
pub(super) fn credential_required() -> CliError {
    CliError::failure(
        "No verified credential for this account/watch. Run `pair --confirm-same-account-pair` \
         first; fetch never binds or finishes a pending bind.",
    )
}

/// Parses `--since`/`--until`: a day offset, ISO 8601, or `YYYY-MM-DD` in the local time zone.
///
/// # Errors
///
/// [`CliError::Usage`] for an unrecognised value.
pub(super) fn parse_date(
    value: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, CliError> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.to_lowercase().ends_with('d')
        && let Ok(days) = value[..value.len() - 1].parse::<f64>()
        && days > 0.0
    {
        let millis = (days * 86_400_000.0).round() as i64;
        return Ok(Some(now - chrono::Duration::milliseconds(millis)));
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Ok(Some(parsed.with_timezone(&Utc)));
    }
    if let Ok(day) = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        && let Some(midnight) = day.and_hms_opt(0, 0, 0)
    {
        // Swift's DateFormatter uses the current time zone; fall back to UTC across a DST gap.
        let local = Local
            .from_local_datetime(&midnight)
            .earliest()
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(|| Utc.from_utc_datetime(&midnight));
        return Ok(Some(local));
    }
    Err(CliError::usage(format!(
        "Unrecognized date {value}; use YYYY-MM-DD, ISO 8601 or a day offset such as 7d"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 12, 0, 0)
            .single()
            .expect("timestamp")
    }

    #[test]
    fn day_offsets_and_iso_and_calendar_dates_parse() {
        let seven = parse_date(Some("7d"), now()).expect("7d").expect("some");
        assert_eq!(seven, now() - chrono::Duration::days(7));
        let iso = parse_date(Some("2026-11-01T00:00:00Z"), now())
            .expect("iso")
            .expect("some");
        assert_eq!(iso.timestamp(), 1_793_491_200);
        let day = parse_date(Some("2026-11-01"), now())
            .expect("day")
            .expect("some");
        // Swift parses a calendar date at local midnight, so the UTC instant may be the day
        // before depending on the machine's time zone.
        assert_eq!(
            day.with_timezone(&Local).date_naive(),
            NaiveDate::from_ymd_opt(2026, 11, 1).unwrap()
        );
        assert!(parse_date(None, now()).expect("none").is_none());
        assert!(parse_date(Some(""), now()).expect("empty").is_none());
        assert!(parse_date(Some("nope"), now()).is_err());
        assert!(parse_date(Some("0d"), now()).is_err());
    }

    #[test]
    fn the_write_gate_matrix_allows_verified_and_confirmed_experimental_only() {
        let registry = huabridge_devices::Registry::global();
        let verified = registry
            .lookup("HUAWEI WATCH FIT 4-1A2B")
            .expect("verified Fit 4");
        assert!(require_write_support(verified, false).is_ok());
        assert!(require_write_support(verified, true).is_ok());

        // No registry row is `Experimental` today; a future one must still write only after its
        // acknowledgement, so the gate is exercised with a profile that carries the tier.
        let mut experimental = verified.clone();
        experimental.display_name = "Experimental watch".to_owned();
        experimental.support = Support::Experimental;
        let error = require_write_support(&experimental, false).expect_err("needs the flag");
        let text = error.to_string();
        assert!(
            text.contains("Experimental support: Experimental watch"),
            "{text}"
        );
        assert!(text.contains("hasn't been tested with this app"), "{text}");
        assert!(text.contains("--experimental-ok"), "{text}");
        assert!(require_write_support(&experimental, true).is_ok());

        let unverified = registry
            .lookup("HUAWEI WATCH GT 5-1A2B")
            .expect("unverified Watch GT 5");
        for flag in [false, true] {
            let error = require_write_support(unverified, flag).expect_err("blocked");
            assert!(
                error.to_string().contains("isn't verified yet"),
                "flag={flag}"
            );
        }
    }
}
