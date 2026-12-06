//! Workout history generation: summaries, series pages and GPS/PDR tracks.

use super::SECONDS_PER_DAY;
use super::activity::ACTIVITY_DAYS;
use super::builder::Builder;
use super::workouts::{
    GeoPointTruth, LONG_RUN_MAX_MET, PaceBlockTruth, PdrPointTruth, Spo2PointTruth,
    WorkoutDataPageTruth, WorkoutSampleTruth, WorkoutSectionTruth, WorkoutTruth, WorkoutsTruth,
};

/// Activity kind used while generating a workout.
struct WorkoutKind {
    code: u8,
    speed_cm_s: u32,
    steps_per_metre_hundredths: u32,
    cardio: bool,
}

/// The mix of activity types in the synthetic 30 days. Numbers repeat so the mix looks plausible.
const WORKOUT_KINDS: [WorkoutKind; 12] = [
    WorkoutKind {
        code: 1,
        speed_cm_s: 280,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 2,
        speed_cm_s: 140,
        steps_per_metre_hundredths: 145,
        cardio: true,
    },
    WorkoutKind {
        code: 3,
        speed_cm_s: 650,
        steps_per_metre_hundredths: 0,
        cardio: true,
    },
    WorkoutKind {
        code: 1,
        speed_cm_s: 300,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 14,
        speed_cm_s: 110,
        steps_per_metre_hundredths: 150,
        cardio: true,
    },
    WorkoutKind {
        code: 5,
        speed_cm_s: 290,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 132,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 137,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 140,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 11,
        speed_cm_s: 220,
        steps_per_metre_hundredths: 135,
        cardio: true,
    },
    WorkoutKind {
        code: 134,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 135,
        speed_cm_s: 300,
        steps_per_metre_hundredths: 0,
        cardio: true,
    },
];

impl Builder {
    pub(super) fn workouts(&mut self) -> WorkoutsTruth {
        let window_start = self.today_start() - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut workouts = Vec::new();

        for index in 0..31_u32 {
            let day = index * ACTIVITY_DAYS / 31;
            let day_start = window_start + day * SECONDS_PER_DAY;
            let start = day_start + self.between(6, 19) * 3_600 + self.between(0, 59) * 60;
            let kind_index = usize::try_from(index).unwrap_or(0) % WORKOUT_KINDS.len();
            let kind = &WORKOUT_KINDS[kind_index];
            let long_run = index == 6;
            workouts.push(if long_run {
                self.long_run(start)
            } else {
                self.workout(start, kind, index == 4)
            });
        }

        workouts.sort_by_key(|workout: &WorkoutTruth| workout.start);
        for (position, workout) in workouts.iter_mut().enumerate() {
            workout.number = u16::try_from(position + 1).unwrap_or(u16::MAX);
        }

        WorkoutsTruth {
            supports_new_steps: true,
            workouts,
        }
    }

    fn workout(&mut self, start: u32, kind: &WorkoutKind, pdr_file_missing: bool) -> WorkoutTruth {
        let duration_minutes = self.between(20, 100);
        let duration_seconds = duration_minutes * 60;
        let distance_meters = kind.speed_cm_s * duration_seconds / 100;
        let steps = if kind.steps_per_metre_hundredths > 0 {
            distance_meters * kind.steps_per_metre_hundredths / 100
        } else if kind.code == 137 {
            0
        } else {
            duration_minutes * self.between(20, 80)
        };
        let calories = duration_minutes * self.between(5, 11);
        let min_heart_rate = u8::try_from(self.between(60, 95)).unwrap_or(70);
        let max_heart_rate = u8::try_from(self.between(120, 186)).unwrap_or(160);
        let max_met = if kind.cardio {
            self.between(500_000, 1_050_000)
        } else {
            self.between(180_000, 420_000)
        };
        let hilly = matches!(kind.code, 11 | 14);
        let gain_meters = if hilly {
            self.between(80, 400)
        } else {
            self.between(0, 40)
        };
        let loss_meters = gain_meters * 6 / 10;
        let base_altitude_meters = self.between(30, 300);
        let workout_load = u16::try_from(self.between(20, 160)).unwrap_or(80);
        let aerobic_effect_tenths = u16::try_from(self.between(15, 45)).unwrap_or(30);
        let anaerobic_effect_tenths = u8::try_from(self.between(0, 25)).unwrap_or(10);
        let recovery_time_minutes = u16::try_from(self.between(10, 60)).unwrap_or(30);

        self.finish_workout(WorkoutParts {
            activity_type: kind.code,
            start,
            duration_seconds,
            distance_meters,
            steps,
            calories,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            elevation_gain_tenths: i32::try_from(gain_meters * 10).unwrap_or(0),
            elevation_loss_tenths: i32::try_from(loss_meters * 10).unwrap_or(0),
            base_altitude_tenths: i32::try_from(base_altitude_meters * 10).unwrap_or(0),
            pace_splits: kind.cardio && distance_meters >= 1_000,
            spo2: kind.cardio,
            sections: distance_meters >= 5_000,
            gps: kind.speed_cm_s > 0,
            pdr_file_missing,
        })
    }

    /// The synthetic long run: `maxMET = 819200`, i.e. VO₂max 43.75 ml/kg/min.
    fn long_run(&mut self, start: u32) -> WorkoutTruth {
        let duration_seconds = 112 * 60;
        let distance_meters = 18_400;
        self.finish_workout(WorkoutParts {
            activity_type: 1,
            start,
            duration_seconds,
            distance_meters,
            steps: distance_meters * 125 / 100,
            calories: 112 * 11,
            min_heart_rate: 86,
            max_heart_rate: 172,
            workout_load: 128,
            aerobic_effect_tenths: 38,
            anaerobic_effect_tenths: 15,
            max_met: LONG_RUN_MAX_MET,
            recovery_time_minutes: 44,
            elevation_gain_tenths: 980,
            elevation_loss_tenths: 970,
            base_altitude_tenths: 420,
            pace_splits: true,
            spo2: true,
            sections: true,
            gps: true,
            pdr_file_missing: false,
        })
    }

    fn finish_workout(&mut self, parts: WorkoutParts) -> WorkoutTruth {
        let WorkoutParts {
            activity_type,
            start,
            duration_seconds,
            distance_meters,
            steps,
            calories,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            elevation_gain_tenths,
            elevation_loss_tenths,
            base_altitude_tenths,
            pace_splits,
            spo2,
            sections,
            gps,
            pdr_file_missing,
        } = parts;

        let end = start + duration_seconds;
        let average_speed_tenths = distance_meters
            .saturating_mul(10)
            .checked_div(duration_seconds.max(1))
            .and_then(|tenths| u16::try_from(tenths).ok())
            .unwrap_or(0);
        let data_pages = self.data_pages(DataPageSpec {
            start,
            duration_seconds,
            average_speed_tenths,
            min_heart_rate,
            max_heart_rate,
            base_altitude_tenths,
            elevation_gain_tenths,
        });
        let pace_pages = if pace_splits && distance_meters >= 1_000 {
            vec![self.pace_blocks(distance_meters, average_speed_tenths)]
        } else {
            Vec::new()
        };
        let spo2_pages = if spo2 {
            let mut points = Vec::new();
            for point in 0..4 {
                points.push(Spo2PointTruth {
                    interval: u16::try_from(300 + point * 300).unwrap_or(600),
                    value: u8::try_from(94 + self.between(0, 5)).unwrap_or(97),
                });
            }
            vec![points]
        } else {
            Vec::new()
        };
        let sections_pages = if sections {
            vec![self.section_blocks(
                distance_meters,
                average_speed_tenths,
                min_heart_rate,
                max_heart_rate,
            )]
        } else {
            Vec::new()
        };

        let gps_track = if gps {
            self.gps_track(start, data_pages.len(), max_met == LONG_RUN_MAX_MET)
        } else {
            Vec::new()
        };
        // One old workout keeps GPS but loses PDR, matching the observed quirk.
        let pdr_track = if gps && !pdr_file_missing {
            self.pdr_track(start, gps_track.len())
        } else {
            Vec::new()
        };

        WorkoutTruth {
            number: 0,
            activity_type,
            status: 1,
            start,
            end,
            calories,
            distance_meters,
            steps,
            total_time: duration_seconds,
            duration_seconds,
            elevation_gain_tenths,
            elevation_loss_tenths,
            max_altitude_tenths: base_altitude_tenths + elevation_gain_tenths,
            min_altitude_tenths: base_altitude_tenths,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            hr_zone_type: 0,
            data_pages,
            pace_pages,
            spo2_pages,
            sections_pages,
            gps_track,
            pdr_track,
            pdr_file_missing,
        }
    }

    /// Pages of 30 one-minute samples. `dataLength` in the 14-byte header is a byte, so a page of
    /// 30 samples at 7 bytes each (heart rate + speed + altitude) fits.
    fn data_pages(&mut self, spec: DataPageSpec) -> Vec<WorkoutDataPageTruth> {
        let DataPageSpec {
            start,
            duration_seconds,
            average_speed_tenths,
            min_heart_rate,
            max_heart_rate,
            base_altitude_tenths,
            elevation_gain_tenths,
        } = spec;
        let total_samples = (duration_seconds / 60).max(1);
        let pages = total_samples.div_ceil(30);
        let mut result = Vec::new();
        let mut produced = 0_u32;
        for _ in 0..pages {
            let count = (total_samples - produced).min(30);
            let base_timestamp = start + produced * 60;
            let mut samples = Vec::new();
            for sample_index in 0..count {
                let fraction = if total_samples > 1 {
                    (produced + sample_index) as f64 / f64::from(total_samples - 1)
                } else {
                    0.0
                };
                let heart_rate = f64::from(min_heart_rate)
                    + f64::from(max_heart_rate - min_heart_rate) * (0.35 + 0.65 * fraction);
                let altitude =
                    f64::from(base_altitude_tenths) + f64::from(elevation_gain_tenths) * fraction;
                let speed_jitter = self.between(0, 6);
                samples.push(WorkoutSampleTruth {
                    timestamp: base_timestamp + sample_index * 60,
                    heart_rate: u8::try_from(heart_rate.round() as u32).unwrap_or(max_heart_rate),
                    speed_tenths_mps: average_speed_tenths
                        .saturating_sub(3)
                        .saturating_add(u16::try_from(speed_jitter).unwrap_or(0)),
                    altitude_tenths_m: u32::try_from(altitude.round() as i64).unwrap_or(0),
                });
            }
            produced += count;
            result.push(WorkoutDataPageTruth {
                base_timestamp,
                interval_seconds: 60,
                samples,
            });
        }
        result
    }

    fn pace_blocks(
        &mut self,
        distance_meters: u32,
        average_speed_tenths: u16,
    ) -> Vec<PaceBlockTruth> {
        let splits = (distance_meters / 1_000).clamp(1, 10);
        let pace_seconds = if average_speed_tenths == 0 {
            0
        } else {
            u16::try_from(10_000 / u32::from(average_speed_tenths)).unwrap_or(0)
        };
        (0..splits)
            .map(|split| PaceBlockTruth {
                distance: 1,
                unit: 0,
                pace_seconds: pace_seconds
                    .saturating_add(u16::try_from(self.between(0, 20)).unwrap_or(0)),
                point_index: u16::try_from(split * 300).unwrap_or(0),
                correction: 0,
            })
            .collect()
    }

    fn section_blocks(
        &mut self,
        distance_meters: u32,
        average_speed_tenths: u16,
        min_heart_rate: u8,
        max_heart_rate: u8,
    ) -> Vec<WorkoutSectionTruth> {
        let splits = (distance_meters / 1_000).clamp(1, 6);
        let pace_seconds = if average_speed_tenths == 0 {
            0
        } else {
            u16::try_from(10_000 / u32::from(average_speed_tenths)).unwrap_or(0)
        };
        (0..splits)
            .map(|split| {
                let heart_rate = f64::from(min_heart_rate)
                    + f64::from(max_heart_rate - min_heart_rate) * (f64::from(split) + 1.0)
                        / f64::from(splits);
                WorkoutSectionTruth {
                    number: u8::try_from(split + 1).unwrap_or(1),
                    time_seconds: (split + 1) * u32::from(pace_seconds),
                    distance_meters: (split + 1) * 1_000,
                    pace_seconds: pace_seconds
                        .saturating_add(u16::try_from(self.between(0, 30)).unwrap_or(0)),
                    heart_rate: u8::try_from(heart_rate.round() as u32).unwrap_or(max_heart_rate),
                    cadence: u8::try_from(self.between(160, 186)).unwrap_or(170),
                    step_length: u16::try_from(self.between(1_000, 1_300)).unwrap_or(1_150),
                    total_rise: u16::try_from(self.between(0, 40)).unwrap_or(10),
                    total_descend: u16::try_from(self.between(0, 30)).unwrap_or(10),
                    ground_contact_time: u16::try_from(self.between(200, 280)).unwrap_or(240),
                    ground_impact: u8::try_from(self.between(0, 3)).unwrap_or(1),
                    swing_angle: u16::try_from(self.between(40, 80)).unwrap_or(60),
                    eversion: u16::try_from(self.between(0, 12)).unwrap_or(6),
                    average_cadence: u8::try_from(self.between(160, 186)).unwrap_or(172),
                    interval_type: 1,
                }
            })
            .collect()
    }

    fn gps_track(&mut self, start: u32, pages: usize, long_run: bool) -> Vec<GeoPointTruth> {
        // The synthetic long run gets one GPS point per second over its 112 minutes. Other runs
        // get a few hundred points at 5-second spacing.
        let count = if long_run {
            6_600
        } else {
            (240 + pages * 60 + usize::try_from(self.between(0, 120)).unwrap_or(0)).min(600)
        };
        let interval = if long_run { 1 } else { 5 };
        let mut latitude = 52.5_f64;
        let mut longitude = 13.4_f64;
        let mut points = Vec::with_capacity(count);
        for index in 0..count {
            let latitude_delta = f64::from(self.between(0, 200)) - 100.0;
            let longitude_delta = f64::from(self.between(0, 200)) - 100.0;
            latitude += latitude_delta / 1_000_000.0;
            longitude += longitude_delta / 1_000_000.0;
            let altitude = 40.0 + f64::from(self.between(0, 1_200)) / 10.0;
            points.push(GeoPointTruth {
                timestamp: start + u32::try_from(index).unwrap_or(0) * interval,
                latitude_degrees: latitude,
                longitude_degrees: longitude,
                altitude_meters: Some(altitude),
                paused: index % 100 == 99,
            });
        }
        points
    }

    fn pdr_track(&mut self, start: u32, gps_points: usize) -> Vec<PdrPointTruth> {
        let count = if gps_points > 1_000 {
            gps_points + 7
        } else {
            gps_points.max(120)
        };
        let interval = if gps_points > 1_000 { 1 } else { 5 };
        let mut points = Vec::with_capacity(count);
        for index in 0..count {
            points.push(PdrPointTruth {
                timestamp: start + u32::try_from(index).unwrap_or(0) * interval,
                yaw_degrees: f64::from(self.between(0, 35_999)) / 100.0,
                distance_meters: f64::from(self.between(1, 30)) / 10.0,
                quality: u8::try_from(self.between(1, 3)).unwrap_or(2),
            });
        }
        points
    }
}

/// The scalar inputs of one `17/0A` page series.
struct DataPageSpec {
    start: u32,
    duration_seconds: u32,
    average_speed_tenths: u16,
    min_heart_rate: u8,
    max_heart_rate: u8,
    base_altitude_tenths: i32,
    elevation_gain_tenths: i32,
}

/// The scalar inputs of one workout, kept in a struct to avoid a very long argument list.
struct WorkoutParts {
    activity_type: u8,
    start: u32,
    duration_seconds: u32,
    distance_meters: u32,
    steps: u32,
    calories: u32,
    min_heart_rate: u8,
    max_heart_rate: u8,
    workout_load: u16,
    aerobic_effect_tenths: u16,
    anaerobic_effect_tenths: u8,
    max_met: u32,
    recovery_time_minutes: u16,
    elevation_gain_tenths: i32,
    elevation_loss_tenths: i32,
    base_altitude_tenths: i32,
    pace_splits: bool,
    spo2: bool,
    sections: bool,
    gps: bool,
    pdr_file_missing: bool,
}
