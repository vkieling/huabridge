//! The documented requests of every area, in the order a reader sends them.

use huabridge_proto::message::Message;
use huabridge_proto::policy::Area;
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::areas::other;
use crate::areas::p2p;
use crate::dataset::{KNOWN_SERVICES, SimDataset, known_commands};

/// One named request an area suite replays.
pub(super) struct AreaRequest {
    pub(super) name: &'static str,
    pub(super) message: Message,
}

impl AreaRequest {
    fn new(name: &'static str, service: u8, command: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            name,
            message: Message::new(service, command, payload),
        }
    }
}

/// The documented requests of one area, in the order a reader sends them.
pub(super) fn area_requests(area: Area, dataset: &SimDataset) -> Vec<AreaRequest> {
    match area {
        Area::Capabilities => capabilities_requests(dataset),
        Area::Device => device_requests(),
        Area::Activity => activity_requests(dataset),
        Area::Sleep => sleep_requests(dataset),
        Area::Workouts => workouts_requests(dataset),
        Area::Alarms => vec![
            AreaRequest::new("event-alarms", 0x08, 0x03, Tlv::encode_empty_tags(&[0x01])),
            AreaRequest::new("smart-alarm", 0x08, 0x04, Tlv::encode_empty_tags(&[0x01])),
        ],
        Area::Watchfaces => watchface_requests(),
        Area::Apps => vec![
            AreaRequest::new(
                "app-parameters",
                0x2a,
                0x06,
                Tlv::encode_empty_tags(&[0x81]),
            ),
            AreaRequest::new(
                "installed-apps",
                0x2a,
                0x03,
                Tlv::encode_empty_tags(&[0x81]),
            ),
        ],
        Area::Music => vec![
            AreaRequest::new(
                "music-parameters",
                0x25,
                0x04,
                Tlv::encode_empty_tags(&[0x01, 0x02, 0x03]),
            ),
            AreaRequest::new(
                "music-tracks",
                0x25,
                0x05,
                Tlv::encode(&[
                    TlvField::new(0x01, 0_u16.to_be_bytes()),
                    TlvField::new(0x04, u16::MAX.to_be_bytes()),
                ]),
            ),
            AreaRequest::new(
                "music-playlists",
                0x25,
                0x06,
                Tlv::encode_empty_tags(&[0x01]),
            ),
        ],
        Area::Contacts => vec![AreaRequest::new(
            "contact-capacity",
            0x03,
            0x02,
            Tlv::encode(&[
                TlvField::new(0x01, Vec::new()),
                TlvField::new(0x02, Vec::new()),
            ]),
        )],
        // The files suite drives complete transfers (init → info → every block → complete) so the
        // client can reassemble and hash each file; `files_cases` owns those requests.
        Area::Files => Vec::new(),
        Area::P2p => p2p_requests(dataset),
    }
}

/// `01/02`, `01/03` and `01/37` exactly as `HuaweiCapabilityProbe.discoverAll` sends them.
///
/// Every requested service goes inside one `0x81`; the export used to open one container per
/// service.
fn capabilities_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let mut command_fields = Vec::new();
    let services =
        std::iter::once(0x01_u8).chain(KNOWN_SERVICES.iter().copied().filter(|service| {
            dataset.capabilities.supports_service(*service) && known_commands(*service).is_some()
        }));
    for service in services {
        command_fields.push(TlvField::new(0x02, vec![service]));
        command_fields.push(TlvField::new(
            0x03,
            known_commands(service).unwrap_or(&[]).to_vec(),
        ));
    }
    vec![
        AreaRequest::new(
            "supported-services",
            0x01,
            0x02,
            Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())]),
        ),
        AreaRequest::new(
            "supported-commands",
            0x01,
            0x03,
            Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&command_fields))]),
        ),
        AreaRequest::new(
            "expanded-capabilities",
            0x01,
            0x37,
            Tlv::encode_empty_tags(&[0x01]),
        ),
    ]
}

fn device_requests() -> Vec<AreaRequest> {
    vec![
        AreaRequest::new(
            "product-information",
            0x01,
            0x07,
            Tlv::encode_empty_tags(&[
                0x01, 0x02, 0x07, 0x09, 0x0a, 0x11, 0x12, 0x16, 0x1a, 0x1d, 0x1e, 0x1f, 0x20, 0x21,
                0x22, 0x23,
            ]),
        ),
        AreaRequest::new("battery", 0x01, 0x08, Tlv::encode_empty_tags(&[0x01])),
        AreaRequest::new(
            "file-sync-flags",
            0x01,
            0x31,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06]),
        ),
        AreaRequest::new("wear-status", 0x01, 0x3d, Tlv::encode_empty_tags(&[0x01])),
        AreaRequest::new(
            "connect-status",
            0x01,
            0x35,
            Tlv::encode(&[TlvField::new(0x01, vec![0x01])]),
        ),
    ]
}

fn activity_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let (since, until) = activity_window(dataset);
    let mut requests = vec![
        AreaRequest::new(
            "activity-totals",
            0x07,
            0x03,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "activity-record-count",
            0x07,
            0x0a,
            window_request(since, until),
        ),
    ];
    for index in 0_u16..10 {
        requests.push(AreaRequest::new(
            "activity-step-records",
            0x07,
            0x0b,
            index_request(index),
        ));
    }
    requests
}

fn sleep_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let mut requests = vec![AreaRequest::new(
        "sleep-record-count",
        0x07,
        0x0c,
        window_request(dataset.sleep.since, dataset.sleep.until),
    )];
    for index in 0_u16..10 {
        requests.push(AreaRequest::new(
            "sleep-record",
            0x07,
            0x0d,
            index_request(index),
        ));
    }
    requests
}

fn workouts_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let first_workout = dataset.workouts.workouts.first();
    let since = first_workout.map_or(0, |workout| workout.start);
    let until = dataset
        .workouts
        .workouts
        .last()
        .map_or(since, |workout| workout.end);
    let first = first_workout.map(|workout| workout.number);
    let mut requests = vec![
        AreaRequest::new(
            "workout-capability",
            0x17,
            0x15,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "workout-count",
            0x17,
            0x07,
            Tlv::encode(&[TlvField::new(
                0x81,
                Tlv::encode(&[
                    TlvField::new(0x03, since.to_be_bytes()),
                    TlvField::new(0x04, until.to_be_bytes()),
                ]),
            )]),
        ),
    ];
    let Some(first) = first else {
        return requests;
    };
    requests.push(AreaRequest::new(
        "workout-summary",
        0x17,
        0x08,
        workout_request(first, &[0x02]),
    ));
    requests.push(AreaRequest::new(
        "workout-samples",
        0x17,
        0x0a,
        Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(0x02, first.to_be_bytes()),
                TlvField::new(0x03, 0_u16.to_be_bytes()),
                TlvField::new(0x06, vec![0x01]),
                TlvField::new(0x07, Vec::new()),
            ]),
        )]),
    ));
    requests.push(AreaRequest::new(
        "workout-pace",
        0x17,
        0x0c,
        Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(0x02, first.to_be_bytes()),
                TlvField::new(0x08, 0_u16.to_be_bytes()),
            ]),
        )]),
    ));
    for (command, name) in [(0x14_u8, "workout-spo2"), (0x16, "workout-sections")] {
        requests.push(AreaRequest::new(
            name,
            0x17,
            command,
            Tlv::encode(&[
                TlvField::new(0x01, first.to_be_bytes()),
                TlvField::new(0x02, 0_u16.to_be_bytes()),
                TlvField::new(0x03, Vec::new()),
            ]),
        ));
    }
    requests
}

fn watchface_requests() -> Vec<AreaRequest> {
    let faces = other::watchfaces();
    let entries: Vec<u8> = faces
        .iter()
        .flat_map(|face| {
            Tlv::encode(&[TlvField::new(
                0x83,
                Tlv::encode(&[TlvField::new(0x04, face.file_name.as_bytes().to_vec())]),
            )])
        })
        .collect();
    let names = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x82, entries),
    ]);
    vec![
        AreaRequest::new(
            "watchface-parameters",
            0x27,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x0e, 0x0f]),
        ),
        AreaRequest::new(
            "installed-watchfaces",
            0x27,
            0x02,
            Tlv::encode(&[
                TlvField::new(0x01, Vec::new()),
                TlvField::new(0x06, vec![0x03]),
            ]),
        ),
        AreaRequest::new("watchface-names", 0x27, 0x06, names),
    ]
}

/// P2P ping and one dictionary request, in the documented shape.
///
/// `docs/data/p2p.md` puts the sequence in a two-byte short; the exported ping
/// used to send four bytes. The watch's ack echoes the request sequence, so the reply is two bytes
/// wide too. The dataset has no `cmd 2` data pages, so the dictionary request is answered with an
/// empty ack (Fit 4 quirk 6) and no data case is exported.
fn p2p_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let start_ms = u64::from(
        dataset
            .activity
            .records
            .first()
            .map_or(0, |record| record.base_timestamp),
    )
    .saturating_mul(1_000);
    let now_ms = u64::try_from(dataset.generated_at.timestamp_millis()).unwrap_or(0);
    let inner = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_be(p2p::HRV_CLASS)),
        TlvField::new(0x05, start_ms.to_be_bytes().to_vec()),
        TlvField::new(0x06, now_ms.to_be_bytes().to_vec()),
        TlvField::new(0x0d, vec![0x01]),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&inner);
    vec![
        AreaRequest::new(
            "p2p-ping",
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, vec![p2p::COMMAND_PING]),
                TlvField::new(0x02, 1_u16.to_be_bytes()),
                TlvField::new(0x03, p2p::PING_PACKAGE.as_bytes().to_vec()),
                TlvField::new(0x04, p2p::FILESYNC_PACKAGE.as_bytes().to_vec()),
            ]),
        ),
        AreaRequest::new(
            "p2p-dictionary-request",
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, vec![p2p::COMMAND_DATA]),
                TlvField::new(0x02, 2_u16.to_be_bytes()),
                TlvField::new(0x03, p2p::DICTIONARY_MODULE.as_bytes().to_vec()),
                TlvField::new(0x04, p2p::FILESYNC_PACKAGE.as_bytes().to_vec()),
                TlvField::new(0x05, b"UniteDeviceManagement".to_vec()),
                TlvField::new(0x06, b"SystemApp".to_vec()),
                TlvField::new(0x07, data),
            ]),
        ),
    ]
}

/// Big-endian bytes of a dictionary class without leading zeros, exactly as
/// `HuaweiP2PReader.minimalBytes` encodes it.
fn minimal_be(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(3);
    bytes[start..].to_vec()
}

/// The activity record window: first record's base timestamp to the last record's end.
pub(super) fn activity_window(dataset: &SimDataset) -> (u32, u32) {
    let since = dataset
        .activity
        .records
        .first()
        .map_or(0, |record| record.base_timestamp);
    let until = dataset
        .activity
        .records
        .last()
        .map_or(since.saturating_add(1), |record| record.end());
    (since, until)
}

fn window_request(since: u32, until: u32) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x81, Vec::new()),
        TlvField::new(0x03, since.to_be_bytes()),
        TlvField::new(0x04, until.to_be_bytes()),
    ])
}

fn index_request(index: u16) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(0x02, index.to_be_bytes())]),
    )])
}

fn workout_request(number: u16, tags: &[u8]) -> Vec<u8> {
    let fields: Vec<TlvField> = tags
        .iter()
        .map(|tag| match *tag {
            0x02 => TlvField::new(0x02, number.to_be_bytes()),
            tag => TlvField::new(tag, Vec::new()),
        })
        .collect();
    Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&fields))])
}
