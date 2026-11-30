use super::support::*;
use crate::queries::*;
use crate::time;

#[test]
fn a_dictionary_night_is_the_latest_sleep_when_basic_records_are_daytime_states() {
    let (directory, database) = database_with_daytime_states();
    let cache = AreaCache::new(directory.path(), DEVICE);
    let today = time::local_date(time::now_utc().timestamp());
    let night_date = time::shift_day(&today, -120).expect("date");
    write_dictionary_night(&cache, &night_date);

    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(
        nights.len(),
        1,
        "the daytime states are not nights: {nights:?}"
    );
    assert_eq!(nights[0].date, night_date);
    assert_eq!(nights[0].source, "dictionary");
    let labels: Vec<&str> = nights[0]
        .stages
        .iter()
        .map(|stage| stage.label.as_str())
        .collect();
    assert_eq!(labels, vec!["Light", "REM", "Deep", "Awake", "Nap"]);

    // Today's panel falls back to that night and keeps its date, months old or not.
    let summary = day_summary(&database, &cache, DEVICE, &today).expect("day");
    let sleep = summary.sleep.expect("the latest real night");
    assert_eq!(sleep.date, night_date);
    assert_eq!(sleep.score, Some(80));
}
