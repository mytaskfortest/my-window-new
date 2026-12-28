//! Replaces the one-time password once it has been on screen for too long.
//!
//! The server already replaces it as soon as it lets someone in; this covers a password that
//! was read out or sent to someone and never used.

use hbb_common::{log, password_security as password};
use std::{
    sync::Once,
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(30 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(15);

struct Tracker {
    password: String,
    since: Instant,
}

impl Tracker {
    fn new(password: String, now: Instant) -> Self {
        Self {
            password,
            since: now,
        }
    }

    /// Whether `current` has been in use for `LIFETIME`. A changed password starts over.
    fn is_expired(&mut self, current: &str, now: Instant) -> bool {
        if self.password != current {
            *self = Self::new(current.to_owned(), now);
            return false;
        }
        now.duration_since(self.since) >= LIFETIME
    }
}

/// Runs in the process that owns the password, i.e. the server.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("temp-password-expiry".into())
            .spawn(|| {
                let mut tracker = Tracker::new(password::temporary_password(), Instant::now());
                loop {
                    std::thread::sleep(CHECK_INTERVAL);
                    if tracker.is_expired(&password::temporary_password(), Instant::now()) {
                        password::update_temporary_password();
                        log::info!("One-time password expired and was replaced");
                    }
                }
            });
        if let Err(err) = spawned {
            log::error!("Failed to start one-time password expiry: {err}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_only_after_lifetime() {
        let t0 = Instant::now();
        let mut tracker = Tracker::new("a".into(), t0);
        assert!(!tracker.is_expired("a", t0 + LIFETIME - Duration::from_secs(1)));
        assert!(tracker.is_expired("a", t0 + LIFETIME));
    }

    #[test]
    fn a_new_password_gets_a_full_lifetime() {
        let t0 = Instant::now();
        let mut tracker = Tracker::new("a".into(), t0);
        assert!(!tracker.is_expired("b", t0 + LIFETIME));
        assert!(!tracker.is_expired("b", t0 + LIFETIME + Duration::from_secs(60)));
        assert!(tracker.is_expired("b", t0 + LIFETIME * 2));
    }
}
