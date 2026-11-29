//! Injectable clock for deadlines and fetch windows.

use chrono::{DateTime, Utc};

/// Source of the current time.
///
/// Deadlines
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
