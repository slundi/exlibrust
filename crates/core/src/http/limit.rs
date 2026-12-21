//! Per-provider rate limiting: requests to one provider are spaced by its
//! interval, and a provider asking to slow down holds back every request
//! made to it, not only the one it refused.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Hands out request slots at least `interval` apart.
#[derive(Debug)]
pub(super) struct RateLimiter {
    interval: Duration,
    /// Earliest start of the next request.
    next: Mutex<Option<Instant>>,
}

impl RateLimiter {
    pub(super) const fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: Mutex::new(None),
        }
    }

    /// Waits for the next free slot.
    pub(super) async fn wait(&self) {
        let delay = self.reserve(Instant::now());
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }

    /// Takes the next slot at or after `now`; returns how long to wait for it.
    pub(super) fn reserve(&self, now: Instant) -> Duration {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let start = next.map_or(now, |next| next.max(now));
        *next = Some(start + self.interval);
        start - now
    }

    /// No request starts before `delay` from `now` (a 429 or `Retry-After`).
    pub(super) fn hold(&self, now: Instant, delay: Duration) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let until = now + delay;
        *next = Some(next.map_or(until, |next| next.max(until)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn test_requests_are_spaced_by_the_interval() {
        let limiter = RateLimiter::new(SECOND);
        let now = Instant::now();
        assert_eq!(limiter.reserve(now), Duration::ZERO);
        assert_eq!(limiter.reserve(now), SECOND);
        assert_eq!(limiter.reserve(now), 2 * SECOND);
        // Once the queue has drained, the next request goes at once.
        assert_eq!(limiter.reserve(now + 10 * SECOND), Duration::ZERO);
    }

    #[test]
    fn test_hold_delays_every_following_request() {
        let limiter = RateLimiter::new(Duration::ZERO);
        let now = Instant::now();
        limiter.hold(now, 5 * SECOND);
        assert_eq!(limiter.reserve(now), 5 * SECOND);
        assert_eq!(limiter.reserve(now + SECOND), 4 * SECOND);
        // A shorter hold does not cut an earlier one.
        limiter.hold(now, SECOND);
        assert_eq!(limiter.reserve(now), 5 * SECOND);
    }

    #[tokio::test]
    async fn test_wait_sleeps_until_the_slot() {
        let limiter = RateLimiter::new(Duration::from_millis(20));
        let start = Instant::now();
        limiter.wait().await;
        limiter.wait().await;
        assert!(start.elapsed() >= Duration::from_millis(20));
    }
}
