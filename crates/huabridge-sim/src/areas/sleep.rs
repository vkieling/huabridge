//! Sleep-area responder. Lane S2a.
//!
//! Port of `HuaweiActivityReader.readSleep`/`sleepRecords`/`parseSleepContainer`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse`) and
//! `docs/data/sleep.md`.
//!
//! Only the basic `07/0C`/`07/0D` periods live here; TruSleep files belong to the `files` area.
//! Night-time periods use the only codes Gadgetbridge names as sleep (`0x06` light, `0x07` deep);
//! a few short daytime periods carry 1/2/3 so the consumer's sleep filter is exercised
//! (`docs/data/fit4-observed.md` quirk 5).

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{be16, be32, container, count_reply, request_tlv, session_too_long};
use crate::dataset::{SimDataset, SleepRecordTruth, overlaps};
use crate::{Responder, SimContext};

/// Commands the sleep responder owns inside service `0x07`. `0x0A`/`0x0B` are activity.
const COMMANDS: [u8; 2] = [0x0c, 0x0d];

/// Answers `07/0C` counts and `07/0D` per-index basic sleep periods.
///
/// Like the activity responder it remembers the window of the last count request, because the
/// data request only carries an index.
pub struct SleepResponder {
    dataset: Arc<SimDataset>,
    window: Option<(u32, u32)>,
}

impl SleepResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self {
            dataset,
            window: None,
        }
    }

    /// Sleep records overlapping the remembered window, or all of them before any count request.
    fn records_in_window(&self) -> Vec<&SleepRecordTruth> {
        let (since, until) = self
            .window
            .unwrap_or((self.dataset.sleep.since, self.dataset.sleep.until));
        self.dataset
            .sleep
            .records
            .iter()
            .filter(|record| overlaps(record.start(), record.end(), since, until))
            .collect()
    }
}

impl Responder for SleepResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x07 || !COMMANDS.contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        let reply = match request.command {
            0x0c => {
                let Some(tlv) = request_tlv(request) else {
                    return Some(Vec::new());
                };
                let since = tlv
                    .first(0x03)
                    .and_then(super::be_int)
                    .unwrap_or(self.dataset.sleep.since);
                let until = tlv
                    .first(0x04)
                    .and_then(super::be_int)
                    .unwrap_or(self.dataset.sleep.until);
                self.window = Some((since, until));
                count_reply(0x0c, self.records_in_window().len())
            }
            0x0d => {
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
                let Some(index) = container_tlv.first(0x02).and_then(super::be_int) else {
                    return Some(Vec::new());
                };
                sleep_record_reply(&self.records_in_window(), index)
            }
            _ => return None,
        };
        Some(vec![reply])
    }
}

/// `07/0D`: one record with its `0x83` periods.
fn sleep_record_reply(records: &[&SleepRecordTruth], index: u32) -> Message {
    let mut fields = vec![TlvField::new(
        0x02,
        be16(u16::try_from(index).unwrap_or(u16::MAX)),
    )];
    if let Some(record) = usize::try_from(index)
        .ok()
        .and_then(|position| records.get(position))
    {
        for period in &record.periods {
            let mut stamp = Vec::with_capacity(6);
            stamp.extend_from_slice(&be32(period.start));
            stamp.extend_from_slice(&be16(period.minutes));
            fields.push(container(
                0x83,
                &[
                    TlvField::new(0x04, [period.type_code]),
                    TlvField::new(0x05, stamp),
                ],
            ));
        }
    }
    Message::new(0x07, 0x0d, Tlv::encode(&[container(0x81, &fields)]))
}
