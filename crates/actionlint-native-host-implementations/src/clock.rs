use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

pub trait Clock {
    fn now(&self) -> SystemTime;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

pub fn today_in_utc(clock: &impl Clock) -> CalendarDate {
    let seconds = clock
        .now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    CalendarDate::from_days_since_unix_epoch(
        i64::try_from(seconds / SECONDS_PER_DAY).unwrap_or(i64::MAX),
    )
}
