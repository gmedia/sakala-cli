//! Time, behind a trait so following and retrying can be tested without waiting.

use std::time::Duration;

use jiff::Timestamp;

pub trait Clock {
    fn now(&self) -> Timestamp;
    fn sleep(&self, duration: Duration);

    /// How long a request may take before the user is told that it is still
    /// going on. In real time, unlike the rest: the request is real too.
    fn patience_with_a_request(&self) -> Duration {
        Duration::from_secs(5)
    }
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}
