//! Shared test-only helpers for the file, P2P and other-area responders.
//!
//! Two kinds of helper live here:
//!
//! - the drivers that speak the *client* side of `2C`/`0A` and the P2P dictionary, ported from
//!   `HuaweiFileDownloader.swift`, `HuaweiFileReader.swift` and `HuaweiP2PReader.swift` so the
//!   responder tests can drive the simulator exactly like the CLI does (and so the fixture
//!   scripts can be replayed against the same drivers);
//! - small TLV/JSON helpers.
//!
//! None of these decoders is imported by the simulator itself; they are written from
//! `docs/data/*.md` and the Swift sources, never from the simulator's encoders.

#![allow(dead_code)]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use rand::SeedableRng;
use serde_json::Value;

pub use huabridge_sim::dataset::SimDataset;
pub use huabridge_sim::{Responder, Scenario, SimContext};

/// Fixed wall clock used by every suite: 2023-11-14T22:13:20Z.
pub const NOW_EPOCH: i64 = 1_700_000_000;

/// The `now` every test passes to [`SimDataset::generate`].
#[must_use]
pub fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(NOW_EPOCH, 0).expect("valid fixed clock")
}

/// Generates the shared dataset for `seed`.
#[must_use]
pub fn dataset(seed: u64) -> std::sync::Arc<SimDataset> {
    std::sync::Arc::new(SimDataset::generate(seed, now()))
}

/// A simulator context with a fresh deterministic RNG.
#[must_use]
pub fn context(encrypted: bool) -> SimContext {
    SimContext {
        now: now(),
        encrypted,
        rng: rand_chacha::ChaCha20Rng::from_seed([7_u8; 32]),
        commands_served: 0,
        scenario: Scenario::Default,
        model: huabridge_sim::SimModel::WatchFit4,
    }
}

/// Builds a request message.
#[must_use]
pub fn request(service: u8, command: u8, payload: impl Into<Vec<u8>>) -> Message {
    Message::new(service, command, payload)
}

/// Runs one responder and returns its replies.
pub fn handle<R: Responder>(
    responder: &mut R,
    request: &Message,
    context: &mut SimContext,
) -> Vec<Message> {
    responder.handle(request, context).unwrap_or_else(|| {
        panic!(
            "{:02x}/{:02x} is not handled",
            request.service, request.command
        )
    })
}

/// Runs one responder and returns its single reply.
pub fn handle_single<R: Responder>(
    responder: &mut R,
    request: &Message,
    context: &mut SimContext,
) -> Message {
    let mut replies = handle(responder, request, context);
    assert_eq!(replies.len(), 1, "expected exactly one reply");
    replies.remove(0)
}

/// Parses a reply payload as TLV.
#[must_use]
pub fn tlv(payload: &[u8]) -> Tlv {
    Tlv::parse(payload).expect("payload is TLV")
}

/// Parses TLV and returns the payload fields as `(tag, value)` pairs.
#[must_use]
pub fn fields(payload: &[u8]) -> Vec<(u8, Vec<u8>)> {
    tlv(payload)
        .fields()
        .iter()
        .map(|field| (field.tag, field.value.clone()))
        .collect()
}

/// Reads an unsigned big-endian integer of one to four bytes.
#[must_use]
pub fn int(bytes: &[u8]) -> u32 {
    assert!(!bytes.is_empty() && bytes.len() <= 4, "integer width");
    bytes
        .iter()
        .fold(0_u32, |value, &byte| (value << 8) | u32::from(byte))
}

/// Reads an unsigned big-endian 64-bit integer.
#[must_use]
pub fn int64(bytes: &[u8]) -> u64 {
    assert!(!bytes.is_empty() && bytes.len() <= 8, "integer width");
    bytes
        .iter()
        .fold(0_u64, |value, &byte| (value << 8) | u64::from(byte))
}

/// Two-byte big-endian encoding.
#[must_use]
pub fn be16(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

/// Four-byte big-endian encoding.
#[must_use]
pub fn be32(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

/// Eight-byte big-endian encoding.
#[must_use]
pub fn be64(value: u64) -> [u8; 8] {
    value.to_be_bytes()
}

/// Reads a UTF-8 string value.
#[must_use]
pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("UTF-8 value")
}

/// Reads the `0x7F` result code, when the reply carries one.
#[must_use]
pub fn result_code(message: &Message) -> Option<u32> {
    tlv(&message.payload).first(0x7f).map(int)
}

/// One message a test peer answers with.
pub trait Peer {
    /// Answers one request the way the watch would.
    fn answer(&mut self, request: &Message) -> Vec<Message>;
}

/// Adapts a [`Responder`] to [`Peer`] with its own context.
pub struct ResponderPeer<'a, R: Responder> {
    /// The responder under test.
    pub responder: &'a mut R,
    /// Context passed to every request.
    pub context: SimContext,
}

impl<R: Responder> ResponderPeer<'_, R> {
    /// Wraps a responder.
    pub fn new(responder: &mut R, encrypted: bool) -> ResponderPeer<'_, R> {
        ResponderPeer {
            responder,
            context: context(encrypted),
        }
    }
}

impl<R: Responder> Peer for ResponderPeer<'_, R> {
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        self.responder
            .handle(request, &mut self.context)
            .unwrap_or_else(|| {
                panic!(
                    "{:02x}/{:02x} is not handled",
                    request.service, request.command
                )
            })
    }
}

/// Adapts a closure to [`Peer`].
pub struct FnPeer<F>(pub F);

impl<F: FnMut(&Message) -> Vec<Message>> Peer for FnPeer<F> {
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        (self.0)(request)
    }
}

/// Result of one new-sync (`0x2C`) download.
#[derive(Debug, Default)]
pub struct NewSyncDownload {
    /// Bytes the pushes delivered.
    pub data: Vec<u8>,
    /// Every `2C/04` request body, as `(tag, value)` pairs.
    pub block_requests: Vec<Vec<(u8, Vec<u8>)>>,
    /// Number of `2C/05` pushes that carried data.
    pub pushes: usize,
    /// Payload bytes of each `2C/05` push, in order.
    pub push_sizes: Vec<usize>,
    /// Whether the driver sent the final `2C/06`.
    pub completed: bool,
}

/// Port of `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`).
///
/// Init `2C/01` → info `2C/03` → repeated `2C/04` block requests answered by `2C/05` pushes →
/// `2C/06`. The dictionary id is repeated in every block request only for `sequence_data`, as the
/// Swift client does.
pub fn download_new_sync(
    peer: &mut dyn Peer,
    name: &str,
    file_type: u8,
    since: u32,
    until: u32,
    dict_id: Option<u32>,
) -> Result<NewSyncDownload, String> {
    let mut init_fields = vec![
        (0x01_u8, name.as_bytes().to_vec()),
        (0x02, vec![file_type]),
        (0x05, be32(since).to_vec()),
        (0x06, be32(until).to_vec()),
    ];
    if let Some(dict_id) = dict_id {
        init_fields.push((0x0c, be32(dict_id).to_vec()));
    }
    let init = reply(peer, 0x2c, 0x01, &init_fields)?;
    let init_tlv = tlv(&init.payload);
    let file_id = init_tlv
        .first(0x03)
        .map(int)
        .and_then(|value| u8::try_from(value).ok())
        .ok_or_else(|| "2C/01 response has no file id".to_owned())?;
    let size = init_tlv
        .first(0x04)
        .map(int)
        .ok_or_else(|| "2C/01 response has no file size".to_owned())?;
    if size == 0 {
        return Err("The watch reported an empty file.".to_owned());
    }

    let info = reply(
        peer,
        0x2c,
        0x03,
        &[
            (0x01, vec![file_id]),
            (0x02, Vec::new()),
            (0x03, Vec::new()),
            (0x04, Vec::new()),
            (0x05, Vec::new()),
        ],
    )?;
    let info_tlv = tlv(&info.payload);
    let timeout = info_tlv.first(0x02).map(int).unwrap_or(5).max(3);
    let max_block = info_tlv.first(0x04).map(int).unwrap_or(4096);
    if max_block == 0 {
        return Err("2C/03 reported a zero block size".to_owned());
    }
    let _ = timeout;

    let mut result = NewSyncDownload::default();
    let mut blocks = 0_u32;
    while (result.data.len() as u32) < size {
        blocks += 1;
        if blocks > 10_000 {
            return Err(format!(
                "The file transfer stopped early ({} of {size} bytes).",
                result.data.len()
            ));
        }
        let want = max_block.min(size - result.data.len() as u32);
        let mut block_fields = vec![
            (0x01_u8, vec![file_id]),
            (0x02, be32(result.data.len() as u32).to_vec()),
            (0x03, be32(want).to_vec()),
        ];
        if let Some(dict_id) = dict_id {
            block_fields.push((0x04, be32(dict_id).to_vec()));
        }
        result.block_requests.push(block_fields.clone());

        let messages = peer.answer(&request(0x2c, 0x04, Tlv::encode(&to_fields(&block_fields))));
        let mut block_bytes = 0_u32;
        for message in messages {
            if message.service != 0x2c || message.command != 0x05 || message.payload.len() < 6 {
                continue;
            }
            let pushed_id = message.payload[0];
            if pushed_id != file_id {
                return Err("The watch sent data for a different file id.".to_owned());
            }
            let chunk = &message.payload[6..];
            let allowed = (chunk.len() as u32).min(want - block_bytes) as usize;
            result.data.extend_from_slice(&chunk[..allowed]);
            block_bytes += allowed as u32;
            result.pushes += 1;
            result.push_sizes.push(chunk.len());
        }
        if block_bytes == 0 {
            break;
        }
    }

    if result.data.len() as u32 != size {
        return Err(format!(
            "The file transfer stopped early ({} of {size} bytes).",
            result.data.len()
        ));
    }
    peer.answer(&request(
        0x2c,
        0x06,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, vec![0x01]),
        ]),
    ));
    result.completed = true;
    Ok(result)
}

/// Result of one old-sync (`0x0A`) download.
#[derive(Debug, Default)]
pub struct OldSyncDownload {
    /// Files the watch offered, with the bytes the client could collect.
    pub files: Vec<(String, Vec<u8>)>,
    /// Every `0A/04` request as `(name, offset, size)`.
    pub block_requests: Vec<(String, u32, u32)>,
    /// Packet numbers seen in `0A/05` pushes, in order.
    pub packet_numbers: Vec<u8>,
    /// Block size the watch reported in `0A/02`.
    pub block_size: u32,
}

/// Port of `HuaweiFileDownloader.downloadLegacy` (`HuaweiFileDownloader.swift`).
///
/// Init `0A/01` → params `0A/02` → per file info `0A/03` → blocks `0A/04` answered by `0A/05`
/// pushes → `0A/06`. Packet numbers are accepted as-is on the first push of a file and must then
/// follow consecutively across blocks, exactly like the Swift reader; a watch that restarts them
/// per block therefore fails with a mismatch on a later block.
pub fn download_old_sync(
    peer: &mut dyn Peer,
    kind: u8,
    since: u32,
    until: u32,
) -> Result<OldSyncDownload, String> {
    let init = match kind {
        0x01 => reply(
            peer,
            0x0a,
            0x01,
            &[
                (0x02, vec![0x01]),
                (
                    0x83,
                    Tlv::encode(&[
                        TlvField::new(0x04, be32(since)),
                        TlvField::new(0x05, be32(until)),
                    ]),
                ),
            ],
        )?,
        0x04 => reply(
            peer,
            0x0a,
            0x01,
            &[
                (0x02, vec![0x04]),
                (
                    0x8f,
                    Tlv::encode(&[
                        TlvField::new(0x10, be32(since)),
                        TlvField::new(0x11, be32(until)),
                    ]),
                ),
            ],
        )?,
        other => return Err(format!("unsupported legacy file kind {other}")),
    };
    let init_tlv = tlv(&init.payload);
    let names: Vec<String> = init_tlv
        .first(0x01)
        .map(text)
        .unwrap_or_default()
        .split(';')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return Ok(OldSyncDownload::default());
    }

    let params = reply(peer, 0x0a, 0x02, &[(0x06, vec![kind])])?;
    let params_tlv = tlv(&params.payload);
    let max_block = params_tlv.first(0x04).map(int).unwrap_or(4096);
    let timeout = params_tlv.first(0x05).map(int).unwrap_or(5).max(3);
    let _ = timeout;

    let mut result = OldSyncDownload {
        block_size: max_block,
        ..OldSyncDownload::default()
    };
    for name in names {
        let info = reply(peer, 0x0a, 0x03, &[(0x01, name.as_bytes().to_vec())])?;
        let size = tlv(&info.payload).first(0x02).map(int).unwrap_or(0);
        if size == 0 {
            result.files.push((name, Vec::new()));
            continue;
        }
        let mut data = Vec::new();
        let mut expected: Option<u8> = None;
        while (data.len() as u32) < size {
            let want = max_block.min(size - data.len() as u32);
            result
                .block_requests
                .push((name.clone(), data.len() as u32, want));
            let messages = peer.answer(&request(
                0x0a,
                0x04,
                Tlv::encode(&[
                    TlvField::new(0x01, name.as_bytes().to_vec()),
                    TlvField::new(0x02, be32(data.len() as u32)),
                    TlvField::new(0x03, be32(want)),
                ]),
            ));
            let mut block_bytes = 0_u32;
            for message in messages {
                if message.service != 0x0a || message.command != 0x05 || message.payload.is_empty()
                {
                    continue;
                }
                let packet = message.payload[0];
                if let Some(expected) = expected
                    && packet != expected
                {
                    return Err(format!(
                        "The watch sent data for a different file id (packet {packet}, expected {expected})."
                    ));
                }
                expected = Some(packet.wrapping_add(1));
                result.packet_numbers.push(packet);
                let chunk = &message.payload[1..];
                let allowed = (chunk.len() as u32).min(want - block_bytes) as usize;
                data.extend_from_slice(&chunk[..allowed]);
                block_bytes += allowed as u32;
            }
            if block_bytes == 0 {
                break;
            }
        }
        if data.len() as u32 == size {
            peer.answer(&request(
                0x0a,
                0x06,
                Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
            ));
        }
        result.files.push((name, data));
    }
    Ok(result)
}

/// Sends one request that expects a reply and returns the first message back.
fn reply(
    peer: &mut dyn Peer,
    service: u8,
    command: u8,
    fields: &[(u8, Vec<u8>)],
) -> Result<Message, String> {
    peer.answer(&request(service, command, Tlv::encode(&to_fields(fields))))
        .into_iter()
        .next()
        .ok_or_else(|| format!("{service:02x}/{command:02x} had no reply"))
}

/// Turns `(tag, value)` pairs into TLV fields.
#[must_use]
pub fn to_fields(fields: &[(u8, Vec<u8>)]) -> Vec<TlvField> {
    fields
        .iter()
        .map(|(tag, value)| TlvField::new(*tag, value.clone()))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// P2P

/// One decoded P2P frame (`P2P.java`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P2pPacket {
    /// Frame command (`01`).
    pub command: u8,
    /// Frame sequence (`02`).
    pub sequence: u16,
    /// Source package (`03`).
    pub source: String,
    /// Destination package (`04`).
    pub destination: String,
    /// Data payload (`07`), when present.
    pub data: Option<Vec<u8>>,
    /// Code (`08`), when present.
    pub code: Option<u32>,
}

/// Decodes a P2P frame payload.
#[must_use]
pub fn parse_p2p(payload: &[u8]) -> Option<P2pPacket> {
    let tlv = Tlv::parse(payload).ok()?;
    Some(P2pPacket {
        command: u8::try_from(int(tlv.first(0x01)?)).ok()?,
        sequence: u16::try_from(int(tlv.first(0x02)?)).ok()?,
        source: text(tlv.first(0x03)?),
        destination: text(tlv.first(0x04)?),
        data: tlv.first(0x07).map(<[u8]>::to_vec),
        code: tlv.first(0x08).map(int),
    })
}

/// Encodes a P2P frame.
#[must_use]
pub fn p2p_frame(
    command: u8,
    sequence: u16,
    source: &str,
    destination: &str,
    data: Option<&[u8]>,
    code: Option<u32>,
) -> Message {
    let mut fields = vec![
        TlvField::new(0x01, vec![command]),
        TlvField::new(0x02, be16(sequence).to_vec()),
        TlvField::new(0x03, source.as_bytes().to_vec()),
        TlvField::new(0x04, destination.as_bytes().to_vec()),
    ];
    if let Some(data) = data {
        fields.push(TlvField::new(0x07, data.to_vec()));
    }
    if let Some(code) = code {
        fields.push(TlvField::new(0x08, be32(code).to_vec()));
    }
    Message::new(0x34, 0x01, Tlv::encode(&fields))
}

/// Minimal big-endian bytes of a dictionary class id, as the client sends it.
#[must_use]
pub fn minimal_bytes(value: u32) -> Vec<u8> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut remaining = value;
    while remaining > 0 {
        bytes.insert(0, u8::try_from(remaining & 0xff).unwrap_or(0));
        remaining >>= 8;
    }
    if bytes.is_empty() {
        bytes.push(0);
    }
    bytes
}

/// One value inside a P2P dictionary record.
#[derive(Debug, Clone, PartialEq)]
pub enum P2pValue {
    /// `0A` double.
    Double(f64),
    /// `0B` string.
    Text(String),
}

/// One dictionary record (`84`).
#[derive(Debug, Clone, PartialEq)]
pub struct P2pRecord {
    /// Start (`05`), epoch milliseconds.
    pub start: u64,
    /// End (`06`), when present.
    pub end: u64,
    /// Modified (`0C`), when present.
    pub modify: u64,
    /// Values keyed by their `09` id.
    pub values: BTreeMap<u32, P2pValue>,
}

/// One class's result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct P2pClass {
    /// Class id.
    pub class: u32,
    /// Pages requested.
    pub pages: u32,
    /// Records received.
    pub records: Vec<P2pRecord>,
    /// True when the class had nothing to send.
    pub empty: bool,
    /// Note the reader would report.
    pub note: Option<String>,
    /// Capability bit that gated the class, when skipped.
    pub skipped: Option<u16>,
}

/// The reader's view of the P2P area.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct P2pRead {
    /// Ping code.
    pub ping_code: u32,
    /// Whether the dictionary is available.
    pub available: bool,
    /// Note when unavailable.
    pub note: Option<String>,
    /// Classes in the documented order.
    pub classes: BTreeMap<&'static str, P2pClass>,
}

/// Dictionary classes the reader knows, with their capability gate (`docs/data/p2p.md`).
pub const P2P_CLASSES: [(u32, &str, Option<u16>); 4] = [
    (400_012, "skinTemperature", Some(29)),
    (500_044, "hrv", Some(235)),
    (500_031, "emotion", Some(206)),
    (500_002, "sleepApnea", Some(107)),
];

/// Port of `HuaweiP2PReader.read` (`HuaweiP2PReader.swift`): ping, then one sync per class.
///
/// The exchange is synchronous: a peer answers a request with its messages, and an ack without
/// data (`cmd 3`) for a data request is treated as the timeout the Swift reader sees, which lands
/// in its "did not acknowledge this class" branch.
pub fn p2p_read(
    peer: &mut dyn Peer,
    expanded: &[u16],
    since_ms: u64,
    until_ms: u64,
) -> Result<P2pRead, String> {
    let mut sequence = 1_u16;
    let mut result = P2pRead::default();
    let ping = exchange(
        peer,
        &mut sequence,
        P2pExchange {
            command: 1,
            source: "com.huawei.health",
            destination: "hw.watch.health.filesync",
            data: None,
            code: None,
            expects_data: false,
        },
    );
    let (ping_code, _) = ping?;
    result.ping_code = ping_code;
    if ping_code & 0xff != 0xca {
        result.available = false;
        result.note = Some("the watch did not answer the P2P ping with 0xca".to_owned());
        return Ok(result);
    }
    result.available = true;

    for (class, name, capability) in P2P_CLASSES {
        let mut entry = P2pClass {
            class,
            ..P2pClass::default()
        };
        if let Some(bit) = capability
            && !expanded.contains(&bit)
        {
            entry.skipped = Some(bit);
            result.classes.insert(name, entry);
            continue;
        }
        match sync_class(peer, &mut sequence, class, since_ms, until_ms) {
            ClassOutcome::Records { records, pages } => {
                entry.records = records;
                entry.pages = pages;
            }
            ClassOutcome::Empty => {
                entry.empty = true;
                entry.note = Some("the watch did not acknowledge this class".to_owned());
            }
        }
        result.classes.insert(name, entry);
    }
    Ok(result)
}

/// The inputs of one P2P exchange.
struct P2pExchange<'a> {
    command: u8,
    source: &'a str,
    destination: &'a str,
    data: Option<&'a [u8]>,
    code: Option<u32>,
    expects_data: bool,
}

/// Sends one P2P frame and returns `(code, data)`.
fn exchange(
    peer: &mut dyn Peer,
    sequence: &mut u16,
    exchange: P2pExchange<'_>,
) -> Result<(u32, Option<Vec<u8>>), String> {
    let sent = *sequence;
    *sequence = sequence.wrapping_add(1);
    let mut fields = vec![
        TlvField::new(0x01, vec![exchange.command]),
        TlvField::new(0x02, be16(sent).to_vec()),
        TlvField::new(0x03, exchange.source.as_bytes().to_vec()),
        TlvField::new(0x04, exchange.destination.as_bytes().to_vec()),
        TlvField::new(0x05, b"UniteDeviceManagement".to_vec()),
        TlvField::new(0x06, b"SystemApp".to_vec()),
    ];
    if let Some(data) = exchange.data {
        fields.push(TlvField::new(0x07, data.to_vec()));
    }
    if let Some(code) = exchange.code {
        fields.push(TlvField::new(0x08, be32(code).to_vec()));
    }
    let messages = peer.answer(&request(0x34, 0x01, Tlv::encode(&fields)));
    for message in messages {
        if message.service != 0x34 || message.command != 0x01 {
            continue;
        }
        let Some(packet) = parse_p2p(&message.payload) else {
            continue;
        };
        if packet.sequence != sent {
            continue;
        }
        match (packet.command, packet.data.clone()) {
            (2, Some(data)) => {
                acknowledge(peer, sequence, &packet);
                return Ok((packet.code.unwrap_or(0), Some(data)));
            }
            (3, Some(data)) => return Ok((packet.code.unwrap_or(0), Some(data))),
            (3, None) if exchange.expects_data => {
                return Err("the watch acknowledged without data".to_owned());
            }
            (3, None) => return Ok((packet.code.unwrap_or(0), None)),
            _ => {}
        }
    }
    Err("the watch did not answer".to_owned())
}

/// Sends the `cmd 3` acknowledgement the reader owes a data packet.
fn acknowledge(peer: &mut dyn Peer, sequence: &mut u16, packet: &P2pPacket) {
    let sent = *sequence;
    *sequence = sequence.wrapping_add(1);
    peer.answer(&p2p_frame(
        3,
        sent,
        &packet.destination,
        &packet.source,
        None,
        Some(0xcf),
    ));
}

/// Result of syncing one dictionary class.
enum ClassOutcome {
    Records { records: Vec<P2pRecord>, pages: u32 },
    Empty,
}

/// Port of `HuaweiP2PReader.sync`: pages until a response has no records.
fn sync_class(
    peer: &mut dyn Peer,
    sequence: &mut u16,
    class: u32,
    since_ms: u64,
    until_ms: u64,
) -> ClassOutcome {
    let mut start = since_ms;
    let mut records = Vec::new();
    let mut pages = 0_u32;
    let mut last = 0_u64;

    while pages < 20 {
        pages += 1;
        let body = Tlv::encode(&[
            TlvField::new(0x01, vec![0x01]),
            TlvField::new(0x02, minimal_bytes(class)),
            TlvField::new(0x05, be64(start)),
            TlvField::new(0x06, be64(until_ms)),
            TlvField::new(0x0d, vec![0x01]),
        ]);
        let mut data = vec![0x01];
        data.extend_from_slice(&body);
        let response = exchange(
            peer,
            sequence,
            P2pExchange {
                command: 2,
                source: "hw.unitedevice.datadictionarysync",
                destination: "hw.watch.health.filesync",
                data: Some(&data),
                code: None,
                expects_data: true,
            },
        );
        let Ok((_, Some(body))) = response else {
            return ClassOutcome::Empty;
        };
        if body.first() != Some(&0x01) {
            return ClassOutcome::Empty;
        }
        let Ok(tlv) = Tlv::parse(&body[1..]) else {
            return ClassOutcome::Empty;
        };
        if let Some(operation) = tlv.first(0x01).map(int)
            && operation != 1
        {
            return ClassOutcome::Empty;
        }
        let mut received = 0_u32;
        for block in tlv.all(0x83) {
            let Ok(block) = Tlv::parse(block) else {
                continue;
            };
            for record in block.all(0x84) {
                let Ok(record) = Tlv::parse(record) else {
                    continue;
                };
                let Some(start_value) = record.first(0x05).map(int64) else {
                    continue;
                };
                let end_value = record.first(0x06).map(int64).unwrap_or(0);
                let modify = record.first(0x0c).map(int64).unwrap_or(0);
                let mut values = BTreeMap::new();
                for container in record.all(0x87) {
                    let Ok(container) = Tlv::parse(container) else {
                        continue;
                    };
                    for boxed in container.all(0x88) {
                        let Ok(boxed) = Tlv::parse(boxed) else {
                            continue;
                        };
                        let Some(id) = boxed.first(0x09).map(int) else {
                            continue;
                        };
                        let value = match (boxed.first(0x0a), boxed.first(0x0b)) {
                            (Some(raw), _) if raw.len() == 8 => {
                                P2pValue::Double(f64::from_bits(int64(raw)))
                            }
                            (_, Some(raw)) => P2pValue::Text(text(raw)),
                            _ => continue,
                        };
                        values.insert(id, value);
                    }
                }
                records.push(P2pRecord {
                    start: start_value,
                    end: end_value,
                    modify,
                    values,
                });
                received += 1;
                last = last.max(end_value.max(modify));
            }
        }
        if received == 0 {
            break;
        }
        start = last.saturating_add(1_000);
    }

    ClassOutcome::Records { records, pages }
}

// ---------------------------------------------------------------------------------------------
// JSON helpers

/// Follows `path` through a fixture JSON value, panicking with the missing key.
#[must_use]
pub fn json_path<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
    let mut current = value;
    for key in path {
        current = current
            .get(*key)
            .unwrap_or_else(|| panic!("fixture JSON has no key {key:?} at {path:?}"));
    }
    current
}

/// Reads a JSON string.
#[must_use]
pub fn json_text<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    json_path(value, path)
        .as_str()
        .unwrap_or_else(|| panic!("fixture JSON {path:?} is not a string"))
}

/// Reads a JSON unsigned integer.
#[must_use]
pub fn json_u64(value: &Value, path: &[&str]) -> u64 {
    json_path(value, path)
        .as_u64()
        .unwrap_or_else(|| panic!("fixture JSON {path:?} is not an unsigned integer"))
}

/// Reads a JSON number as `f64`.
#[must_use]
pub fn json_f64(value: &Value, path: &[&str]) -> f64 {
    json_path(value, path)
        .as_f64()
        .unwrap_or_else(|| panic!("fixture JSON {path:?} is not a number"))
}

/// Reads a JSON boolean.
#[must_use]
pub fn json_bool(value: &Value, path: &[&str]) -> bool {
    json_path(value, path)
        .as_bool()
        .unwrap_or_else(|| panic!("fixture JSON {path:?} is not a boolean"))
}

/// Formats epoch seconds like `HuaweiDataEncoding.iso`.
#[must_use]
pub fn iso(seconds: i64) -> String {
    DateTime::from_timestamp(seconds, 0)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// Returns `Ok(())` when `condition` holds, otherwise a fixture-style failure message.
pub fn check(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}
