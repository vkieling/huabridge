//! Device responder against `fixtures/codec/device-info.json`.
//!
//! The device fixture is a set of canned responses for `HuaweiDeviceReader`, so this suite first
//! decodes those with a test-only decoder written from `docs/data/device.md` and checks the
//! fixture's own expectations. Only a decoder proven that way is then applied to the simulator's
//! replies, which are compared with the dataset ground truth.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

#[path = "s2a_common/mod.rs"]
mod common;

use huabridge_sim::areas::SESSION_COMMAND_LIMIT;
use huabridge_sim::areas::device::DeviceResponder;

use common::{
    Responder, SimDataset, context, dataset, handle_single, int, request, result_code, text, tlv,
};

/// Cases that exercise the composite reader rather than a single reply.
const READER_ONLY_CASES: [&str; 2] = ["setting-related", "read-all-supported-device-config"];

/// Product information decoded from `01/07`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Product {
    hardware: Option<String>,
    software: Option<String>,
    serial: Option<String>,
    model: Option<String>,
    package: Option<String>,
    name: Option<String>,
    region: Option<u16>,
    ota_length: Option<u16>,
    error: Option<u32>,
}

/// Battery decoded from `01/08`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Battery {
    level: Option<u8>,
    components: Option<Vec<u8>>,
    status: Option<Vec<u8>>,
    error: Option<u32>,
}

#[test]
fn device_decoders_match_the_fixture_responses() {
    let suite = huabridge_test_fixtures::load("codec", "device-info");

    suite.assert_all(|case| {
        let responses = case.json_in("responses");
        match case.name.as_str() {
            "product-information" => {
                let payload = response(responses, "1/7");
                let product = decode_product(&payload);
                let expected = case.json_out("output");
                compare_product(&product, expected)
            }
            "product-information-error-186aa" => {
                let payload = response(responses, "1/7");
                let product = decode_product(&payload);
                let expected = case.json_out("output");
                common::check(
                    product.error == Some(int(&[0x00, 0x01, 0x86, 0xaa])),
                    &format!("expected 0x000186aa, got {:?}", product.error),
                )
                .and_then(|()| {
                    let code = expected
                        .get("errorCode")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default();
                    common::check(code == "0x000186aa", "fixture errorCode")
                })
            }
            "battery" => {
                let payload = response(responses, "1/8");
                let battery = decode_battery(&payload);
                let expected = case.json_out("output");
                compare_battery(&battery, expected)
            }
            "wear-status" => {
                let payload = response(responses, "1/61");
                let decoded = describe_tlv(&payload);
                let expected = case.json_out("output");
                common::check(
                    describe_matches(&decoded, expected.get("tlv")),
                    &format!("wear status tags: {decoded:?}"),
                )
            }
            "connect-status" => {
                let payload = response(responses, "1/53");
                let decoded = describe_tlv(&payload);
                let expected = case.json_out("output");
                common::check(
                    describe_matches(&decoded, expected.get("tlv")),
                    &format!("connect status tags: {decoded:?}"),
                )
            }
            other => common::check(
                READER_ONLY_CASES.contains(&other),
                &format!("unhandled fixture case {other}"),
            ),
        }
    });
}

#[test]
fn product_information_and_battery_need_the_transaction_envelope() {
    let dataset = dataset(21);
    let mut responder = DeviceResponder::new(dataset.clone());
    let mut plain = context(false);
    let mut encrypted = context(true);

    for command in [0x07u8, 0x08] {
        let request = request(0x01, command, Vec::new());
        let reply = handle_single(&mut responder, &request, &mut plain);
        assert_eq!(result_code(&reply), Some(0x0001_86aa));
    }

    let product_reply = handle_single(
        &mut responder,
        &request(0x01, 0x07, Vec::new()),
        &mut encrypted,
    );
    let product = decode_product(&product_reply.payload);
    assert_eq!(product.hardware.as_deref(), Some(SIM_HARDWARE));
    assert_eq!(product.software.as_deref(), Some(SIM_FIRMWARE));
    assert_eq!(product.serial.as_deref(), Some(SIM_SERIAL));
    assert_eq!(product.model.as_deref(), Some(SIM_MODEL));
    assert_eq!(product.package.as_deref(), Some(SIM_PACKAGE));
    assert_eq!(product.name.as_deref(), Some(SIM_NAME));
    assert_eq!(product.region, Some(SIM_REGION));
    assert_eq!(product.ota_length, Some(SIM_OTA_LENGTH));

    let battery_reply = handle_single(
        &mut responder,
        &request(0x01, 0x08, Vec::new()),
        &mut encrypted,
    );
    let battery = decode_battery(&battery_reply.payload);
    assert_eq!(battery.level, Some(SIM_BATTERY));
    assert_eq!(battery.components, Some(vec![SIM_BATTERY, 100]));
    assert_eq!(battery.status, Some(vec![0, 0]));
}

#[test]
fn setting_wear_and_connect_status_do_not_need_the_envelope() {
    let dataset = dataset(21);
    let mut responder = DeviceResponder::new(dataset);
    let mut ctx = context(false);

    let setting = handle_single(&mut responder, &request(0x01, 0x31, Vec::new()), &mut ctx);
    let fields = tlv(&setting.payload);
    assert_eq!(fields.first(0x02).map(int), Some(0x0e));
    assert_eq!(fields.first(0x03).map(text).as_deref(), Some(SIM_FIRMWARE));

    let wear = handle_single(&mut responder, &request(0x01, 0x3d, Vec::new()), &mut ctx);
    let wear_fields = tlv(&wear.payload);
    assert_eq!(wear_fields.first(0x01), Some([0x00].as_slice()));
    assert_eq!(wear_fields.first(0x02), Some([0x01, 0x02].as_slice()));

    let connect = handle_single(&mut responder, &request(0x01, 0x35, Vec::new()), &mut ctx);
    assert_eq!(tlv(&connect.payload).first(0x01), Some([0x01].as_slice()));
}

#[test]
fn device_responder_ignores_foreign_commands() {
    let dataset = dataset(21);
    let mut responder = DeviceResponder::new(dataset);
    let mut ctx = context(true);
    assert!(
        responder
            .handle(&request(0x01, 0x27, Vec::new()), &mut ctx)
            .is_none()
    );
    assert!(
        responder
            .handle(&request(0x07, 0x0b, Vec::new()), &mut ctx)
            .is_none()
    );
}

#[test]
fn session_too_long_refuses_every_device_command() {
    let dataset = dataset(21);
    let mut responder = DeviceResponder::new(dataset);
    let mut ctx = context(true);
    ctx.commands_served = SESSION_COMMAND_LIMIT;
    for command in [0x07u8, 0x08, 0x31, 0x3d, 0x35] {
        let reply = handle_single(
            &mut responder,
            &request(0x01, command, Vec::new()),
            &mut ctx,
        );
        assert_eq!(result_code(&reply), Some(0x0001_86a4));
    }
}

// Values are read from the dataset constants so a change to the synthetic identity fails loudly.
use huabridge_sim::dataset::{
    SIM_BATTERY_PERCENT as SIM_BATTERY, SIM_DEVICE_NAME as SIM_NAME,
    SIM_FIRMWARE_VERSION as SIM_FIRMWARE, SIM_HARDWARE_VERSION as SIM_HARDWARE,
    SIM_OTA_SIGNATURE_LENGTH as SIM_OTA_LENGTH, SIM_PACKAGE_NAME as SIM_PACKAGE,
    SIM_PRODUCT_MODEL as SIM_MODEL, SIM_REGION_CODE as SIM_REGION, SIM_SERIAL_NUMBER as SIM_SERIAL,
};

// Decoders written from `docs/data/device.md`.

fn response(responses: &serde_json::Value, key: &str) -> Vec<u8> {
    let value = responses
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("missing canned response {key}"));
    hex::decode(value).expect("canned response is hex")
}

fn decode_product(payload: &[u8]) -> Product {
    let fields = tlv(payload);
    Product {
        hardware: fields.first(0x03).map(text),
        software: fields.first(0x07).map(text),
        serial: fields.first(0x09).map(text),
        model: fields
            .first(0x0a)
            .map(|value| text(value).trim().to_owned()),
        package: fields.first(0x0f).map(text),
        name: fields.first(0x11).map(text),
        region: fields.first(0x14).map(|value| int(value) as u16),
        ota_length: fields.first(0x27).map(|value| int(value) as u16),
        error: fields.first(0x7f).map(int),
    }
}

fn decode_battery(payload: &[u8]) -> Battery {
    let fields = tlv(payload);
    Battery {
        level: fields
            .first(0x01)
            .map(|value| u8::try_from(int(value)).expect("battery level")),
        components: fields.first(0x02).map(<[u8]>::to_vec),
        status: fields.first(0x03).map(<[u8]>::to_vec),
        error: fields.first(0x7f).map(int),
    }
}

fn compare_product(product: &Product, expected: &serde_json::Value) -> Result<(), String> {
    let pairs = [
        ("hardwareVersion", product.hardware.as_deref()),
        ("softwareVersion", product.software.as_deref()),
        ("serialNumber", product.serial.as_deref()),
        ("productModel", product.model.as_deref()),
        ("packageName", product.package.as_deref()),
        ("deviceName", product.name.as_deref()),
    ];
    for (key, actual) in pairs {
        let expected = expected
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        common::check(actual == Some(expected), &format!("{key}: {actual:?}"))?;
    }
    let region = expected
        .get("regionCode")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    common::check(product.region == region, "regionCode")?;
    let ota = expected
        .get("otaSignatureLength")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    common::check(product.ota_length == ota, "otaSignatureLength")
}

fn compare_battery(battery: &Battery, expected: &serde_json::Value) -> Result<(), String> {
    let level = expected
        .get("level")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u8::try_from(value).ok());
    common::check(battery.level == level, "level")?;
    let components = expected
        .get("componentLevels")
        .and_then(serde_json::Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(serde_json::Value::as_u64)
                .filter_map(|value| u8::try_from(value).ok())
                .collect::<Vec<u8>>()
        });
    common::check(battery.components == components, "componentLevels")?;
    let status = expected
        .get("componentStatus")
        .and_then(serde_json::Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(serde_json::Value::as_u64)
                .filter_map(|value| u8::try_from(value).ok())
                .collect::<Vec<u8>>()
        });
    common::check(battery.status == status, "componentStatus")
}

/// Swift `HuaweiDeviceReader.describe`: tag, length and a numeric value when it fits in 4 bytes.
fn describe_tlv(payload: &[u8]) -> Vec<(u8, usize, Option<u32>)> {
    tlv(payload)
        .fields()
        .iter()
        .map(|field| {
            let value = if field.value.len() <= 4 && !field.value.is_empty() {
                Some(int(&field.value))
            } else {
                None
            };
            (field.tag, field.value.len(), value)
        })
        .collect()
}

fn describe_matches(
    decoded: &[(u8, usize, Option<u32>)],
    expected: Option<&serde_json::Value>,
) -> bool {
    let Some(expected) = expected.and_then(serde_json::Value::as_array) else {
        return false;
    };
    if decoded.len() != expected.len() {
        return false;
    }
    decoded
        .iter()
        .zip(expected)
        .all(|((tag, length, value), entry)| {
            let tag_matches = entry
                .get("tag")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|text| text == format!("0x{tag:02x}"));
            let length_matches = entry
                .get("length")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|expected| expected == *length as u64);
            let value_matches = match (value, entry.get("value")) {
                (Some(actual), Some(expected)) => expected
                    .as_u64()
                    .is_some_and(|expected| expected == u64::from(*actual)),
                (None, None) => true,
                _ => false,
            };
            tag_matches && length_matches && value_matches
        })
}

#[test]
fn dataset_device_identity_is_clearly_synthetic() {
    let dataset = SimDataset::generate(21, common::now());
    assert!(dataset.device.serial_number.starts_with("SIM"));
    assert!(dataset.device.device_name.contains("SIM"));
    assert_eq!(dataset.device.battery_level, 76);
    let other = SimDataset::generate(22, common::now());
    assert_eq!(other.seed, 22);
    assert_ne!(dataset.activity, other.activity);
}
