//! Limits how often passwords and 2FA codes can be guessed.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{AppResult, Error};

const MAX_FAILURES: usize = 10;
const WINDOW: Duration = Duration::from_secs(5 * 60);

/// Recent failures per key. In memory: a restart resets it, which is fine for this purpose.
#[derive(Default)]
pub struct Attempts(Mutex<HashMap<String, Vec<Instant>>>);

impl Attempts {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Vec<Instant>>) -> T) -> T {
        let mut failures = self.0.lock().unwrap_or_else(|e| e.into_inner());
        failures.retain(|_, times| {
            times.retain(|t| t.elapsed() < WINDOW);
            !times.is_empty()
        });
        f(&mut failures)
    }

    /// Count an attempt as failed up front, so that parallel requests cannot slip past the limit.
    /// Call [`Attempts::succeeded`] afterwards if it was right.
    pub fn begin(&self, key: &str) -> AppResult<()> {
        self.with(|failures| {
            let times = failures.entry(key.to_string()).or_default();
            if times.len() >= MAX_FAILURES {
                return Err(Error::TooManyRequests(
                    "Too many failed attempts. Try again in a few minutes.".into(),
                ));
            }
            times.push(Instant::now());
            Ok(())
        })
    }

    pub fn succeeded(&self, key: &str) {
        self.with(|failures| failures.remove(key));
    }
}
