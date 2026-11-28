//! Workouts-area responder. Lane S2a.
//!
//! Port of `HuaweiWorkoutReader` (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`);
//! spec: `devices/huawei/packets/Workout.java` (`WorkoutCount`, `WorkoutTotals`, `WorkoutData`,
//! `WorkoutPace`, `WorkoutSpO2`, `WorkoutSections`, `WorkoutCapability`) and
//! `docs/data/workouts.md`.
//!
//! Fit 4 quirk 3 (`docs/data/fit4-observed.md`): a very wide `17/07` window is answered with
//! `0x0001E079`; the reader treats that as "no workouts" and splits the window. The exact width
//! the firmware rejects is undocumented, so [`WORKOUT_WINDOW_LIMIT_SECONDS`] is a synthetic limit
//! that still lets a 30-day fetch succeed.

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{RESULT_NO_DATA, be16, be32, container, error_reply, request_tlv, session_too_long};
use crate::dataset::{
    PaceBlockTruth, SimDataset, Spo2PointTruth, WorkoutDataPageTruth, WorkoutSectionTruth,
    WorkoutTruth,
};
use crate::{Responder, SimContext};

/// Commands the workout responder owns inside service `0x17`.
const COMMANDS: [u8; 7] = [0x07, 0x08, 0x0a, 0x0c, 0x14, 0x15, 0x16];

/// Widest `17/07` window the simulated watch accepts, in seconds (45 days).
///
/// The dataset covers 30 days, so a default `--since 30d` fetch stays inside the limit while a
/// window starting at the epoch (the Swift reader's split test) is rejected.
pub const WORKOUT_WINDOW_LIMIT_SECONDS: u32 = 45 * 24 * 60 * 60;

/// `17/0A` outer bitmap: heart rate (bit 0), speed (bit 1) and altitude (bit 5).
///
/// Widths from `HuaweiWorkoutReader.outerWidths`: 1, 2 and 4 bytes.
const SAMPLE_BITMAP: u16 = 0x0001 | 0x0002 | 0x0020;

/// Answers the workout capability, count/list, summary and per-workout series.
pub struct WorkoutsResponder {
    dataset: Arc<SimDataset>,
}

impl WorkoutsResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self { dataset }
    }
}

impl Responder for WorkoutsResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x17 || !COMMANDS.contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        let reply = match request.command {
            0x15 => capability(&self.dataset),
            0x07 => self.count(request),
            0x08 => self.summary(request),
            0x0a => self.samples(request),
            0x0c => self.pace(request),
            0x14 => self.spo2(request),
            0x16 => self.sections(request),
            _ => return None,
        };
        Some(vec![reply])
    }
}

impl WorkoutsResponder {
    /// `17/07`: count and list. `81 { 02 count, 85 { … } … }`.
    fn count(&self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(window) = tlv
            .all(0x81)
            .next()
            .and_then(|value| Tlv::parse(value).ok())
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let since = window.first(0x03).and_then(super::be_int);
        let until = window.first(0x04).and_then(super::be_int);
        let (Some(since), Some(until)) = (since, until) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        if until <= since || until - since > WORKOUT_WINDOW_LIMIT_SECONDS {
            return error_reply(request, RESULT_NO_DATA);
        }

        let workouts: Vec<&WorkoutTruth> = self
            .dataset
            .workouts
            .workouts
            .iter()
            .filter(|workout| workout.start < until && workout.end > since)
            .collect();
        let mut fields = vec![TlvField::new(
            0x02,
            be16(u16::try_from(workouts.len()).unwrap_or(u16::MAX)),
        )];
        for workout in &workouts {
            fields.push(container(0x85, &list_entry(workout)));
        }
        Message::new(0x17, 0x07, Tlv::encode(&[container(0x81, &fields)]))
    }

    /// `17/08`: the summary container for one workout.
    fn summary(&self, request: &Message) -> Message {
        let number = request_number(request, 0x02);
        let Some(number) = number else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(workout) = self.dataset.workout(number) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        Message::new(
            0x17,
            0x08,
            Tlv::encode(&[container(0x81, &summary_fields(workout))]),
        )
    }

    /// `17/0A`: one page of the sample series.
    fn samples(&self, request: &Message) -> Message {
        let Some(inner) = request_container(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let number = inner.first(0x02).and_then(super::be_int);
        let data_number = inner.first(0x03).and_then(super::be_int);
        let (Some(number), Some(data_number)) = (number, data_number) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(workout) = self
            .dataset
            .workout(u16::try_from(number).unwrap_or(u16::MAX))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(page) = usize::try_from(data_number)
            .ok()
            .and_then(|position| workout.data_pages.get(position))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        Message::new(
            0x17,
            0x0a,
            Tlv::encode(&[container(0x81, &page_fields(workout, data_number, page))]),
        )
    }

    /// `17/0C`: one page of pace blocks.
    fn pace(&self, request: &Message) -> Message {
        let Some(inner) = request_container(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let number = inner.first(0x02).and_then(super::be_int);
        let pace_number = inner.first(0x08).and_then(super::be_int);
        let (Some(number), Some(pace_number)) = (number, pace_number) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(workout) = self
            .dataset
            .workout(u16::try_from(number).unwrap_or(u16::MAX))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(blocks) = usize::try_from(pace_number)
            .ok()
            .and_then(|position| workout.pace_pages.get(position))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let mut fields = vec![
            TlvField::new(0x02, be16(u16::try_from(number).unwrap_or(u16::MAX))),
            TlvField::new(0x08, be16(u16::try_from(pace_number).unwrap_or(u16::MAX))),
        ];
        for block in blocks {
            fields.push(container(0x83, &pace_fields(block)));
        }
        Message::new(0x17, 0x0c, Tlv::encode(&[container(0x81, &fields)]))
    }

    /// `17/14`: one page of SpO₂ points.
    fn spo2(&self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let number = tlv.first(0x01).and_then(super::be_int);
        let index = tlv.first(0x02).and_then(super::be_int);
        let (Some(number), Some(index)) = (number, index) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(workout) = self
            .dataset
            .workout(u16::try_from(number).unwrap_or(u16::MAX))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(points) = usize::try_from(index)
            .ok()
            .and_then(|position| workout.spo2_pages.get(position))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let mut blocks = Vec::new();
        for point in points {
            blocks.push(container(0x84, &spo2_fields(point)));
        }
        Message::new(
            0x17,
            0x14,
            Tlv::encode(&[
                TlvField::new(0x01, be16(u16::try_from(number).unwrap_or(u16::MAX))),
                TlvField::new(0x02, be16(u16::try_from(index).unwrap_or(u16::MAX))),
                container(0x83, &blocks),
            ]),
        )
    }

    /// `17/16`: one page of sections (laps or intervals).
    fn sections(&self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let number = tlv.first(0x01).and_then(super::be_int);
        let index = tlv.first(0x02).and_then(super::be_int);
        let (Some(number), Some(index)) = (number, index) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(workout) = self
            .dataset
            .workout(u16::try_from(number).unwrap_or(u16::MAX))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(blocks) = usize::try_from(index)
            .ok()
            .and_then(|position| workout.sections_pages.get(position))
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let mut encoded = Vec::new();
        for section in blocks {
            encoded.push(container(0x84, &section_fields(section)));
        }
        Message::new(
            0x17,
            0x16,
            Tlv::encode(&[
                TlvField::new(0x01, be16(u16::try_from(number).unwrap_or(u16::MAX))),
                TlvField::new(0x02, be16(u16::try_from(index).unwrap_or(u16::MAX))),
                container(0x83, &encoded),
            ]),
        )
    }
}

/// `17/15`: tag `01` flags; bit `0x02` means the data requests carry tag `06 = 1`.
fn capability(dataset: &SimDataset) -> Message {
    let flags = if dataset.workouts.supports_new_steps {
        0x02
    } else {
        0x00
    };
    Message::new(0x17, 0x15, Tlv::encode(&[TlvField::new(0x01, [flags])]))
}

/// One `85` list entry: number, series counts and the trajectory/diving flags.
fn list_entry(workout: &WorkoutTruth) -> Vec<TlvField> {
    let mut fields = vec![
        TlvField::new(0x06, be16(workout.number)),
        TlvField::new(0x07, be16(pages(workout.data_pages.len()))),
        TlvField::new(0x08, be16(pages(workout.pace_pages.len()))),
        TlvField::new(0x0c, be16(pages(workout.spo2_pages.len()))),
        TlvField::new(0x0d, be16(pages(workout.sections_pages.len()))),
        TlvField::new(0x0e, [u8::from(workout.has_trajectory())]),
        TlvField::new(0x0f, [0x00]),
    ];
    // Swim segments are not generated; only emit the tag when there are some.
    if workout.activity_type == 6 || workout.activity_type == 8 {
        fields.push(TlvField::new(0x09, be16(0)));
    }
    fields
}

/// `17/08` summary fields (`docs/data/workouts.md` table).
fn summary_fields(workout: &WorkoutTruth) -> Vec<TlvField> {
    vec![
        TlvField::new(0x02, be16(workout.number)),
        TlvField::new(0x03, [workout.status]),
        TlvField::new(0x04, be32(workout.start)),
        TlvField::new(0x05, be32(workout.end)),
        TlvField::new(0x06, be32(workout.calories)),
        TlvField::new(0x07, be32(workout.distance_meters)),
        TlvField::new(0x08, be32(workout.steps)),
        TlvField::new(0x09, be32(workout.total_time)),
        TlvField::new(0x0b, workout.elevation_gain_tenths.to_be_bytes()),
        TlvField::new(0x0c, [workout.min_heart_rate, workout.max_heart_rate]),
        TlvField::new(0x0d, be16(workout.workout_load)),
        TlvField::new(0x0e, be16(workout.aerobic_effect_tenths)),
        TlvField::new(0x10, be32(workout.max_met)),
        TlvField::new(0x11, be16(workout.recovery_time_minutes)),
        TlvField::new(0x12, be32(workout.duration_seconds)),
        TlvField::new(0x14, [workout.activity_type]),
        TlvField::new(0x1b, workout.elevation_loss_tenths.to_be_bytes()),
        TlvField::new(0x1c, workout.max_altitude_tenths.to_be_bytes()),
        TlvField::new(0x1d, workout.min_altitude_tenths.to_be_bytes()),
        TlvField::new(0x20, [workout.anaerobic_effect_tenths]),
    ]
}

/// `17/0A` container: 14-byte header, sample bytes and the bitmap that describes them.
fn page_fields(
    workout: &WorkoutTruth,
    data_number: u32,
    page: &WorkoutDataPageTruth,
) -> Vec<TlvField> {
    let mut raw = Vec::with_capacity(page.samples.len() * 7);
    for sample in &page.samples {
        raw.push(sample.heart_rate);
        raw.extend_from_slice(&be16(sample.speed_tenths_mps));
        raw.extend_from_slice(&be32(sample.altitude_tenths_m));
    }

    let mut header = Vec::with_capacity(14);
    header.extend_from_slice(&be16(workout.number));
    header.extend_from_slice(&be16(u16::try_from(data_number).unwrap_or(u16::MAX)));
    header.extend_from_slice(&be32(page.base_timestamp));
    header.push(page.interval_seconds);
    header.extend_from_slice(&be16(u16::try_from(page.samples.len()).unwrap_or(u16::MAX)));
    header.push(u8::try_from(raw.len()).unwrap_or(u8::MAX));
    header.extend_from_slice(&be16(SAMPLE_BITMAP));

    vec![
        TlvField::new(0x02, be16(workout.number)),
        TlvField::new(0x03, be16(u16::try_from(data_number).unwrap_or(u16::MAX))),
        TlvField::new(0x04, header),
        TlvField::new(0x05, raw),
    ]
}

/// One `83` pace block.
fn pace_fields(block: &PaceBlockTruth) -> Vec<TlvField> {
    vec![
        TlvField::new(0x04, be16(block.distance)),
        TlvField::new(0x05, [block.unit]),
        TlvField::new(0x06, be16(block.pace_seconds)),
        TlvField::new(0x07, be16(block.point_index)),
        TlvField::new(0x09, be16(block.correction)),
    ]
}

/// One `84` SpO₂ block.
fn spo2_fields(point: &Spo2PointTruth) -> Vec<TlvField> {
    vec![
        TlvField::new(0x05, be16(point.interval)),
        TlvField::new(0x06, [point.value]),
    ]
}

/// One `84` section block (tags from `Workout.WorkoutSections`).
fn section_fields(section: &WorkoutSectionTruth) -> Vec<TlvField> {
    vec![
        TlvField::new(0x05, [section.number]),
        TlvField::new(0x06, be32(section.time_seconds)),
        TlvField::new(0x07, be32(section.distance_meters)),
        TlvField::new(0x08, be16(section.pace_seconds)),
        TlvField::new(0x09, [section.heart_rate]),
        TlvField::new(0x0a, [section.cadence]),
        TlvField::new(0x0b, be16(section.step_length)),
        TlvField::new(0x0c, be16(section.total_rise)),
        TlvField::new(0x0d, be16(section.total_descend)),
        TlvField::new(0x0e, be16(section.ground_contact_time)),
        TlvField::new(0x0f, [section.ground_impact]),
        TlvField::new(0x10, be16(section.swing_angle)),
        TlvField::new(0x11, be16(section.eversion)),
        TlvField::new(0x22, [section.average_cadence]),
        TlvField::new(0x23, [section.interval_type]),
    ]
}

/// Parses the `81` container of a request.
fn request_container(request: &Message) -> Option<Tlv> {
    let tlv = request_tlv(request)?;
    tlv.all(0x81)
        .next()
        .and_then(|value| Tlv::parse(value).ok())
}

/// Reads a workout number from a request container.
fn request_number(request: &Message, tag: u8) -> Option<u16> {
    let inner = request_container(request)?;
    inner
        .first(tag)
        .and_then(super::be_int)
        .and_then(|number| u16::try_from(number).ok())
}

/// Counts are `u16`; the dataset never exceeds that.
fn pages(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}
