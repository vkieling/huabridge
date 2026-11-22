//! P2P data-dictionary frames (`34/01`). Lane C3.
//!
//! Port of `HuaweiP2PReader` (`macos/Sources/HuaweiWatchData/HuaweiP2PReader.swift`); spec:
//! `devices/huawei/packets/P2P.java`, `service/devices/huawei/p2p/HuaweiBaseP2PService.java` and
//! `service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`. The exchange is
//! documented in `docs/data/p2p.md`.
//!
//! [`P2pReader`] is the sans-IO page loop: the session layer pumps [`P2pReader::poll_send`],
//! feeds replies to [`P2pReader::on_packet`], and takes the JSON-shaped result when the reader is
//! finished. Frame and page primitives are public for callers that drive the exchange themselves.

use std::collections::{BTreeMap, VecDeque};

use serde::Serialize;
use thiserror::Error;

use crate::tlv::{Tlv, TlvField};

/// Service id of the P2P transport.
pub const SERVICE: u8 = 0x34;

/// The only P2P command id; the real command is tag `01` inside the payload.
pub const TRANSPORT_COMMAND: u8 = 0x01;

/// Tag `01` value for a ping.
pub const P2P_COMMAND_PING: u8 = 0x01;
/// Tag `01` value for a data packet.
pub const P2P_COMMAND_DATA: u8 = 0x02;
/// Tag `01` value for an acknowledgement/response.
pub const P2P_COMMAND_ACK: u8 = 0x03;
/// Tag `01` value for a version request (Gadgetbridge only on newer models).
pub const P2P_COMMAND_VERSION: u8 = 0x04;

/// Code a watch returns for a successful ping.
pub const PING_CODE_OK: i64 = 0xca;

/// Code this side returns in every acknowledgement.
pub const ACK_CODE: i64 = 0xcf;

/// Module name used as the source of data requests.
pub const MODULE: &str = "hw.unitedevice.datadictionarysync";

/// Watch package used as the destination of every request.
pub const WATCH_PACKAGE: &str = "hw.watch.health.filesync";

/// Fingerprint advertised by this side.
pub const LOCAL_FINGERPRINT: &str = "UniteDeviceManagement";

/// Fingerprint advertised by the watch.
pub const WATCH_FINGERPRINT: &str = "SystemApp";

/// Package used as the source of a ping.
pub const PING_PACKAGE: &str = "com.huawei.health";

/// Classes requested per page before giving up.
pub const MAXIMUM_PAGES: u32 = 20;

/// P2P failure.
///
/// Port of the error paths in `HuaweiP2PReader` (`HuaweiP2PReader.swift`): a packet without its
/// header is skipped by the Swift exchange, a timeout aborts the ping, and a malformed page is
/// turned into a per-class `error` entry.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum P2pError {
    /// The payload does not carry the required `01`–`04` header tags.
    #[error("P2P packet is missing its header")]
    MissingHeader,
    /// A tag has the wrong width or is not valid UTF-8 or TLV.
    #[error("malformed P2P packet: {0}")]
    Malformed(&'static str),
    /// The ping or the last page exchange did not complete before the deadline.
    #[error("the P2P exchange timed out")]
    Timeout,
}

/// One P2P frame (`P2P.P2PCommand.Request`/`Response`).
///
/// Port of `P2PPacket` (`HuaweiP2PReader.swift`); spec: `P2P.P2PCommand`
/// (`devices/huawei/packets/P2P.java`). Tag `08` is an integer when sent but may be a single
/// byte when received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P2pPacket {
    /// Tag `01`: command (1 ping, 2 data, 3 ack, 4 version).
    pub command: u8,
    /// Tag `02`: sequence number.
    pub sequence: u16,
    /// Tag `03`: source package.
    pub source: String,
    /// Tag `04`: destination package.
    pub destination: String,
    /// Tag `05`: source fingerprint (data packets only).
    pub source_fingerprint: Option<String>,
    /// Tag `06`: destination fingerprint (data packets only).
    pub destination_fingerprint: Option<String>,
    /// Tag `07`: data.
    pub data: Option<Vec<u8>>,
    /// Tag `08`: code.
    pub code: Option<i64>,
}

impl P2pPacket {
    /// Parses one `34/01` payload.
    ///
    /// # Errors
    ///
    /// [`P2pError::MissingHeader`] when tags `01`–`04` are not all present, and
    /// [`P2pError::Malformed`] when a value has the wrong type.
    pub fn parse(payload: &[u8]) -> Result<Self, P2pError> {
        let tlv = Tlv::parse(payload).map_err(|_| P2pError::Malformed("payload is not TLV"))?;
        let command = tlv
            .first(0x01)
            .and_then(parse_int)
            .ok_or(P2pError::MissingHeader)?;
        let sequence = tlv
            .first(0x02)
            .and_then(parse_int)
            .ok_or(P2pError::MissingHeader)?;
        let source = tlv
            .first(0x03)
            .and_then(parse_string)
            .ok_or(P2pError::MissingHeader)?;
        let destination = tlv
            .first(0x04)
            .and_then(parse_string)
            .ok_or(P2pError::MissingHeader)?;
        Ok(Self {
            command: command as u8,
            sequence: sequence as u16,
            source,
            destination,
            source_fingerprint: tlv.first(0x05).and_then(parse_string),
            destination_fingerprint: tlv.first(0x06).and_then(parse_string),
            data: tlv.first(0x07).map(<[u8]>::to_vec),
            code: tlv.first(0x08).and_then(parse_int).map(|code| code as i64),
        })
    }

    /// Encodes the frame into a `34/01` payload.
    ///
    /// Port of the field list in `HuaweiP2PReader.exchange` (`HuaweiP2PReader.swift`); spec:
    /// `P2P.P2PCommand.Request` (`devices/huawei/packets/P2P.java`). Like Swift, an empty data
    /// value is not emitted and the code is always four bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut fields = vec![
            TlvField::new(0x01, vec![self.command]),
            TlvField::new(0x02, big_endian(u64::from(self.sequence), 2)),
            TlvField::new(0x03, self.source.as_bytes().to_vec()),
            TlvField::new(0x04, self.destination.as_bytes().to_vec()),
        ];
        if let Some(fingerprint) = &self.source_fingerprint {
            fields.push(TlvField::new(0x05, fingerprint.as_bytes().to_vec()));
        }
        if let Some(fingerprint) = &self.destination_fingerprint {
            fields.push(TlvField::new(0x06, fingerprint.as_bytes().to_vec()));
        }
        if let Some(data) = &self.data
            && !data.is_empty()
        {
            fields.push(TlvField::new(0x07, data.clone()));
        }
        if let Some(code) = self.code {
            fields.push(TlvField::new(0x08, big_endian(code as u64, 4)));
        }
        Tlv::encode(&fields)
    }
}

/// Builds the ping (`cmd 1`) that gates the dictionary.
///
/// Port of `HuaweiP2PReader.exchange(command: 0x01, …)` (`HuaweiP2PReader.swift`); spec:
/// `HuaweiBaseP2PService.sendPing` (`service/devices/huawei/p2p/HuaweiBaseP2PService.java`).
#[must_use]
pub fn ping_request(sequence: u16) -> P2pPacket {
    P2pPacket {
        command: P2P_COMMAND_PING,
        sequence,
        source: PING_PACKAGE.to_owned(),
        destination: WATCH_PACKAGE.to_owned(),
        source_fingerprint: None,
        destination_fingerprint: None,
        data: None,
        code: None,
    }
}

/// Builds the `cmd 2` data request for one dictionary class page.
///
/// Port of `HuaweiP2PReader.sync`'s `inner` fields (`HuaweiP2PReader.swift`); spec:
/// `HuaweiP2PDataDictionarySyncService.sendSyncRequest`
/// (`service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`).
///
/// The data body is `01` followed by TLV `{01 = 1, 02 = class (minimal bytes), 05 = start,
/// 06 = now, 0d = 1}`.
#[must_use]
pub fn dictionary_request(
    sequence: u16,
    class: DictionaryClass,
    start_milliseconds: i64,
    now_milliseconds: i64,
) -> P2pPacket {
    let inner = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_bytes(class.id())),
        TlvField::new(0x05, big_endian(start_milliseconds as u64, 8)),
        TlvField::new(0x06, big_endian(now_milliseconds as u64, 8)),
        TlvField::new(0x0d, vec![0x01]),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&inner);
    P2pPacket {
        command: P2P_COMMAND_DATA,
        sequence,
        source: MODULE.to_owned(),
        destination: WATCH_PACKAGE.to_owned(),
        source_fingerprint: Some(LOCAL_FINGERPRINT.to_owned()),
        destination_fingerprint: Some(WATCH_FINGERPRINT.to_owned()),
        data: Some(data),
        code: None,
    }
}

/// Builds the `cmd 3` acknowledgement for a received packet.
///
/// Port of `HuaweiP2PReader.acknowledge` (`HuaweiP2PReader.swift`); spec:
/// `HuaweiBaseP2PService.handlePacket` (`service/devices/huawei/p2p/HuaweiBaseP2PService.java`).
/// Source and destination are swapped and the code is [`ACK_CODE`].
#[must_use]
pub fn acknowledge(sequence: u16, received: &P2pPacket) -> P2pPacket {
    P2pPacket {
        command: P2P_COMMAND_ACK,
        sequence,
        source: received.destination.clone(),
        destination: received.source.clone(),
        source_fingerprint: None,
        destination_fingerprint: None,
        data: None,
        code: Some(ACK_CODE),
    }
}

/// Dictionary classes the CLI reads.
///
/// Port of `HuaweiP2PReader.classes` (`HuaweiP2PReader.swift`); gates and value names are from
/// `docs/data/p2p.md` and the `HuaweiDictionarySync*` handlers in
/// `service/devices/huawei/p2p/dictionarysync/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictionaryClass {
    /// Skin temperature, class `400012`, gate 29.
    SkinTemperature,
    /// HRV (RMSSD), class `500044`, gate 235.
    Hrv,
    /// Emotion, class `500031`, gate 206.
    Emotion,
    /// Sleep apnea, class `500002`, gate 107.
    SleepApnea,
}

impl DictionaryClass {
    /// Every class in the order the Swift reader requests them.
    pub const ALL: [Self; 4] = [
        Self::SkinTemperature,
        Self::Hrv,
        Self::Emotion,
        Self::SleepApnea,
    ];

    /// The wire class id.
    #[must_use]
    pub fn id(self) -> u32 {
        match self {
            Self::SkinTemperature => 400_012,
            Self::Hrv => 500_044,
            Self::Emotion => 500_031,
            Self::SleepApnea => 500_002,
        }
    }

    /// The JSON key used by the Swift reader.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::SkinTemperature => "skinTemperature",
            Self::Hrv => "hrv",
            Self::Emotion => "emotion",
            Self::SleepApnea => "sleepApnea",
        }
    }

    /// Expanded-capability bit that gates this class.
    #[must_use]
    pub fn expanded_capability(self) -> u16 {
        match self {
            Self::SkinTemperature => 29,
            Self::Hrv => 235,
            Self::Emotion => 206,
            Self::SleepApnea => 107,
        }
    }

    /// True when the expanded-capability list contains this class's gate.
    #[must_use]
    pub fn is_supported(self, expanded_capabilities: &[u16]) -> bool {
        expanded_capabilities.contains(&self.expanded_capability())
    }

    /// Human name for one value id, or `None` for an id the CLI does not know.
    #[must_use]
    pub fn value_name(self, value_id: u32) -> Option<&'static str> {
        let name = match (self, value_id) {
            (Self::SkinTemperature, 400_012_430) => "temperatureCelsius",
            (Self::Hrv, 500_044_831) => "rmssdMilliseconds",
            (Self::Emotion, 500_031_195) => "status",
            (Self::Emotion, 500_031_347) => "valence",
            (Self::Emotion, 500_031_160) => "originStatus",
            (Self::Emotion, 500_031_842) => "arousal",
            (Self::SleepApnea, 500_002_847) => "level",
            _ => return None,
        };
        Some(name)
    }
}

/// One decoded value inside a dictionary record.
#[derive(Debug, Clone, PartialEq)]
pub struct DictionaryValue {
    /// Tag `09`: value id.
    pub id: u32,
    /// Tag `0a`: double value, when the box carries one.
    pub number: Option<f64>,
    /// Tag `0b`: string value, when the box carries one.
    pub text: Option<String>,
}

/// One decoded dictionary record (`84`).
#[derive(Debug, Clone, PartialEq)]
pub struct DictionaryRecord {
    /// Tag `05`: start timestamp in milliseconds.
    pub start: i64,
    /// Tag `06`: end timestamp in milliseconds, when non-zero.
    pub end: Option<i64>,
    /// Tag `0c`: modification timestamp in milliseconds, when non-zero.
    pub modify: Option<i64>,
    /// Every decodable value inside the record.
    pub values: Vec<DictionaryValue>,
}

/// One parsed `cmd 2`/`cmd 3` data body.
///
/// Port of the `sync` body branch of `HuaweiP2PReader` (`HuaweiP2PReader.swift`); spec:
/// `HuaweiP2PDataDictionarySyncService.handleData`
/// (`service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`).
#[derive(Debug, Clone, PartialEq)]
pub enum DictionaryPage {
    /// One or more records; the last timestamp drives the next page's start.
    Records {
        /// Decoded records in wire order.
        records: Vec<DictionaryRecord>,
        /// Largest `max(end, modify)` seen, zero when a record lacks both.
        last_timestamp: i64,
    },
    /// A valid body with no records: the class is done for this window.
    Empty,
    /// The body does not start with the type marker `01`.
    UnsupportedPayload,
    /// Tag `01` is an operation other than `1`.
    UnsupportedOperation(i64),
}

/// Parses a dictionary data body (`01` + TLV).
///
/// # Errors
///
/// [`P2pError::Malformed`] when the body after the marker is not valid TLV.
pub fn parse_dictionary_page(body: &[u8]) -> Result<DictionaryPage, P2pError> {
    let Some((&marker, tlv_bytes)) = body.split_first() else {
        return Ok(DictionaryPage::UnsupportedPayload);
    };
    if marker != 0x01 {
        return Ok(DictionaryPage::UnsupportedPayload);
    }
    let tlv = Tlv::parse(tlv_bytes).map_err(|_| P2pError::Malformed("data body is not TLV"))?;
    if let Some(operation) = tlv.first(0x01).and_then(parse_int)
        && operation != 1
    {
        return Ok(DictionaryPage::UnsupportedOperation(operation as i64));
    }
    let mut records = Vec::new();
    let mut last_timestamp = 0_i64;
    for block in tlv.all(0x83) {
        let Ok(block_tlv) = Tlv::parse(block) else {
            continue;
        };
        for record in block_tlv.all(0x84) {
            let Ok(record_tlv) = Tlv::parse(record) else {
                continue;
            };
            let Some(start) = record_tlv.first(0x05).and_then(parse_int) else {
                continue;
            };
            let end = record_tlv.first(0x06).and_then(parse_int);
            let modify = record_tlv.first(0x0c).and_then(parse_int);
            let mut values = Vec::new();
            for container in record_tlv.all(0x87) {
                let Ok(container_tlv) = Tlv::parse(container) else {
                    continue;
                };
                for value_box in container_tlv.all(0x88) {
                    let Ok(box_tlv) = Tlv::parse(value_box) else {
                        continue;
                    };
                    let Some(id) = box_tlv.first(0x09).and_then(parse_int) else {
                        continue;
                    };
                    let number = box_tlv.first(0x0a).and_then(parse_double);
                    let text = if number.is_none() {
                        box_tlv.first(0x0b).and_then(parse_string)
                    } else {
                        None
                    };
                    values.push(DictionaryValue {
                        id: id as u32,
                        number,
                        text,
                    });
                }
            }
            let end = end.map(|value| value as i64);
            let modify = modify.map(|value| value as i64);
            last_timestamp = last_timestamp.max(end.unwrap_or(0).max(modify.unwrap_or(0)));
            records.push(DictionaryRecord {
                start: start as i64,
                end,
                modify,
                values,
            });
        }
    }
    if records.is_empty() {
        Ok(DictionaryPage::Empty)
    } else {
        Ok(DictionaryPage::Records {
            records,
            last_timestamp,
        })
    }
}

/// JSON-shaped class result.
///
/// The variants mirror the Swift dictionaries: `Skipped`, a normal read, and the error branch
/// that keeps the values collected so far.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ClassOutput {
    /// The capability gate is not set.
    Skipped {
        /// Reason shown to the user.
        skipped: String,
    },
    /// A normal read (possibly empty).
    Read {
        /// Dictionary class id.
        class: u32,
        /// Pages requested, absent for the unacknowledged case.
        #[serde(skip_serializing_if = "Option::is_none")]
        pages: Option<u32>,
        /// True for the acknowledgement-without-data case.
        #[serde(skip_serializing_if = "Option::is_none")]
        empty: Option<bool>,
        /// Explanation for an unacknowledged class.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// Number of records in `values`.
        value_count: usize,
        /// Decoded records.
        values: Vec<RecordOutput>,
    },
    /// The response could not be interpreted; earlier values are kept.
    Error {
        /// Swift error description.
        error: String,
        /// Decoded records collected before the failure.
        values: Vec<RecordOutput>,
    },
}

impl ClassOutput {
    /// Builds the skipped entry with the Swift wording.
    #[must_use]
    fn skipped(class: DictionaryClass) -> Self {
        Self::Skipped {
            skipped: format!(
                "expanded capability {} is not set",
                class.expanded_capability()
            ),
        }
    }
}

/// JSON-shaped record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordOutput {
    /// Start timestamp in milliseconds.
    pub start: i64,
    /// Start as an ISO-8601 UTC string.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End timestamp in milliseconds, when the watch sent one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    /// End as an ISO-8601 UTC string, when there is an end.
    #[serde(rename = "endISO", skip_serializing_if = "Option::is_none")]
    pub end_iso: Option<String>,
    /// Modification timestamp in milliseconds, when the watch sent one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modify: Option<i64>,
    /// Values inside the record.
    pub values: Vec<ValueOutput>,
}

/// JSON-shaped value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValueOutput {
    /// Value id.
    pub id: u32,
    /// Human name, or `unknown(<id>)`.
    pub name: String,
    /// Double value, when the box carried tag `0a`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// String value, when the box carried tag `0b`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub string: Option<String>,
}

/// JSON-shaped result of a P2P read.
///
/// Keys match `HuaweiP2PReader.read`'s dictionary (`HuaweiP2PReader.swift`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pOutput {
    /// True when the ping returned `0xca`.
    pub available: bool,
    /// Explanation when the dictionary is unavailable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Ping code as `0x..`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ping_code: Option<String>,
    /// Per-class results, present only when the dictionary is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<BTreeMap<String, ClassOutput>>,
}

/// What the reader is waiting for, including the sequence of the outstanding request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaiting {
    Ping(u16),
    Page(u16),
}

/// The class currently being paged.
#[derive(Debug, Clone)]
struct CurrentClass {
    class: DictionaryClass,
    start_milliseconds: i64,
    pages: u32,
    values: Vec<DictionaryRecord>,
}

/// Sans-IO page loop for the P2P data dictionary.
///
/// Port of `HuaweiP2PReader.read` (`HuaweiP2PReader.swift`); the wire specification is
/// `docs/data/p2p.md` and `HuaweiP2PDataDictionarySyncService`
/// (`service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`).
///
/// Drive it with [`poll_send`](Self::poll_send) (send each payload as `34/01`), feed every
/// matching reply to [`on_packet`](Self::on_packet), and call [`output`](Self::output) when
/// [`is_finished`](Self::is_finished) is true.
///
/// Fit 4 quirk 6: the watch answers a dictionary request with `cmd 3` code `0xcf` and sends
/// `cmd 2` data only when it has some. A `cmd 3` without data is reported as `empty`, exactly as
/// the Swift reader does. As `fixtures/data/p2p.json` records for Swift, an unacknowledged class
/// also drops the values collected on earlier pages; that is a candidate behaviour fix for later
/// rather than changed here.
#[derive(Debug, Clone)]
pub struct P2pReader {
    sequence: u16,
    since_milliseconds: i64,
    now_milliseconds: i64,
    outbox: VecDeque<Vec<u8>>,
    awaiting: Option<Awaiting>,
    pending: VecDeque<DictionaryClass>,
    skipped: Vec<(String, ClassOutput)>,
    results: BTreeMap<String, ClassOutput>,
    current: Option<CurrentClass>,
    ping_code: Option<u8>,
    available: Option<bool>,
    finished: bool,
}

impl P2pReader {
    /// Starts a read for the given window and expanded-capability set.
    ///
    /// Classes whose gate is absent are reported as `skipped` without a request; the ping is
    /// queued immediately.
    #[must_use]
    pub fn new(
        since_milliseconds: i64,
        now_milliseconds: i64,
        expanded_capabilities: &[u16],
    ) -> Self {
        let mut pending = VecDeque::new();
        let mut skipped = Vec::new();
        for class in DictionaryClass::ALL {
            if class.is_supported(expanded_capabilities) {
                pending.push_back(class);
            } else {
                skipped.push((class.name().to_owned(), ClassOutput::skipped(class)));
            }
        }
        let mut outbox = VecDeque::new();
        outbox.push_back(ping_request(1).encode());
        Self {
            sequence: 2,
            since_milliseconds,
            now_milliseconds,
            outbox,
            awaiting: Some(Awaiting::Ping(1)),
            pending,
            skipped,
            results: BTreeMap::new(),
            current: None,
            ping_code: None,
            available: None,
            finished: false,
        }
    }

    /// Returns the next `34/01` payload to send, if any.
    pub fn poll_send(&mut self) -> Option<Vec<u8>> {
        self.outbox.pop_front()
    }

    /// Feeds one `34/01` payload from the watch.
    ///
    /// Packets that do not match the outstanding request are ignored or acknowledged, exactly as
    /// in the Swift exchange. Malformed packets are skipped; a `cmd 1`/`cmd 2` push from the
    /// watch is acknowledged. A missing reply is reported with [`on_timeout`](Self::on_timeout).
    pub fn on_packet(&mut self, payload: &[u8]) {
        let Ok(packet) = P2pPacket::parse(payload) else {
            return;
        };
        match self.awaiting {
            Some(Awaiting::Ping(sequence)) if packet.sequence == sequence => {
                self.handle_ping(&packet);
            }
            Some(Awaiting::Page(sequence)) if packet.sequence == sequence => {
                self.handle_page(&packet);
            }
            _ => {
                if packet.command == P2P_COMMAND_PING || packet.command == P2P_COMMAND_DATA {
                    let sequence = self.next_sequence();
                    self.outbox
                        .push_back(acknowledge(sequence, &packet).encode());
                }
            }
        }
    }

    /// Reports that no matching packet arrived before the deadline.
    ///
    /// A missed ping aborts the read with [`P2pError::Timeout`] (Swift propagates the timeout); a
    /// missed page marks the current class as unacknowledged, which is the same result as the
    /// watch acknowledging without data.
    ///
    /// # Errors
    ///
    /// [`P2pError::Timeout`] when the ping did not complete.
    pub fn on_timeout(&mut self) -> Result<(), P2pError> {
        match self.awaiting {
            Some(Awaiting::Ping(_)) => {
                self.awaiting = None;
                self.finished = true;
                Err(P2pError::Timeout)
            }
            Some(Awaiting::Page(_)) => {
                self.awaiting = None;
                self.finish_class_unacknowledged();
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// True when no more sends are queued and no class is outstanding.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.finished && self.outbox.is_empty()
    }

    /// The result collected so far, in the Swift JSON shape.
    #[must_use]
    pub fn output(&self) -> P2pOutput {
        let available = self.available.unwrap_or(false);
        P2pOutput {
            available,
            note: if available {
                None
            } else {
                Some("the watch did not answer the P2P ping with 0xca".to_owned())
            },
            ping_code: self
                .ping_code
                .map(|code| format!("0x{code:02x}"))
                .or(Some("0x00".to_owned())),
            classes: if available {
                let mut classes: BTreeMap<String, ClassOutput> =
                    self.skipped.iter().cloned().collect();
                classes.extend(self.results.clone());
                Some(classes)
            } else {
                None
            },
        }
    }

    fn next_sequence(&mut self) -> u16 {
        let sequence = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        sequence
    }

    fn handle_ping(&mut self, packet: &P2pPacket) {
        if packet.command == P2P_COMMAND_PING {
            // A watch-initiated ping must be acknowledged; it does not answer our request.
            let sequence = self.next_sequence();
            self.outbox
                .push_back(acknowledge(sequence, packet).encode());
            return;
        }
        self.awaiting = None;
        let code = packet.code.unwrap_or(0);
        self.ping_code = Some((code & 0xff) as u8);
        if code & 0xff == PING_CODE_OK {
            self.available = Some(true);
            self.start_next_class();
        } else {
            self.available = Some(false);
            self.finished = true;
        }
    }

    fn handle_page(&mut self, packet: &P2pPacket) {
        match packet.command {
            P2P_COMMAND_DATA => {
                if let Some(data) = &packet.data {
                    let sequence = self.next_sequence();
                    self.outbox
                        .push_back(acknowledge(sequence, packet).encode());
                    self.awaiting = None;
                    self.handle_page_data(data);
                } else {
                    self.acknowledge_unmatched(packet);
                }
            }
            P2P_COMMAND_ACK => {
                if let Some(data) = &packet.data {
                    self.awaiting = None;
                    self.handle_page_data(data);
                } else {
                    self.awaiting = None;
                    self.finish_class_unacknowledged();
                }
            }
            P2P_COMMAND_PING => self.acknowledge_unmatched(packet),
            _ => {}
        }
    }

    fn acknowledge_unmatched(&mut self, packet: &P2pPacket) {
        let sequence = self.next_sequence();
        self.outbox
            .push_back(acknowledge(sequence, packet).encode());
    }

    fn handle_page_data(&mut self, data: &[u8]) {
        if self.current.is_none() {
            return;
        }
        match parse_dictionary_page(data) {
            Ok(DictionaryPage::Records {
                records,
                last_timestamp,
            }) => {
                let Some(current) = self.current.as_mut() else {
                    return;
                };
                current.values.extend(records);
                let pages = current.pages;
                if pages >= MAXIMUM_PAGES {
                    self.finish_class_read();
                } else {
                    current.start_milliseconds = last_timestamp.saturating_add(1_000);
                    self.enqueue_page();
                }
            }
            Ok(DictionaryPage::Empty) => self.finish_class_read(),
            Ok(DictionaryPage::UnsupportedPayload) => {
                self.finish_class_error("unsupported P2P payload");
            }
            Ok(DictionaryPage::UnsupportedOperation(operation)) => {
                self.finish_class_error(&format!("unsupported P2P operation {operation}"));
            }
            Err(_) => self.finish_class_error("malformed P2P response"),
        }
    }

    fn start_next_class(&mut self) {
        let Some(class) = self.pending.pop_front() else {
            self.current = None;
            self.finished = true;
            return;
        };
        self.current = Some(CurrentClass {
            class,
            start_milliseconds: self.since_milliseconds,
            pages: 0,
            values: Vec::new(),
        });
        self.enqueue_page();
    }

    fn enqueue_page(&mut self) {
        let Some((class, start)) = self.current.as_mut().map(|current| {
            current.pages += 1;
            (current.class, current.start_milliseconds)
        }) else {
            return;
        };
        let sequence = self.next_sequence();
        let payload = dictionary_request(sequence, class, start, self.now_milliseconds).encode();
        self.awaiting = Some(Awaiting::Page(sequence));
        self.outbox.push_back(payload);
    }

    fn finish_class_read(&mut self) {
        let Some(current) = self.current.take() else {
            return;
        };
        let values: Vec<RecordOutput> = current
            .values
            .iter()
            .map(|record| record_output(current.class, record))
            .collect();
        self.results.insert(
            current.class.name().to_owned(),
            ClassOutput::Read {
                class: current.class.id(),
                pages: Some(current.pages),
                empty: None,
                note: None,
                value_count: values.len(),
                values,
            },
        );
        self.start_next_class();
    }

    fn finish_class_unacknowledged(&mut self) {
        let Some(current) = self.current.take() else {
            return;
        };
        self.results.insert(
            current.class.name().to_owned(),
            ClassOutput::Read {
                class: current.class.id(),
                pages: None,
                empty: Some(true),
                note: Some("the watch did not acknowledge this class".to_owned()),
                value_count: 0,
                values: Vec::new(),
            },
        );
        self.start_next_class();
    }

    fn finish_class_error(&mut self, message: &str) {
        let Some(current) = self.current.take() else {
            return;
        };
        let values: Vec<RecordOutput> = current
            .values
            .iter()
            .map(|record| record_output(current.class, record))
            .collect();
        self.results.insert(
            current.class.name().to_owned(),
            ClassOutput::Error {
                error: message.to_owned(),
                values,
            },
        );
        self.start_next_class();
    }
}

fn record_output(class: DictionaryClass, record: &DictionaryRecord) -> RecordOutput {
    RecordOutput {
        start: record.start,
        start_iso: iso_from_milliseconds(record.start),
        end: record.end,
        end_iso: record.end.map(iso_from_milliseconds),
        modify: record.modify,
        values: record
            .values
            .iter()
            .map(|value| ValueOutput {
                id: value.id,
                name: class
                    .value_name(value.id)
                    .map_or_else(|| format!("unknown({})", value.id), str::to_owned),
                value: value.number,
                string: value.text.clone(),
            })
            .collect(),
    }
}

/// Formats a millisecond timestamp the way `HuaweiDataEncoding.iso` does (whole seconds, `Z`).
fn iso_from_milliseconds(value: i64) -> String {
    chrono::DateTime::from_timestamp(value / 1_000, 0).map_or_else(String::new, |time| {
        time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    })
}

/// Reads an unsigned big-endian integer of one to eight bytes, like `HuaweiDataEncoding.int`.
fn parse_int(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0_u64, |value, &byte| (value << 8) | u64::from(byte)),
    )
}

/// Reads a big-endian IEEE-754 double, like `HuaweiDataEncoding.double`.
fn parse_double(bytes: &[u8]) -> Option<f64> {
    let array: [u8; 8] = bytes.try_into().ok()?;
    Some(f64::from_bits(u64::from_be_bytes(array)))
}

/// Reads a UTF-8 string, returning `None` when the bytes are not valid UTF-8.
fn parse_string(bytes: &[u8]) -> Option<String> {
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// Minimal big-endian byte width for a class id (`HuaweiP2PReader.minimalBytes`).
fn minimal_bytes(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|&byte| byte != 0);
    match first {
        Some(index) => bytes[index..].to_vec(),
        None => vec![0],
    }
}

/// Encodes an unsigned value into `width` big-endian bytes, keeping the low `width` bytes.
fn big_endian(value: u64, width: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    if width >= bytes.len() {
        return bytes.to_vec();
    }
    bytes[bytes.len() - width..].to_vec()
}
