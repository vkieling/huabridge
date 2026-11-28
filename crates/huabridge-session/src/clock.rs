//! Injectable clock for deadlines and fetch windows.

use chrono::{DateTime, Utc};

/// Source of the current time.
///
/// Port of `HuaweiClock` (`macos/Sources/HuaweiWatchCore/HuaweiCommandSession.swift`). Deadlines
/// use an instant internally; this trait provides the wall-clock value the fetch windows and the
/// store need. Tests substitute a manual clock.
pub trait Clock: Send + Sync {
    /// Current wall-clock time in UTC.
    fn now(&self) -> DateTime<Utc>;
}

/// Clock backed by the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_clock_returns_a_sane_timestamp() {
        let now = SystemClock.now();
        assert!(now.timestamp() > 1_600_000_000);
    }
}
