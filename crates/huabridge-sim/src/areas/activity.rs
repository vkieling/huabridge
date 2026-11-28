//! Activity-area responder. Lane S2a.
//!
//! Port of `HuaweiActivityReader` (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`);
//! spec: `devices/huawei/packets/FitnessData.java` (`FitnessTotals`, `MessageCount`,
//! `MessageData.StepResponse`) and `docs/data/activity.md`.
//!
//! Responses are encoded from the documented bitmap, independently of the client's
//! `huabridge_proto::codec::activity` reader. Every sample uses bitmap 1 = `0xCE`
//! (steps, calories, distance, heart rate, second bitmap) and bitmap 2 = `0x03` (SpO₂, resting
//! heart rate), so the client always sees all seven documented fields.

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{be16, be32, container, count_reply, request_tlv, session_too_long};
use crate::dataset::{ActivityRecordTruth, ActivitySampleTruth, SimDataset, overlaps};
use crate::{Responder, SimContext};

/// Commands the activity responder owns inside service `0x07`. `0x0C`/`0x0D` are sleep.
const COMMANDS: [u8; 3] = [0x03, 0x0a, 0x0b];

/// Bitmap 1: steps `0x02`, calories `0x04`, distance `0x08`, heart rate `0x40`, bitmap 2 `0x80`.
const BITMAP_1: u8 = 0x02 | 0x04 | 0x08 | 0x40 | 0x80;
/// Bitmap 2: SpO₂ `0x01`, resting heart rate `0x02`.
const BITMAP_2: u8 = 0x01 | 0x02;

/// Answers `07/03` totals and `07/0A`/`07/0B` per-minute records.
///
/// The watch indexes records inside the window of the last count request, so the responder
/// remembers it; `07/0B` itself only carries an index.
pub struct ActivityResponder {
    dataset: Arc<SimDataset>,
    window: Option<(u32, u32)>,
}

impl ActivityResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self {
            dataset,
            window: None,
        }
    }

    /// Records overlapping the remembered window, or all of them before any count request.
    fn records_in_window(&self) -> Vec<&ActivityRecordTruth> {
        let (since, until) = self.window.unwrap_or_else(|| {
            let first = self
                .dataset
                .activity
                .records
                .first()
                .map_or(0, ActivityRecordTruth::start);
            let last = self
                .dataset
                .activity
                .records
                .last()
                .map_or(u32::MAX, ActivityRecordTruth::end);
            (first, last)
        });
        self.dataset
            .activity
            .records
            .iter()
            .filter(|record| overlaps(record.start(), record.end(), since, until))
            .collect()
    }
}

impl Responder for ActivityResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x07 || !COMMANDS.contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        let reply = match request.command {
            0x03 => totals(&self.dataset),
            0x0a => {
                let Some(tlv) = request_tlv(request) else {
                    return Some(Vec::new());
                };
                let since = tlv.first(0x03).and_then(super::be_int);
                let until = tlv.first(0x04).and_then(super::be_int);
                let (since, until) = window_or_all(&self.dataset, since, until);
                self.window = Some((since, until));
                count_reply(0x0a, self.records_in_window().len())
            }
            0x0b => {
                let Some(tlv) = request_tlv(request) else {
                    return Some(Vec::new());
                };
                let Some(container_tlv) = tlv
                    .all(0x81)
                    .next()
                    .and_then(|value| Tlv::parse(value).ok())
                else {
                    return Some(Vec::new());
                };
                let index = container_tlv.first(0x02).and_then(super::be_int);
                let Some(index) = index else {
                    return Some(Vec::new());
                };
                step_record_reply(&self.records_in_window(), index)
            }
            _ => return None,
        };
        Some(vec![reply])
    }
}

/// Resolves a count request's window, defaulting to the whole dataset.
pub(crate) fn window_or_all(
    dataset: &SimDataset,
    since: Option<u32>,
    until: Option<u32>,
) -> (u32, u32) {
    let first = dataset
        .activity
        .records
        .first()
        .map_or(0, ActivityRecordTruth::start);
    let last = dataset
        .activity
        .records
        .last()
        .map_or(u32::MAX, ActivityRecordTruth::end);
    (since.unwrap_or(first), until.unwrap_or(last))
}

/// `07/03`: one `0x83` container with steps, calories and distance.
///
/// Port of `FitnessData.FitnessTotals.Response.parseTlv`; the reader sums every `0x83` container,
/// so a single container carrying the whole day is valid.
fn totals(dataset: &SimDataset) -> Message {
    let totals = dataset.activity.totals;
    let item = container(
        0x83,
        &[
            TlvField::new(0x05, be32(totals.steps)),
            TlvField::new(0x06, be16(totals.calories)),
            TlvField::new(0x07, be32(totals.distance_meters)),
        ],
    );
    Message::new(0x07, 0x03, Tlv::encode(&[container(0x81, &[item])]))
}

/// `07/0B`: one record with its `0x84` per-minute containers.
fn step_record_reply(records: &[&ActivityRecordTruth], index: u32) -> Message {
    let mut fields = vec![TlvField::new(
        0x02,
        be16(u16::try_from(index).unwrap_or(u16::MAX)),
    )];
    if let Some(record) = usize::try_from(index)
        .ok()
        .and_then(|position| records.get(position))
    {
        fields.push(TlvField::new(0x03, be32(record.base_timestamp)));
        for sample in &record.samples {
            fields.push(container(
                0x84,
                &sample_fields(sample, record.base_timestamp),
            ));
        }
    }
    Message::new(0x07, 0x0b, Tlv::encode(&[container(0x81, &fields)]))
}

/// One per-minute sample: minute offset plus the documented bitmap payload.
fn sample_fields(sample: &ActivitySampleTruth, base: u32) -> Vec<TlvField> {
    let offset = sample.timestamp.saturating_sub(base) / 60;
    let mut data = Vec::with_capacity(11);
    data.push(BITMAP_1);
    data.push(BITMAP_2);
    data.extend_from_slice(&be16(sample.steps));
    data.extend_from_slice(&be16(sample.calories_millicalories));
    data.extend_from_slice(&be16(sample.distance_meters));
    data.push(sample.heart_rate);
    data.push(sample.spo2);
    data.push(sample.resting_heart_rate);
    vec![
        TlvField::new(0x05, [u8::try_from(offset).unwrap_or(u8::MAX)]),
        TlvField::new(0x06, data),
    ]
}
