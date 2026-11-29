//! Simulator conformance: replay the exported replies in `fixtures/sim/*.json` through the
//! production codecs and compare the decoded values with each suite's dataset.
//!
//! Port of the Swift `SimConformanceTests` and `SimConformanceAreaTests`
//! (`macos/Tests/HuaweiFitCLITests/SimConformance/`, removed with the Swift reference in the
//! same lane). The Swift suite drove the full readers through a canned channel; this port calls
//! the `huabridge_proto` parser for every exported reply payload, which is where the decoding lives.
//! Reader orchestration (capability gates, request loops, page paging) is tested in
//! `huabridge-session`; the parts that cannot be reproduced from a parser alone are listed in the
//! verification report.
//!
//! The suites are produced by `huabridge-sim-helper export` (`docs/sim.md`), not by Swift, so they
//! load through the ordinary `huabridge-test-fixtures` loader.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::Path;

use huabridge_test_fixtures::{Case, Suite};
use serde_json::Value;
use sha2::{Digest, Sha256};

use huabridge_proto::codec::encoding;
use huabridge_proto::tlv::Tlv;
use huabridge_proto::{
    codec::activity, codec::alarms, codec::apps, codec::capabilities, codec::contacts,
    codec::device, codec::file_transfer, codec::music, codec::p2p, codec::sleep, codec::watchface,
    codec::workout, parsers::gps, parsers::pdr, parsers::stress,
};

/// Every area the simulator exports, in the order the Swift suite listed them.
const AREAS: [&str; 12] = [
    "capabilities",
    "device",
    "activity",
    "sleep",
    "workouts",
    "alarms",
    "watchfaces",
    "apps",
    "music",
    "contacts",
    "files",
    "p2p",
];

/// Loads `fixtures/sim/<area>.json`.
fn suite(area: &str) -> Suite {
    huabridge_test_fixtures::load("sim", area)
}

/// The one `<area>-dataset` case every suite carries.
fn dataset<'a>(suite: &'a Suite, area: &str) -> &'a Value {
    &named(suite, &format!("{area}-dataset")).expected
}

/// The only case with this name.
fn named<'a>(suite: &'a Suite, name: &str) -> &'a Case {
    let matches: Vec<&Case> = suite
        .cases
        .iter()
        .filter(|case| case.name == name)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "{} has {} cases named {name}",
        suite.suite,
        matches.len()
    );
    matches[0]
}

/// Every case with this name, in fixture order.
fn named_all<'a>(suite: &'a Suite, name: &str) -> Vec<&'a Case> {
    suite
        .cases
        .iter()
        .filter(|case| case.name == name)
        .collect()
}

/// The decrypted request payload of one exported case.
fn request(case: &Case) -> Vec<u8> {
    hex_text(
        case.json_in("payloadHex")
            .as_str()
            .expect("input.payloadHex"),
    )
}

/// The decrypted reply payloads of one exported case.
fn replies(case: &Case) -> Vec<Vec<u8>> {
    case.json_out("payloadsHex")
        .as_array()
        .expect("expected.payloadsHex")
        .iter()
        .map(|value| hex_text(value.as_str().expect("payload hex")))
        .collect()
}

/// The first reply payload of one exported case.
fn reply(case: &Case) -> Vec<u8> {
    replies(case).into_iter().next().expect("a reply payload")
}

fn hex_text(text: &str) -> Vec<u8> {
    hex::decode(text).expect("fixture hex")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One dataset integer.
fn int(value: &Value, path: &str) -> i64 {
    value
        .as_i64()
        .unwrap_or_else(|| panic!("{path} is not an integer: {value}"))
}

/// One dataset unsigned integer.
fn uint(value: &Value, path: &str) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| panic!("{path} is not an unsigned integer: {value}"))
}

/// One dataset field, with a path for the failure message.
fn field<'a>(object: &'a Value, key: &str, path: &str) -> &'a Value {
    object
        .get(key)
        .unwrap_or_else(|| panic!("{path}.{key} is missing"))
}

/// A dataset integer list.
fn int_list(value: &Value, path: &str) -> Vec<i64> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("{path} is not an array"))
        .iter()
        .map(|item| int(item, path))
        .collect()
}

/// Reads a dataset object field as a string.
fn string<'a>(object: &'a Value, key: &str, path: &str) -> &'a str {
    field(object, key, path)
        .as_str()
        .unwrap_or_else(|| panic!("{path}.{key} is not a string"))
}

/// Reads a dataset object field as an integer.
fn number(object: &Value, key: &str, path: &str) -> i64 {
    int(field(object, key, path), &format!("{path}.{key}"))
}

/// Parses the capability advertisement the simulator reports, as the Swift suite did.
fn simulator_capabilities() -> capabilities::Capabilities {
    let suite = suite("capabilities");
    let dataset = dataset(&suite, "capabilities");
    let services: Vec<u8> = int_list(
        field(dataset, "services", "capabilities"),
        "capabilities.services",
    )
    .into_iter()
    .map(|value| u8::try_from(value).expect("service id"))
    .collect();
    let commands = field(dataset, "commands", "capabilities")
        .as_object()
        .expect("capabilities.commands");
    let mut by_service: Vec<(u8, Vec<u8>)> = Vec::new();
    for (key, value) in commands {
        let digits = key.trim_start_matches("0x");
        let service = u8::from_str_radix(digits, 16).expect("service key");
        let list = int_list(value, &format!("capabilities.commands.{key}"))
            .into_iter()
            .map(|command| u8::try_from(command).expect("command id"))
            .collect();
        by_service.push((service, list));
    }
    let expanded = int_list(
        field(dataset, "expandedBits", "capabilities"),
        "capabilities.expandedBits",
    )
    .into_iter()
    .map(|bit| u16::try_from(bit).expect("capability bit"))
    .collect::<Vec<_>>();
    capabilities::Capabilities::new(services, by_service, expanded)
}

/// `01/02`, `01/03` and `01/37`: the service set, the command bitmaps and the expanded bits.
#[test]
fn capabilities_suite_conforms() {
    let suite = suite("capabilities");
    let dataset = dataset(&suite, "capabilities");

    let services_case = named(&suite, "supported-services");
    let supported =
        capabilities::parse_supported_services(&reply(services_case)).expect("services");
    let expected: Vec<i64> = int_list(
        field(dataset, "services", "capabilities"),
        "capabilities.services",
    );
    assert_eq!(
        supported
            .iter()
            .map(|service| i64::from(*service))
            .collect::<Vec<_>>(),
        expected,
        "capabilities.services"
    );
    assert_eq!(
        capabilities::supported_services_request_payload(),
        request(services_case),
        "capabilities.request.01-02"
    );

    let commands_case = named(&suite, "supported-commands");
    let requested = requested_services(&request(commands_case));
    assert!(
        !requested.is_empty(),
        "the export must request at least one service"
    );
    let commands = capabilities::parse_supported_commands(&reply(commands_case), &requested, false)
        .expect("commands");
    let dataset_commands = field(dataset, "commands", "capabilities")
        .as_object()
        .expect("capabilities.commands");
    for service in &requested {
        let key = format!("0x{service:02x}");
        let expected_commands: Vec<i64> = int_list(
            dataset_commands
                .get(&key)
                .unwrap_or_else(|| panic!("capabilities.commands.{key} is missing")),
            &format!("capabilities.commands.{key}"),
        );
        let actual: Vec<i64> = commands
            .get(service)
            .unwrap_or_else(|| panic!("no command bitmap for {key}"))
            .iter()
            .map(|command| i64::from(*command))
            .collect();
        assert_eq!(actual, expected_commands, "capabilities.commands.{key}");
    }
    assert_eq!(
        capabilities::supported_commands_request_payload(&requested).expect("request"),
        request(commands_case),
        "capabilities.request.01-03"
    );
    assert_eq!(
        Tlv::parse(&request(commands_case))
            .expect("TLV")
            .all(0x81)
            .count(),
        1,
        "capabilities.request.01-03.containers"
    );

    let expanded_case = named(&suite, "expanded-capabilities");
    let expanded =
        capabilities::parse_expanded_capabilities(&reply(expanded_case)).expect("expanded");
    let expected: Vec<i64> = int_list(
        field(dataset, "expandedBits", "capabilities"),
        "capabilities.expandedBits",
    );
    assert_eq!(
        expanded
            .iter()
            .map(|bit| i64::from(*bit))
            .collect::<Vec<_>>(),
        expected,
        "capabilities.expandedBits"
    );
    assert_eq!(
        capabilities::expanded_capabilities_request_payload(),
        request(expanded_case),
        "capabilities.request.01-37"
    );
}

/// Every service id listed in a `01/03` request, inside its `0x81` container.
fn requested_services(payload: &[u8]) -> Vec<u8> {
    let mut services = Vec::new();
    for value in Tlv::parse(payload).expect("01/03 request").all(0x81) {
        for item in Tlv::parse(value).expect("81 container").all(0x02) {
            if let Some(service) = item.first() {
                services.push(*service);
            }
        }
    }
    services
}

/// `01/07`, `01/08`, `01/31`, `01/3d` and `01/35`.
#[test]
fn device_suite_conforms() {
    let suite = suite("device");
    let dataset = dataset(&suite, "device");

    let info_case = named(&suite, "product-information");
    let product =
        device::parse_product_information(&reply(info_case)).expect("product information");
    assert!(
        product.error_code.is_none(),
        "device.productInformation.errorCode"
    );
    assert_eq!(
        product.hardware_version.as_deref(),
        Some(string(dataset, "hardwareVersion", "device")),
        "device.productInformation.hardwareVersion"
    );
    assert_eq!(
        product.software_version.as_deref(),
        Some(string(dataset, "firmwareVersion", "device")),
        "device.productInformation.firmwareVersion"
    );
    assert_eq!(
        product.serial_number.as_deref(),
        Some(string(dataset, "serialNumber", "device")),
        "device.productInformation.serialNumber"
    );
    assert_eq!(
        product.product_model.as_deref(),
        Some(string(dataset, "productModel", "device")),
        "device.productInformation.productModel"
    );
    assert_eq!(
        product.package_name.as_deref(),
        Some(string(dataset, "packageName", "device")),
        "device.productInformation.packageName"
    );
    assert_eq!(
        product.device_name.as_deref(),
        Some(string(dataset, "deviceName", "device")),
        "device.productInformation.deviceName"
    );
    assert_eq!(
        product.region_code,
        Some(uint(
            field(dataset, "regionCode", "device"),
            "device.regionCode"
        )),
        "device.productInformation.regionCode"
    );
    assert_eq!(
        product.ota_signature_length,
        Some(uint(
            field(dataset, "otaSignatureLength", "device"),
            "device.otaSignatureLength"
        )),
        "device.productInformation.otaSignatureLength"
    );
    assert_eq!(
        device::product_information_request_payload(),
        request(info_case),
        "device.request.01-07"
    );

    let battery_case = named(&suite, "battery");
    let battery = device::parse_battery(&reply(battery_case)).expect("battery");
    assert_eq!(
        battery.level,
        Some(uint(
            field(dataset, "batteryLevel", "device"),
            "device.batteryLevel"
        )),
        "device.battery.level"
    );
    assert_eq!(
        battery
            .component_levels
            .map(|levels| levels.into_iter().map(i64::from).collect()),
        Some(int_list(
            field(dataset, "componentLevels", "device"),
            "device.componentLevels"
        )),
        "device.battery.componentLevels"
    );
    assert_eq!(
        battery
            .component_status
            .map(|levels| levels.into_iter().map(i64::from).collect()),
        Some(int_list(
            field(dataset, "componentStatus", "device"),
            "device.componentStatus"
        )),
        "device.battery.componentStatus"
    );
    assert_eq!(
        device::battery_request_payload(),
        request(battery_case),
        "device.request.01-08"
    );

    let settings_case = named(&suite, "file-sync-flags");
    let settings = device::parse_setting_related(&reply(settings_case)).expect("setting related");
    assert_eq!(
        settings.raw,
        Some(uint(
            field(dataset, "fileSyncFlags", "device"),
            "device.fileSyncFlags"
        )),
        "device.syncSettings.raw"
    );
    assert_eq!(
        settings.tru_sleep_new_sync,
        Some(true),
        "device.syncSettings.truSleepNewSync"
    );
    assert_eq!(
        settings.rri_new_sync,
        Some(true),
        "device.syncSettings.rriNewSync"
    );
    assert_eq!(
        settings.gps_new_sync,
        Some(true),
        "device.syncSettings.gpsNewSync"
    );
    assert_eq!(
        settings.smart_watch_version.as_deref(),
        Some(string(dataset, "smartWatchVersion", "device")),
        "device.syncSettings.smartWatchVersion"
    );
    assert_eq!(
        device::setting_related_request_payload(),
        request(settings_case),
        "device.request.01-31"
    );

    let wear_case = named(&suite, "wear-status");
    let wear = device::parse_wear_status(&reply(wear_case)).expect("wear status");
    check_described_tlv(
        "device.wearStatus",
        field(dataset, "wearStatus", "device"),
        &wear.tlv,
    );
    assert_eq!(
        device::wear_status_request_payload(),
        request(wear_case),
        "device.request.01-3d"
    );

    let connect_case = named(&suite, "connect-status");
    let connect = device::parse_connect_status(&reply(connect_case)).expect("connect status");
    check_described_tlv(
        "device.connectStatus",
        field(dataset, "connectStatus", "device"),
        &connect.tlv,
    );
    assert_eq!(
        device::connect_status_request_payload(),
        request(connect_case),
        "device.request.01-35"
    );
}

/// Compares a `describe` result with the dataset's tag/length/value list.
fn check_described_tlv(label: &str, expected: &Value, actual: &[device::TlvEntry]) {
    let expected = expected
        .as_array()
        .unwrap_or_else(|| panic!("{label} is not an array"));
    assert_eq!(actual.len(), expected.len(), "{label}.count");
    for (index, entry) in expected.iter().enumerate() {
        let prefix = format!("{label}[{index}]");
        assert_eq!(
            actual[index].tag,
            string(entry, "tag", &prefix),
            "{prefix}.tag"
        );
        assert_eq!(
            actual[index].length,
            usize::try_from(number(entry, "length", &prefix)).expect("length"),
            "{prefix}.length"
        );
        assert_eq!(
            actual[index].value,
            entry
                .get("value")
                .map(|value| uint(value, &format!("{prefix}.value"))),
            "{prefix}.value"
        );
    }
}

/// `07/03`, `07/0A` and each `07/0B` record.
#[test]
fn activity_suite_conforms() {
    let suite = suite("activity");
    let dataset = dataset(&suite, "activity");
    let since = u32::try_from(number(dataset, "since", "activity")).expect("since");
    let until = u32::try_from(number(dataset, "until", "activity")).expect("until");

    let totals_case = named(&suite, "activity-totals");
    let totals = activity::parse_totals(&reply(totals_case)).expect("totals");
    let expected_totals = field(dataset, "totals", "activity");
    assert_eq!(
        totals.steps,
        number(expected_totals, "steps", "activity.totals"),
        "activity.totals.steps"
    );
    assert_eq!(
        totals.calories,
        number(expected_totals, "calories", "activity.totals"),
        "activity.totals.calories"
    );
    assert_eq!(
        totals.distance_meters,
        number(expected_totals, "distanceMeters", "activity.totals"),
        "activity.totals.distanceMeters"
    );
    assert_eq!(
        activity::totals_request().payload,
        request(totals_case),
        "activity.request.07-03"
    );

    let records = field(dataset, "records", "activity")
        .as_array()
        .expect("activity.records");

    let count_case = named(&suite, "activity-record-count");
    let count = activity::parse_step_count(&reply(count_case)).expect("count");
    assert_eq!(
        u64::from(count),
        u64::try_from(records.len()).expect("record count"),
        "activity.recordCount"
    );
    assert_eq!(
        activity::step_count_request(since, until).payload,
        request(count_case),
        "activity.request.07-0a"
    );

    let record_cases = named_all(&suite, "activity-step-records");
    assert_eq!(record_cases.len(), 10, "activity.records.exported");
    assert!(
        records.len() >= record_cases.len(),
        "activity.records.dataset has {} records, fewer than the 10 exported",
        records.len()
    );
    for (index, case) in record_cases.iter().enumerate() {
        let record = activity::parse_step_record(&reply(case), index as u16).expect("step record");
        let expected = &records[index];
        let prefix = format!("activity.records[{index}]");
        assert_eq!(
            record.index,
            number(expected, "index", &prefix),
            "{prefix}.index"
        );
        assert_eq!(
            record.base_timestamp,
            number(expected, "baseTimestamp", &prefix),
            "{prefix}.baseTimestamp"
        );
        let expected_samples = field(expected, "samples", &prefix)
            .as_array()
            .expect("samples");
        assert_eq!(
            record.samples.len(),
            expected_samples.len(),
            "{prefix}.samples.count"
        );
        for (position, sample) in record.samples.iter().enumerate() {
            let expected_sample = &expected_samples[position];
            let sample_prefix = format!("{prefix}.samples[{position}]");
            assert_eq!(
                sample.t,
                number(expected_sample, "timestamp", &sample_prefix),
                "{sample_prefix}.timestamp"
            );
            assert_eq!(
                sample.steps.map(i64::from),
                Some(number(expected_sample, "steps", &sample_prefix)),
                "{sample_prefix}.steps"
            );
            assert_eq!(
                sample.kcal_raw.map(i64::from),
                Some(number(
                    expected_sample,
                    "caloriesMillicalories",
                    &sample_prefix
                )),
                "{sample_prefix}.caloriesMillicalories"
            );
            assert_eq!(
                sample.kcal.map(|kcal| kcal.value()),
                Some(
                    number(expected_sample, "caloriesMillicalories", &sample_prefix) as f64
                        / 1_000.0
                ),
                "{sample_prefix}.kcal"
            );
            assert_eq!(
                sample.metres.map(i64::from),
                Some(number(expected_sample, "distanceMeters", &sample_prefix)),
                "{sample_prefix}.distanceMeters"
            );
            assert_eq!(
                sample.hr.map(i64::from),
                Some(number(expected_sample, "heartRate", &sample_prefix)),
                "{sample_prefix}.heartRate"
            );
            assert_eq!(
                sample.spo2.map(i64::from),
                Some(number(expected_sample, "spo2", &sample_prefix)),
                "{sample_prefix}.spo2"
            );
            assert_eq!(
                sample.rhr.map(i64::from),
                Some(number(expected_sample, "restingHeartRate", &sample_prefix)),
                "{sample_prefix}.restingHeartRate"
            );
        }
        assert_eq!(
            activity::step_record_request(index as u16).payload,
            request(case),
            "{prefix}.request"
        );
    }
}

/// `07/0C` and each `07/0D` record.
#[test]
fn sleep_suite_conforms() {
    let suite = suite("sleep");
    let dataset = dataset(&suite, "sleep");
    let since = u32::try_from(number(dataset, "since", "sleep")).expect("since");
    let until = u32::try_from(number(dataset, "until", "sleep")).expect("until");
    let records = field(dataset, "records", "sleep")
        .as_array()
        .expect("sleep.records");

    let count_case = named(&suite, "sleep-record-count");
    let count = activity::parse_sleep_count(&reply(count_case)).expect("count");
    assert_eq!(
        u64::from(count),
        u64::try_from(records.len()).expect("record count"),
        "sleep.recordCount"
    );
    assert_eq!(
        activity::sleep_count_request(since, until).payload,
        request(count_case),
        "sleep.request.07-0c"
    );

    let record_cases = named_all(&suite, "sleep-record");
    assert_eq!(record_cases.len(), 10, "sleep.records.exported");
    assert!(
        records.len() >= record_cases.len(),
        "sleep.records.dataset has {} records, fewer than the 10 exported",
        records.len()
    );
    for (index, case) in record_cases.iter().enumerate() {
        let record = sleep::parse_sleep_record(&reply(case), index as i64).expect("sleep record");
        let expected = &records[index];
        let prefix = format!("sleep.records[{index}]");
        assert_eq!(
            record.index,
            number(expected, "index", &prefix),
            "{prefix}.index"
        );
        let expected_periods = field(expected, "periods", &prefix)
            .as_array()
            .expect("periods");
        assert_eq!(
            record.periods.len(),
            expected_periods.len(),
            "{prefix}.periods.count"
        );
        for (position, period) in record.periods.iter().enumerate() {
            let expected_period = &expected_periods[position];
            let period_prefix = format!("{prefix}.periods[{position}]");
            assert_eq!(
                period.type_code,
                number(expected_period, "typeCode", &period_prefix),
                "{period_prefix}.typeCode"
            );
            assert_eq!(
                period.start,
                number(expected_period, "start", &period_prefix),
                "{period_prefix}.start"
            );
            assert_eq!(
                i64::from(period.minutes),
                number(expected_period, "minutes", &period_prefix),
                "{period_prefix}.minutes"
            );
            assert_eq!(
                period.end,
                number(expected_period, "start", &period_prefix)
                    + 60 * number(expected_period, "minutes", &period_prefix),
                "{period_prefix}.end"
            );
        }
        assert_eq!(
            sleep::record_request(index as u16).payload,
            request(case),
            "{prefix}.request"
        );
    }
}

/// `17/15`, `17/07`, `17/08`, `17/0A`, `17/0C`, `17/14` and `17/16` for one workout.
#[test]
fn workouts_suite_conforms() {
    let suite = suite("workouts");
    let dataset = dataset(&suite, "workouts");
    let expected_workouts = field(dataset, "workouts", "workouts")
        .as_array()
        .expect("workouts.workouts");

    let capability_case = named(&suite, "workout-capability");
    let new_steps = workout::parse_supports_new_steps(&reply(capability_case)).expect("capability");
    assert_eq!(
        new_steps,
        field(dataset, "supportsNewSteps", "workouts")
            .as_bool()
            .expect("supportsNewSteps"),
        "workouts.supportsNewSteps"
    );
    assert_eq!(
        workout::supports_new_steps_request(),
        request(capability_case),
        "workouts.request.17-15"
    );

    let (window_since, window_until) = workout_window(&request(named(&suite, "workout-count")));
    let count_case = named(&suite, "workout-count");
    let listed = match workout::parse_number_list(&reply(count_case)).expect("number list") {
        workout::NumberListReply::Workouts(items) => items,
        workout::NumberListReply::WindowTooWide => panic!("the export must fit one window"),
    };
    let expected_numbers: Vec<&Value> = expected_workouts
        .iter()
        .filter(|item| {
            number(item, "start", "workouts.workouts") >= i64::from(window_since)
                && number(item, "end", "workouts.workouts") <= i64::from(window_until)
        })
        .collect();
    assert_eq!(
        listed.iter().map(|item| item.number).collect::<Vec<_>>(),
        expected_numbers
            .iter()
            .map(|item| number(item, "number", "workouts.workouts"))
            .collect::<Vec<_>>(),
        "workouts.numbers"
    );
    assert_eq!(
        listed.len(),
        expected_workouts.len(),
        "workouts.numbers.exported"
    );
    for item in &listed {
        let expected = expected_numbers
            .iter()
            .find(|workout| number(workout, "number", "workouts") == item.number)
            .unwrap_or_else(|| panic!("workouts.numbers.{} is not in the dataset", item.number));
        let prefix = format!("workouts.numbers.{}", item.number);
        assert_eq!(
            item.data_count,
            number(expected, "dataPageCount", &prefix),
            "{prefix}.dataPageCount"
        );
        assert_eq!(
            item.pace_count,
            number(expected, "pacePageCount", &prefix),
            "{prefix}.pacePageCount"
        );
        assert_eq!(
            item.sp_o2_count,
            number(expected, "spo2PageCount", &prefix),
            "{prefix}.spo2PageCount"
        );
        assert_eq!(
            item.sections_count,
            number(expected, "sectionsPageCount", &prefix),
            "{prefix}.sectionsPageCount"
        );
        assert_eq!(
            item.has_trajectories,
            number(expected, "gpsPointCount", &prefix) > 0,
            "{prefix}.hasTrajectories"
        );
    }
    assert_eq!(
        workout::number_list_request(window_since, window_until),
        request(count_case),
        "workouts.request.17-07"
    );
    match workout::parse_count(&reply(count_case)).expect("count") {
        workout::CountReply::Count(count) => {
            assert_eq!(usize::from(count), expected_numbers.len(), "workouts.count");
        }
        workout::CountReply::WindowTooWide => panic!("the export must fit one window"),
    }

    let pages = field(dataset, "pages", "workouts");
    let page_number =
        u16::try_from(number(pages, "workoutNumber", "workouts.pages")).expect("workout number");
    let expected = expected_workouts
        .iter()
        .find(|workout| number(workout, "number", "workouts") == i64::from(page_number))
        .expect("the replayed workout");
    let data_pages = field(pages, "data", "workouts.pages")
        .as_array()
        .expect("pages.data");
    let pace_pages = field(pages, "pace", "workouts.pages")
        .as_array()
        .expect("pages.pace");
    let spo2_pages = field(pages, "spo2", "workouts.pages")
        .as_array()
        .expect("pages.spo2");
    let section_pages = field(pages, "sections", "workouts.pages")
        .as_array()
        .expect("pages.sections");

    let summary_case = named(&suite, "workout-summary");
    let summary = workout::parse_totals(&reply(summary_case)).expect("summary");
    check_workout_summary(expected, &summary);
    assert_eq!(
        workout::totals_request(page_number),
        request(summary_case),
        "workouts.request.17-08"
    );

    let samples_case = named(&suite, "workout-samples");
    let page = workout::parse_sample_page(&reply(samples_case), 0).expect("sample page");
    let expected_page = &data_pages[0];
    let expected_samples = field(expected_page, "samples", "workouts.pages.data[0]")
        .as_array()
        .expect("samples");
    assert_eq!(
        page.samples.len(),
        expected_samples.len(),
        "workouts.samples.count"
    );
    for (index, sample) in page.samples.iter().enumerate() {
        let expected_sample = &expected_samples[index];
        let prefix = format!("workouts.samples[{index}]");
        assert_eq!(
            sample.t,
            number(expected_sample, "timestamp", &prefix),
            "{prefix}.t"
        );
        assert_eq!(
            sample.heart_rate,
            Some(number(expected_sample, "heartRate", &prefix)),
            "{prefix}.heartRate"
        );
        let speed = sample.speed_meters_per_second.expect("speed");
        let expected_speed = number(expected_sample, "speedTenthsMps", &prefix) as f64 / 10.0;
        assert!(
            (speed - expected_speed).abs() <= 0.05,
            "{prefix}.speedMetersPerSecond: expected {expected_speed}, got {speed}"
        );
        let altitude = sample.altitude_meters.expect("altitude");
        let expected_altitude = number(expected_sample, "altitudeTenthsM", &prefix) as f64 / 10.0;
        assert!(
            (altitude - expected_altitude).abs() <= 0.05,
            "{prefix}.altitudeMeters: expected {expected_altitude}, got {altitude}"
        );
    }
    assert_eq!(
        workout::samples_request(page_number, 0, new_steps),
        request(samples_case),
        "workouts.request.17-0a"
    );

    let pace_case = named(&suite, "workout-pace");
    let pace = workout::parse_pace(&reply(pace_case)).expect("pace");
    let expected_pace = pace_pages[0].as_array().expect("pace page");
    assert_eq!(pace.len(), expected_pace.len(), "workouts.pace.count");
    for (index, block) in pace.iter().enumerate() {
        let expected_block = &expected_pace[index];
        let prefix = format!("workouts.pace[{index}]");
        assert_eq!(
            block.distance,
            Some(number(expected_block, "distance", &prefix)),
            "{prefix}.distance"
        );
        let unit = if number(expected_block, "unit", &prefix) == 0 {
            "km"
        } else {
            "mile"
        };
        assert_eq!(block.unit.as_deref(), Some(unit), "{prefix}.unit");
        assert_eq!(
            block.pace_seconds,
            Some(number(expected_block, "paceSeconds", &prefix)),
            "{prefix}.paceSeconds"
        );
        assert_eq!(
            block.point_index,
            Some(number(expected_block, "pointIndex", &prefix)),
            "{prefix}.pointIndex"
        );
        assert_eq!(
            block.correction,
            Some(number(expected_block, "correction", &prefix)),
            "{prefix}.correction"
        );
    }
    assert_eq!(
        workout::pace_request(page_number, 0),
        request(pace_case),
        "workouts.request.17-0c"
    );

    let spo2_case = named(&suite, "workout-spo2");
    let spo2 = workout::parse_spo2(&reply(spo2_case)).expect("spo2");
    let expected_spo2 = spo2_pages[0].as_array().expect("spo2 page");
    assert_eq!(spo2.len(), expected_spo2.len(), "workouts.spo2.count");
    for (index, block) in spo2.iter().enumerate() {
        let expected_block = &expected_spo2[index];
        let prefix = format!("workouts.spo2[{index}]");
        assert_eq!(
            block.interval,
            Some(number(expected_block, "interval", &prefix)),
            "{prefix}.interval"
        );
        assert_eq!(
            block.value,
            Some(number(expected_block, "value", &prefix)),
            "{prefix}.value"
        );
    }
    assert_eq!(
        workout::spo2_request(page_number, 0),
        request(spo2_case),
        "workouts.request.17-14"
    );

    let sections_case = named(&suite, "workout-sections");
    let sections = match workout::parse_sections(&reply(sections_case)).expect("sections") {
        workout::SectionsReply::Sections(items) => items,
        workout::SectionsReply::NoMore | workout::SectionsReply::Skipped => {
            panic!("the export must carry sections")
        }
    };
    let expected_sections = section_pages[0].as_array().expect("section page");
    assert_eq!(
        sections.len(),
        expected_sections.len(),
        "workouts.sections.count"
    );
    for (index, section) in sections.iter().enumerate() {
        let expected_section = &expected_sections[index];
        let prefix = format!("workouts.sections[{index}]");
        let pairs: [(&str, Option<i64>, &str); 15] = [
            ("number", section.number, "number"),
            ("time", section.time, "timeSeconds"),
            ("distance", section.distance, "distanceMeters"),
            ("pace", section.pace, "paceSeconds"),
            ("heartRate", section.heart_rate, "heartRate"),
            ("cadence", section.cadence, "cadence"),
            ("stepLength", section.step_length, "stepLength"),
            ("totalRise", section.total_rise, "totalRise"),
            ("totalDescend", section.total_descend, "totalDescend"),
            (
                "groundContactTime",
                section.ground_contact_time,
                "groundContactTime",
            ),
            ("groundImpact", section.ground_impact, "groundImpact"),
            ("swingAngle", section.swing_angle, "swingAngle"),
            ("eversion", section.eversion, "eversion"),
            ("avgCadence", section.avg_cadence, "averageCadence"),
            ("intervalType", section.interval_type, "intervalType"),
        ];
        for (name, actual, key) in pairs {
            assert_eq!(
                actual,
                Some(number(expected_section, key, &prefix)),
                "{prefix}.{name}"
            );
        }
    }
    assert_eq!(
        workout::sections_request(page_number, 0),
        request(sections_case),
        "workouts.request.17-16"
    );
}

/// Reads the since/until window from an exported `17/07` request.
fn workout_window(payload: &[u8]) -> (u32, u32) {
    let outer = Tlv::parse(payload).expect("17/07 request");
    let container = Tlv::parse(outer.first(0x81).expect("81 container")).expect("container TLV");
    let since = container
        .first(0x03)
        .and_then(encoding::int)
        .expect("since");
    let until = container
        .first(0x04)
        .and_then(encoding::int)
        .expect("until");
    (
        u32::try_from(since).expect("since"),
        u32::try_from(until).expect("until"),
    )
}

/// Compares the `17/08` summary with the dataset workout the export replays.
fn check_workout_summary(expected: &Value, actual: &workout::WorkoutSummary) {
    let pairs: [(&str, Option<i64>, &str); 13] = [
        ("number", actual.number, "number"),
        ("status", actual.status, "status"),
        ("start", actual.start, "start"),
        ("end", actual.end, "end"),
        ("calories", actual.calories, "calories"),
        ("distanceMeters", actual.distance_meters, "distanceMeters"),
        ("steps", actual.steps, "steps"),
        ("totalTime", actual.total_time, "totalTime"),
        (
            "durationSeconds",
            actual.duration_seconds,
            "durationSeconds",
        ),
        ("minHeartRate", actual.min_heart_rate, "minHeartRate"),
        ("maxHeartRate", actual.max_heart_rate, "maxHeartRate"),
        ("workoutLoad", actual.workout_load, "workoutLoad"),
        ("maxMET", actual.max_met, "maxMet"),
    ];
    for (name, value, key) in pairs {
        assert_eq!(
            value,
            Some(number(expected, key, "workouts.summary")),
            "workouts.summary.{name}"
        );
    }
    for (name, value, key, divisor) in [
        (
            "elevationGainMeters",
            actual.elevation_gain_meters,
            "elevationGainTenths",
            10.0,
        ),
        (
            "elevationLossMeters",
            actual.elevation_loss_meters,
            "elevationLossTenths",
            10.0,
        ),
        (
            "maxAltitudeMeters",
            actual.max_altitude_meters,
            "maxAltitudeTenths",
            10.0,
        ),
        (
            "minAltitudeMeters",
            actual.min_altitude_meters,
            "minAltitudeTenths",
            10.0,
        ),
        (
            "trainingEffectAerobic",
            actual.training_effect_aerobic,
            "aerobicEffectTenths",
            10.0,
        ),
        (
            "trainingEffectAnaerobic",
            actual.training_effect_anaerobic,
            "anaerobicEffectTenths",
            10.0,
        ),
    ] {
        let expected = number(expected, key, "workouts.summary") as f64 / divisor;
        let value = value.unwrap_or_else(|| panic!("workouts.summary.{name} is missing"));
        assert!(
            (value - expected).abs() <= 1e-9,
            "workouts.summary.{name}: expected {expected}, got {value}"
        );
    }
    let vo2 = actual
        .vo2_max_ml_kg_min
        .unwrap_or_else(|| panic!("workouts.summary.vo2Max is missing"));
    let expected_vo2 = field(expected, "vo2Max", "workouts.summary")
        .as_f64()
        .expect("vo2Max");
    assert!(
        (vo2 - expected_vo2).abs() <= 1e-4,
        "workouts.summary.vo2Max: expected {expected_vo2}, got {vo2}"
    );
    assert_eq!(
        actual.recovery_time_minutes,
        Some(number(expected, "recoveryTimeMinutes", "workouts.summary")),
        "workouts.summary.recoveryTimeMinutes"
    );
    assert_eq!(
        actual.activity_type,
        Some(number(expected, "activityType", "workouts.summary")),
        "workouts.summary.type"
    );
}

/// `08/03` and the documented `08/04` no-data answer.
#[test]
fn alarms_suite_conforms() {
    let suite = suite("alarms");
    let dataset = dataset(&suite, "alarms");
    let capabilities = simulator_capabilities();

    let events_case = named(&suite, "event-alarms");
    let events = alarms::parse_event_alarms(&reply(events_case)).expect("event alarms");
    assert_eq!(
        events.len() as i64,
        number(dataset, "eventAlarms", "alarms"),
        "alarms.eventAlarms.count"
    );
    assert_eq!(
        alarms::event_alarms_request().payload,
        request(events_case),
        "alarms.request.08-03"
    );

    assert_eq!(
        capabilities.supports_command(0x08, alarms::SMART_ALARM),
        field(dataset, "smartAlarmAdvertised", "alarms")
            .as_bool()
            .expect("smartAlarmAdvertised"),
        "alarms.smartAlarmAdvertised"
    );

    let smart_case = named(&suite, "smart-alarm");
    let error = alarms::parse_smart_alarm(&reply(smart_case))
        .expect_err("the Fit 4 answers 08/04 with the no-data result");
    match error {
        alarms::AlarmsError::WatchError { code, .. } => {
            assert_eq!(code, 0x0001_e079, "alarms.smartAlarm.errorCode");
        }
        other => panic!("alarms.smartAlarm.error: expected watchError(0x1e079), got {other}"),
    }
    assert_eq!(
        alarms::smart_alarm_request().payload,
        request(smart_case),
        "alarms.request.08-04"
    );
}

/// `03/02`, which the simulator does not advertise.
#[test]
fn contacts_suite_conforms() {
    let suite = suite("contacts");
    let dataset = dataset(&suite, "contacts");
    let capabilities = simulator_capabilities();

    let advertised = field(dataset, "serviceAdvertised", "contacts")
        .as_bool()
        .expect("serviceAdvertised");
    assert_eq!(
        capabilities.supports_service(contacts::SERVICE),
        advertised,
        "contacts.serviceAdvertised"
    );
    let error = contacts::read(
        |service, command| capabilities.supports_command(service, command),
        |_| Ok(Vec::new()),
    )
    .expect_err("the reader must refuse an unadvertised service");
    assert!(
        matches!(error, contacts::ContactsError::Unsupported(_)),
        "contacts.read"
    );

    let capacity_case = named(&suite, "contact-capacity");
    let error = contacts::parse(&reply(capacity_case))
        .expect_err("the simulator answers 03/02 with the no-data result");
    match error {
        contacts::ContactsError::WatchError { code, .. } => {
            assert_eq!(code, 0x0001_e079, "contacts.contactCapacity.errorCode");
        }
        other => {
            panic!("contacts.contactCapacity.error: expected watchError(0x1e079), got {other}")
        }
    }
    assert_eq!(
        contacts::request().payload,
        request(capacity_case),
        "contacts.request.03-02"
    );
}

/// `34/01`: the ping, the dictionary ack and the class gates.
#[test]
fn p2p_suite_conforms() {
    let suite = suite("p2p");
    let dataset = dataset(&suite, "p2p");
    let capabilities = simulator_capabilities();

    let ping_case = named(&suite, "p2p-ping");
    let ping = p2p::P2pPacket::parse(&reply(ping_case)).expect("ping reply");
    assert_eq!(ping.command, 0x03, "p2p.pingReply.command");
    assert_eq!(ping.sequence, 1, "p2p.pingReply.sequence");
    assert_eq!(
        ping.code,
        Some(number(dataset, "pingCode", "p2p")),
        "p2p.pingReply.code"
    );
    assert_eq!(
        ping.source, "hw.watch.health.filesync",
        "p2p.pingReply.source"
    );
    assert_eq!(
        ping.destination, "com.huawei.health",
        "p2p.pingReply.destination"
    );
    assert_eq!(
        p2p::ping_request(1).encode(),
        request(ping_case),
        "p2p.request.ping"
    );

    let dictionary_case = named(&suite, "p2p-dictionary-request");
    let ack = p2p::P2pPacket::parse(&reply(dictionary_case)).expect("dictionary reply");
    assert_eq!(ack.command, 0x03, "p2p.ack.command");
    assert_eq!(ack.sequence, 2, "p2p.ack.sequence");
    assert_eq!(
        ack.code,
        Some(number(dataset, "ackCode", "p2p")),
        "p2p.ack.code"
    );
    assert!(ack.data.is_none(), "p2p.ack.data");

    let classes: Vec<u32> = p2p::DictionaryClass::ALL
        .iter()
        .map(|class| class.id())
        .collect();
    assert_eq!(
        classes.iter().map(|id| i64::from(*id)).collect::<Vec<_>>(),
        int_list(
            field(dataset, "dictionaryClasses", "p2p"),
            "p2p.dictionaryClasses"
        ),
        "p2p.dictionaryClasses"
    );
    for (name, class) in [
        ("skinTemperature", p2p::DictionaryClass::SkinTemperature),
        ("hrv", p2p::DictionaryClass::Hrv),
        ("emotion", p2p::DictionaryClass::Emotion),
        ("sleepApnea", p2p::DictionaryClass::SleepApnea),
    ] {
        assert_eq!(
            i64::from(class.id()),
            number(dataset, &format!("{name}Class"), "p2p"),
            "p2p.{name}Class"
        );
        // Bit 29 (skin temperature) is deliberately absent from the simulator's expanded bits.
        let expected = class != p2p::DictionaryClass::SkinTemperature;
        assert_eq!(
            capabilities.has_bit(class.expanded_capability()),
            expected,
            "p2p.gate.{name}"
        );
    }
    assert_eq!(
        number(dataset, "dataPageCount", "p2p"),
        0,
        "p2p.dataPageCount"
    );

    // The exported dictionary request is the full `cmd 2` the reader builds.
    let dictionary_request = request(dictionary_case);
    let packet = Tlv::parse(&dictionary_request).expect("dictionary request");
    assert_eq!(
        packet.first(0x01).expect("command"),
        &[p2p::P2P_COMMAND_DATA],
        "p2p.request.dictionary.command"
    );
    assert_eq!(
        packet.first(0x02).map(<[u8]>::len),
        Some(2),
        "p2p.request.dictionary.sequenceWidth"
    );
    assert_eq!(
        packet.first(0x05).and_then(encoding::string),
        Some(p2p::LOCAL_FINGERPRINT),
        "p2p.request.dictionary.sourceFingerprint"
    );
    assert_eq!(
        packet.first(0x06).and_then(encoding::string),
        Some(p2p::WATCH_FINGERPRINT),
        "p2p.request.dictionary.destinationFingerprint"
    );
    let body = packet.first(0x07).expect("data body");
    assert_eq!(body.first(), Some(&0x01), "p2p.request.dictionary.data");
    let inner = Tlv::parse(&body[1..]).expect("inner TLV");
    assert_eq!(
        inner.first(0x02).and_then(encoding::int),
        Some(u64::try_from(number(dataset, "hrvClass", "p2p")).expect("hrvClass")),
        "p2p.request.dictionary.class"
    );
    assert_eq!(
        inner.first(0x01).and_then(encoding::int),
        Some(1),
        "p2p.request.dictionary.operation"
    );
    let start = i64::try_from(inner.first(0x05).and_then(encoding::int).expect("start"))
        .expect("start fits");
    let now =
        i64::try_from(inner.first(0x06).and_then(encoding::int).expect("now")).expect("now fits");
    assert_eq!(
        p2p::dictionary_request(2, p2p::DictionaryClass::Hrv, start, now).encode(),
        dictionary_request,
        "p2p.request.dictionary"
    );
}

/// `27/01`, `27/02` and `27/06`.
#[test]
fn watchfaces_suite_conforms() {
    let suite = suite("watchfaces");
    let dataset = dataset(&suite, "watchfaces");
    let expected_parameters = field(dataset, "parameters", "watchfaces");

    let parameters_case = named(&suite, "watchface-parameters");
    let parameters = watchface::parse_parameters(&reply(parameters_case)).expect("parameters");
    assert_eq!(
        parameters.max_version.as_deref(),
        Some(string(
            expected_parameters,
            "maxVersion",
            "watchfaces.parameters"
        )),
        "watchfaces.parameters.maxVersion"
    );
    assert_eq!(
        parameters.width,
        Some(uint(
            field(expected_parameters, "width", "watchfaces.parameters"),
            "width"
        )),
        "watchfaces.parameters.width"
    );
    assert_eq!(
        parameters.height,
        Some(uint(
            field(expected_parameters, "height", "watchfaces.parameters"),
            "height"
        )),
        "watchfaces.parameters.height"
    );
    assert_eq!(
        parameters.file_type,
        Some(uint(
            field(expected_parameters, "fileType", "watchfaces.parameters"),
            "fileType"
        )),
        "watchfaces.parameters.fileType"
    );
    assert_eq!(
        parameters.sort,
        Some(uint(
            field(expected_parameters, "sort", "watchfaces.parameters"),
            "sort"
        )),
        "watchfaces.parameters.sort"
    );
    assert_eq!(
        parameters.other_versions.as_deref(),
        Some(string(
            expected_parameters,
            "otherVersions",
            "watchfaces.parameters"
        )),
        "watchfaces.parameters.otherVersions"
    );
    assert_eq!(
        watchface::parameters_request().payload,
        request(parameters_case),
        "watchfaces.request.27-01"
    );

    let installed_case = named(&suite, "installed-watchfaces");
    let faces = watchface::parse_installed(&reply(installed_case)).expect("faces");
    let expected_faces = field(dataset, "faces", "watchfaces")
        .as_array()
        .expect("watchfaces.faces");
    assert_eq!(faces.len(), expected_faces.len(), "watchfaces.faces.count");
    for (index, face) in faces.iter().enumerate() {
        let expected = &expected_faces[index];
        let prefix = format!("watchfaces.faces[{index}]");
        assert_eq!(
            face.file_name.as_deref(),
            Some(string(expected, "fileName", &prefix)),
            "{prefix}.fileName"
        );
        assert_eq!(
            face.version.as_deref(),
            Some(string(expected, "version", &prefix)),
            "{prefix}.version"
        );
        assert_eq!(
            face.r#type,
            Some(uint(
                field(expected, "typeFlags", &prefix),
                &format!("{prefix}.typeFlags")
            )),
            "{prefix}.typeFlags"
        );
        assert_eq!(
            face.expanded_type,
            Some(uint(
                field(expected, "expandedType", &prefix),
                &format!("{prefix}.expandedType")
            )),
            "{prefix}.expandedType"
        );
    }
    assert_eq!(
        watchface::installed_request().payload,
        request(installed_case),
        "watchfaces.request.27-02"
    );

    let names_case = named(&suite, "watchface-names");
    let names = watchface::parse_names(&reply(names_case)).expect("names");
    assert_eq!(names.len(), expected_faces.len(), "watchfaces.names.count");
    for expected in expected_faces {
        let file_name = string(expected, "fileName", "watchfaces.faces");
        assert_eq!(
            names.get(file_name).map(String::as_str),
            Some(string(expected, "displayName", "watchfaces.faces")),
            "watchfaces.names.{file_name}"
        );
    }
    assert_eq!(
        watchface::names_request(&faces).payload,
        request(names_case),
        "watchfaces.request.27-06"
    );
}

/// `2A/06` and `2A/03`.
#[test]
fn apps_suite_conforms() {
    let suite = suite("apps");
    let dataset = dataset(&suite, "apps");
    let platform = field(dataset, "platform", "apps");

    let parameters_case = named(&suite, "app-parameters");
    let parameters = apps::parse_parameters(&reply(parameters_case)).expect("parameters");
    let pairs: [(&str, Option<u64>, &str); 8] = [
        ("platformType", parameters.r#type, "platformType"),
        ("osApiLevel", parameters.os_api_level, "osApiLevel"),
        ("width", parameters.width, "width"),
        ("height", parameters.height, "height"),
        ("buildLevel", parameters.build_level, "buildLevel"),
        ("osVersion", None, "osVersion"),
        ("screenShape", None, "screenShape"),
        ("buildType", None, "buildType"),
    ];
    for (name, value, key) in pairs {
        if let Some(value) = value {
            assert_eq!(
                value,
                uint(
                    field(platform, key, "apps.platform"),
                    &format!("apps.platform.{key}")
                ),
                "apps.parameters.{name}"
            );
        }
    }
    assert_eq!(
        parameters.os_version.as_deref(),
        Some(string(platform, "osVersion", "apps.platform")),
        "apps.parameters.osVersion"
    );
    assert_eq!(
        parameters.screen_shape.as_deref(),
        Some(string(platform, "screenShape", "apps.platform")),
        "apps.parameters.screenShape"
    );
    assert_eq!(
        parameters.build_type.as_deref(),
        Some(string(platform, "buildType", "apps.platform")),
        "apps.parameters.buildType"
    );
    assert_eq!(
        apps::parameters_request().payload,
        request(parameters_case),
        "apps.request.2A-06"
    );

    let installed_case = named(&suite, "installed-apps");
    let installed = apps::parse_installed(&reply(installed_case)).expect("apps");
    let expected_apps = field(dataset, "apps", "apps")
        .as_array()
        .expect("apps.apps");
    assert_eq!(installed.len(), expected_apps.len(), "apps.apps.count");
    for (index, app) in installed.iter().enumerate() {
        let expected = &expected_apps[index];
        let prefix = format!("apps.apps[{index}]");
        assert_eq!(
            app.package.as_deref(),
            Some(string(expected, "package", &prefix)),
            "{prefix}.package"
        );
        assert_eq!(
            app.version.as_deref(),
            Some(string(expected, "version", &prefix)),
            "{prefix}.version"
        );
        assert_eq!(
            app.size,
            Some(uint(
                field(expected, "size", &prefix),
                &format!("{prefix}.size")
            )),
            "{prefix}.size"
        );
        assert_eq!(
            app.name.as_deref(),
            Some(string(expected, "name", &prefix)),
            "{prefix}.name"
        );
        assert_eq!(
            app.install_time,
            Some(uint(
                field(expected, "installTime", &prefix),
                &format!("{prefix}.installTime")
            )),
            "{prefix}.installTime"
        );
        assert_eq!(
            app.version_code,
            Some(uint(
                field(expected, "versionCode", &prefix),
                &format!("{prefix}.versionCode")
            )),
            "{prefix}.versionCode"
        );
        assert_eq!(
            app.package_type,
            Some(uint(
                field(expected, "packageType", &prefix),
                &format!("{prefix}.packageType")
            )),
            "{prefix}.packageType"
        );
    }
    assert_eq!(
        apps::installed_request().payload,
        request(installed_case),
        "apps.request.2A-03"
    );
}

/// `25/04`, one `25/05` page and `25/06`.
#[test]
fn music_suite_conforms() {
    let suite = suite("music");
    let dataset = dataset(&suite, "music");

    let info_case = named(&suite, "music-parameters");
    let (frame_count, music) = music::parse_info(&reply(info_case)).expect("music info");
    assert_eq!(
        music.available_space,
        Some(uint(
            field(dataset, "availableSpace", "music"),
            "music.availableSpace"
        )),
        "music.capabilities.availableSpace"
    );
    assert_eq!(
        music.format_bits,
        Some(vec![uint(
            field(dataset, "formatBits", "music"),
            "music.formatBits"
        )]),
        "music.capabilities.formatBits"
    );
    assert_eq!(
        music.max_music_count,
        Some(uint(field(dataset, "maxCount", "music"), "music.maxCount")),
        "music.capabilities.maxMusicCount"
    );
    assert_eq!(
        music.current_music_count,
        Some(uint(
            field(dataset, "currentCount", "music"),
            "music.currentCount"
        )),
        "music.capabilities.currentMusicCount"
    );
    assert_eq!(
        frame_count,
        uint(field(dataset, "frameCount", "music"), "music.frameCount"),
        "music.frameCount"
    );
    assert_eq!(
        music::info_request().payload,
        request(info_case),
        "music.request.25-04"
    );

    let tracks_case = named(&suite, "music-tracks");
    let page = music::parse_track_page(&reply(tracks_case), 65_535).expect("track page");
    assert!(page.items.is_empty(), "music.tracks.count");
    assert_eq!(
        music::track_page_request(0, 65_535).payload,
        request(tracks_case),
        "music.request.25-05"
    );

    let playlists_case = named(&suite, "music-playlists");
    let playlists = music::parse_playlists(&reply(playlists_case)).expect("playlists");
    let expected_playlists = field(dataset, "playlists", "music")
        .as_array()
        .expect("music.playlists");
    assert_eq!(
        playlists.len(),
        expected_playlists.len(),
        "music.playlists.count"
    );
    for (index, playlist) in playlists.iter().enumerate() {
        let expected = &expected_playlists[index];
        let prefix = format!("music.playlists[{index}]");
        assert_eq!(
            playlist.id,
            Some(uint(
                field(expected, "id", &prefix),
                &format!("{prefix}.id")
            )),
            "{prefix}.id"
        );
        assert_eq!(
            playlist.name.as_deref(),
            Some(string(expected, "name", &prefix)),
            "{prefix}.name"
        );
        assert_eq!(
            playlist.frame_count,
            Some(uint(
                field(expected, "frameCount", &prefix),
                &format!("{prefix}.frameCount")
            )),
            "{prefix}.frameCount"
        );
    }
    assert_eq!(
        music::playlists_request().payload,
        request(playlists_case),
        "music.request.25-06"
    );
}

/// `2C` transfers, the `rrisqi_data.bin` parser and the two tracked workouts' GPS/PDR files.
#[test]
fn files_suite_conforms() {
    let suite = suite("files");
    let dataset = dataset(&suite, "files");

    let info_case = named(&suite, "file-info");
    let info = file_transfer::parse_info_response(&reply(info_case)).expect("file info");
    assert_eq!(info.max_block_size, 1022, "files.blockSize");

    let sequence = transfer(
        &suite,
        "file",
        file_transfer::FileType::SequenceData,
        700_013,
        info.max_block_size,
    );
    check_transfer(
        "files.sequence_data",
        file_truth(dataset, "sequence_data"),
        &sequence,
        "length",
        "sha256",
    );

    let stress_case = named(&suite, "stress-init");
    let stress_info = file_transfer::parse_init_response(&reply(stress_case)).expect("stress init");
    let stress = transfer(
        &suite,
        "stress",
        file_transfer::FileType::Rri,
        0,
        info.max_block_size,
    );
    check_transfer(
        "files.rrisqi_data.bin",
        file_truth(dataset, "rrisqi_data.bin"),
        &stress,
        "length",
        "sha256",
    );
    assert_eq!(
        stress.len(),
        usize::try_from(stress_info.size).expect("stress size"),
        "files.rrisqi_data.bin.size"
    );
    let parsed = stress::parse(&stress);
    assert_eq!(
        parsed.header().map(|header| header.version),
        Some(3584),
        "files.stress.version"
    );
    assert!(
        parsed.is_unsupported_version(),
        "files.stress.entries: version 3584 must not be parsed as entries"
    );
    assert_eq!(
        parsed.header().map(|header| header.file_size),
        Some(u64::try_from(stress.len()).expect("file size")),
        "files.stress.fileSize"
    );

    let tracks = field(dataset, "tracks", "files")
        .as_array()
        .expect("files.tracks");
    for workout_number in exported_track_numbers(&suite) {
        let truth = tracks
            .iter()
            .find(|track| {
                number(track, "workoutNumber", "files.tracks") == i64::from(workout_number)
            })
            .unwrap_or_else(|| panic!("files.tracks has no workout {workout_number}"));
        let prefix = format!("files.gps.{workout_number}");
        let gps = transfer(
            &suite,
            &format!("gps-{workout_number}"),
            file_transfer::FileType::Gps,
            0,
            info.max_block_size,
        );
        check_transfer(
            &format!("files.{workout_number}_gps.bin"),
            truth,
            &gps,
            "gpsLength",
            "gpsSha256",
        );
        let parsed = gps::parse(&gps);
        assert_eq!(
            parsed.altitude_supported,
            Some(true),
            "{prefix}.altitudeSupported"
        );
        let points = parsed.points.expect("gps points");
        assert_eq!(
            points.len(),
            usize::try_from(number(truth, "gpsPointsInFile", "files.tracks")).expect("point count"),
            "{prefix}.pointCount"
        );
        check_gps_point(
            &format!("{prefix}.first"),
            field(truth, "gpsFirstPoint", "files.tracks"),
            points.first(),
        );
        check_gps_point(
            &format!("{prefix}.last"),
            field(truth, "gpsLastPoint", "files.tracks"),
            points.last(),
        );

        assert!(
            number(truth, "pdrLength", "files.tracks") > 0,
            "{prefix}.pdr.present"
        );
        let pdr = transfer(
            &suite,
            &format!("pdr-{workout_number}"),
            file_transfer::FileType::Pdr,
            0,
            info.max_block_size,
        );
        check_transfer(
            &format!("files.{workout_number}_pdr.bin"),
            truth,
            &pdr,
            "pdrLength",
            "pdrSha256",
        );
        let parsed = pdr::parse(&pdr);
        let points = parsed.points.expect("pdr points");
        assert_eq!(
            points.len(),
            usize::try_from(number(truth, "pdrPointsInFile", "files.tracks")).expect("point count"),
            "files.pdr.{workout_number}.pointCount"
        );
        check_pdr_point(
            &format!("files.pdr.{workout_number}.first"),
            field(truth, "pdrFirstPoint", "files.tracks"),
            points.first(),
        );
        check_pdr_point(
            &format!("files.pdr.{workout_number}.last"),
            field(truth, "pdrLastPoint", "files.tracks"),
            points.last(),
        );
    }

    // Old sync (`0A`): the name list and reassembled TruSleep fallback files.
    let init_case = named(&suite, "legacy-init");
    let names = file_transfer::parse_legacy_init_response(&reply(init_case)).expect("legacy init");
    let expected_names: Vec<String> = field(dataset, "files", "files")
        .as_array()
        .expect("files.files")
        .iter()
        .map(|file| string(file, "name", "files.files").to_owned())
        .filter(|name| name == "sleep_state.bin" || name == "sleep_data.bin")
        .collect();
    assert_eq!(names, expected_names, "files.legacy.names");
    for (label, name) in [
        ("legacy-sleep-state-", "sleep_state.bin"),
        ("legacy-sleep-data-", "sleep_data.bin"),
    ] {
        let data = reassemble_legacy(&suite, label);
        check_transfer(
            &format!("files.{name}"),
            file_truth(dataset, name),
            &data,
            "length",
            "sha256",
        );
    }

    // The responder numbers every block from zero, so the reader's packet counter must detect the
    // documented `sleep_state.bin` mismatch.
    let blocks: Vec<&Case> = suite
        .cases
        .iter()
        .filter(|case| {
            case.name.starts_with("legacy-sleep-state-") && case.name.contains("-block-")
        })
        .collect();
    assert_eq!(blocks.len(), 3, "files.legacy.sleep-state.blocks");
    let size = u32::try_from(number(
        file_truth(dataset, "sleep_state.bin"),
        "length",
        "files",
    ))
    .expect("size");
    let mut reassembly =
        file_transfer::LegacyReassembly::new("sleep_state.bin", size).expect("new");
    let mut error = None;
    for case in &blocks {
        for payload in replies(case) {
            if payload.is_empty() {
                continue;
            }
            if let Err(failure) = reassembly.push(&payload) {
                error = Some(failure);
                break;
            }
        }
        if error.is_some() {
            break;
        }
    }
    assert!(
        matches!(
            error,
            Some(file_transfer::FileTransferError::PacketNumberMismatch { .. })
        ),
        "files.legacy.download: expected the documented packet-number mismatch, got {error:?}"
    );
}

/// The dataset entry for one named file.
fn file_truth<'a>(dataset: &'a Value, name: &str) -> &'a Value {
    field(dataset, "files", "files")
        .as_array()
        .expect("files.files")
        .iter()
        .find(|file| string(file, "name", "files.files") == name)
        .unwrap_or_else(|| panic!("files.files has no {name}"))
}

/// Workout numbers that have an exported GPS transfer, in fixture order.
fn exported_track_numbers(suite: &Suite) -> Vec<u16> {
    let mut numbers = Vec::new();
    for case in &suite.cases {
        if let Some(rest) = case.name.strip_prefix("gps-")
            && let Some(number) = rest.strip_suffix("-init")
        {
            numbers.push(number.parse::<u16>().expect("workout number"));
        }
    }
    assert!(!numbers.is_empty(), "files has no exported GPS transfers");
    numbers
}

/// Reassembles one `2C` transfer from its exported init and block replies, checking every block
/// request against the builder and the accumulated offset.
fn transfer(
    suite: &Suite,
    label: &str,
    file_type: file_transfer::FileType,
    dictionary_id: u32,
    block_size: u32,
) -> Vec<u8> {
    let init_case = named(suite, &format!("{label}-init"));
    let init = file_transfer::parse_init_response(&reply(init_case)).expect("init response");
    assert_eq!(init.file_type, Some(file_type), "{label}.init.fileType");
    let mut reassembly =
        file_transfer::Reassembly::new(init.file_id, init.size).expect("reassembly");
    let expected_blocks = usize::try_from(init.size.div_ceil(block_size)).expect("block count");
    let mut blocks = 0_usize;
    for index in 0.. {
        let name = format!("{label}-block-{index:03}");
        let Some(case) = suite.cases.iter().find(|case| case.name == name) else {
            break;
        };
        let offset = u32::try_from(reassembly.received()).expect("offset");
        let remaining = u64::from(init.size).saturating_sub(u64::from(offset));
        let size = u32::try_from(remaining.min(u64::from(block_size))).expect("block size");
        assert_eq!(
            file_transfer::block_request(init.file_id, file_type, offset, size, dictionary_id)
                .payload,
            request(case),
            "{name}.request"
        );
        for payload in replies(case) {
            reassembly.push(&payload).expect("push");
        }
        blocks += 1;
    }
    assert_eq!(blocks, expected_blocks, "{label}.blocks");
    reassembly.finish().expect("complete transfer").to_vec()
}

/// Compares a reassembled file with its dataset length and SHA-256.
fn check_transfer(label: &str, truth: &Value, data: &[u8], length_key: &str, hash_key: &str) {
    assert_eq!(
        data.len(),
        usize::try_from(number(truth, length_key, label)).expect("length"),
        "{label}.length"
    );
    assert_eq!(
        sha256_hex(data),
        string(truth, hash_key, label),
        "{label}.sha256"
    );
}

/// Concatenates the exported `0A/05` data pushes of one old-sync transfer.
fn reassemble_legacy(suite: &Suite, prefix: &str) -> Vec<u8> {
    let mut data = Vec::new();
    for case in &suite.cases {
        if !case.name.starts_with(prefix) || !case.name.contains("-block-") {
            continue;
        }
        let services = int_list(case.json_out("services"), "expected.services");
        let commands = int_list(case.json_out("commands"), "expected.commands");
        let payloads = replies(case);
        let count = services.len().min(commands.len()).min(payloads.len());
        for index in 0..count {
            if services[index] == 0x0a && commands[index] == 0x05 {
                data.extend_from_slice(payloads[index].get(1..).unwrap_or_default());
            }
        }
    }
    assert!(!data.is_empty(), "{prefix} produced no data");
    data
}

/// Compares one decoded GPS point with the dataset, allowing the Swift parser's documented ~1 m
/// offset (the frozen reader adds the header origin twice).
fn check_gps_point(label: &str, expected: &Value, actual: Option<&gps::GpsPoint>) {
    let actual = actual.unwrap_or_else(|| panic!("{label} is missing"));
    let latitude = field(expected, "latitudeDegrees", label)
        .as_f64()
        .expect("latitude");
    let longitude = field(expected, "longitudeDegrees", label)
        .as_f64()
        .expect("longitude");
    let delta_latitude = (actual.latitude - latitude) * 111_320.0;
    let delta_longitude = (actual.longitude - longitude) * 111_320.0 * latitude.to_radians().cos();
    let offset = (delta_latitude * delta_latitude + delta_longitude * delta_longitude).sqrt();
    assert!(
        offset <= 2.0,
        "{label}.offsetMeters: {offset:.3} m from the dataset point"
    );
    assert_eq!(actual.t, number(expected, "timestamp", label), "{label}.t");
    assert_eq!(
        actual.pause,
        field(expected, "paused", label).as_bool().expect("paused"),
        "{label}.paused"
    );
    let altitude = field(expected, "altitudeMeters", label)
        .as_f64()
        .expect("altitude");
    let decoded = actual
        .altitude
        .unwrap_or_else(|| panic!("{label}.altitude is missing"));
    assert!(
        (decoded - altitude).abs() <= 0.5,
        "{label}.altitude: expected {altitude}, got {decoded}"
    );
}

/// Compares one decoded PDR point with the dataset.
fn check_pdr_point(label: &str, expected: &Value, actual: Option<&pdr::PdrPoint>) {
    let actual = actual.unwrap_or_else(|| panic!("{label} is missing"));
    assert_eq!(actual.t, number(expected, "timestamp", label), "{label}.t");
    let yaw = field(expected, "yawDegrees", label).as_f64().expect("yaw");
    assert!(
        (actual.yaw_degrees - yaw).abs() <= 0.01,
        "{label}.yawDegrees: expected {yaw}, got {}",
        actual.yaw_degrees
    );
    let distance = field(expected, "distanceMeters", label)
        .as_f64()
        .expect("distance");
    assert!(
        (actual.distance_meters - distance).abs() <= 0.05,
        "{label}.distanceMeters: expected {distance}, got {}",
        actual.distance_meters
    );
    assert_eq!(
        i64::from(actual.quality),
        number(expected, "quality", label),
        "{label}.quality"
    );
}

/// Every `fixtures/sim/*.json` file is covered by one of the per-area tests.
#[test]
fn every_exported_suite_is_covered() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sim");
    let mut on_disk: Vec<String> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", root.display()))
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .filter(|name| name.ends_with(".json"))
        .map(|name| name.trim_end_matches(".json").to_owned())
        .collect();
    on_disk.sort();
    let mut expected: Vec<String> = AREAS.iter().map(|area| (*area).to_owned()).collect();
    expected.sort();
    assert_eq!(
        on_disk, expected,
        "fixtures/sim does not match the covered areas"
    );

    for area in AREAS {
        let suite = suite(area);
        assert!(!suite.cases.is_empty(), "sim.{area} has no cases");
        let _ = dataset(&suite, area);
        let services: BTreeSet<u64> = suite
            .cases
            .iter()
            .filter(|case| case.expected.get("services").is_some())
            .flat_map(|case| int_list(case.json_out("services"), "expected.services"))
            .map(|service| u64::try_from(service).expect("service"))
            .collect();
        assert!(!services.is_empty(), "sim.{area} has no exported replies");
    }
}
