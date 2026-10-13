use parking_lot::Mutex;
use std::collections::{HashSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{CryptoError, Result};

pub const DEFAULT_MAX_FUTURE_SKEW_MS: u64 = 5 * 60 * 1000; // 5 minutes
pub const DEFAULT_MAX_PAST_AGE_MS: u64 = 30 * 24 * 60 * 60 * 1000; // 30 days for offline/queued messages
pub const DEFAULT_MAX_CLOCK_SKEW_MS: u64 = DEFAULT_MAX_FUTURE_SKEW_MS;
pub const DEFAULT_CAPACITY: usize = 50_000;

#[derive(Debug)]
pub struct ReplayFilter {
    inner: Mutex<ReplayInner>,
    max_past_age_ms: u64,
    max_future_skew_ms: u64,
}

#[derive(Debug)]
struct ReplayInner {
    seen: HashSet<[u8; 16]>,
    queue: VecDeque<(u64, [u8; 16])>,
    capacity: usize,
}

impl Default for ReplayFilter {
    fn default() -> Self {
        Self::with_past_and_future(
            DEFAULT_MAX_PAST_AGE_MS,
            DEFAULT_MAX_FUTURE_SKEW_MS,
            DEFAULT_CAPACITY,
        )
    }
}

impl ReplayFilter {
    /// Creates a filter with custom past age tolerance (e.g. for offline messages) and default 5-minute future clock skew.
    pub fn new(max_past_age_ms: u64, capacity: usize) -> Self {
        Self::with_past_and_future(max_past_age_ms, DEFAULT_MAX_FUTURE_SKEW_MS, capacity)
    }

    /// Creates a strict filter where past and future skew limits are identical (e.g. for real-time signaling).
    pub fn new_strict(max_skew_ms: u64, capacity: usize) -> Self {
        Self::with_past_and_future(max_skew_ms, max_skew_ms, capacity)
    }

    pub fn with_past_and_future(
        max_past_age_ms: u64,
        max_future_skew_ms: u64,
        capacity: usize,
    ) -> Self {
        Self {
            inner: Mutex::new(ReplayInner {
                seen: HashSet::with_capacity(capacity.min(4096)),
                queue: VecDeque::with_capacity(capacity.min(4096)),
                capacity,
            }),
            max_past_age_ms,
            max_future_skew_ms,
        }
    }

    /// Check if timestamp is within bounds and nonce is fresh.
    /// If valid, records the nonce and returns Ok(()).
    pub fn check_and_record(&self, timestamp_ms: u64, nonce: &[u8; 16]) -> Result<()> {
        let now =
            SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);

        // Allow tolerance for offline messages in past, and clock drift in future
        if timestamp_ms.saturating_add(self.max_past_age_ms) < now {
            return Err(CryptoError::TimestampSkew(timestamp_ms, now));
        }
        if timestamp_ms > now.saturating_add(self.max_future_skew_ms) {
            return Err(CryptoError::TimestampSkew(timestamp_ms, now));
        }

        let mut inner = self.inner.lock();

        if inner.seen.contains(nonce) {
            return Err(CryptoError::ReplayDetected(*nonce));
        }

        // Prune old entries past the past age window or when exceeding capacity
        let cutoff = now.saturating_sub(self.max_past_age_ms);
        while let Some(&(ts, old_nonce)) = inner.queue.front() {
            if ts < cutoff || inner.queue.len() >= inner.capacity {
                inner.queue.pop_front();
                inner.seen.remove(&old_nonce);
            } else {
                break;
            }
        }

        inner.seen.insert(*nonce);
        inner.queue.push_back((timestamp_ms, *nonce));

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_replay_filter_fresh_nonce() {
        let filter = ReplayFilter::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let nonce1 = [1u8; 16];
        let nonce2 = [2u8; 16];

        assert!(filter.check_and_record(now, &nonce1).is_ok());
        assert!(filter.check_and_record(now, &nonce2).is_ok());
    }

    #[test]
    fn test_replay_filter_detects_replay() {
        let filter = ReplayFilter::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let nonce = [42u8; 16];

        assert!(filter.check_and_record(now, &nonce).is_ok());
        let res = filter.check_and_record(now, &nonce);
        assert!(matches!(res, Err(CryptoError::ReplayDetected(_))));
    }

    #[test]
    fn test_replay_filter_accepts_offline_messages_within_past_window() {
        let filter = ReplayFilter::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let nonce_2hr_ago = [55u8; 16];
        // 2 hours in the past
        let time_2hr_ago = now.saturating_sub(2 * 3600 * 1000);
        assert!(filter.check_and_record(time_2hr_ago, &nonce_2hr_ago).is_ok());

        // Replay of the same offline message must be detected and rejected
        assert!(matches!(
            filter.check_and_record(time_2hr_ago, &nonce_2hr_ago),
            Err(CryptoError::ReplayDetected(_))
        ));

        // 35 days in past (exceeds default 30 days max past age)
        let nonce_too_old = [56u8; 16];
        let time_too_old = now.saturating_sub(35 * 24 * 3600 * 1000);
        assert!(matches!(
            filter.check_and_record(time_too_old, &nonce_too_old),
            Err(CryptoError::TimestampSkew(_, _))
        ));

        // 10 minutes in future (exceeds 5 min future skew)
        let nonce_future = [57u8; 16];
        let time_future = now + 10 * 60 * 1000;
        assert!(matches!(
            filter.check_and_record(time_future, &nonce_future),
            Err(CryptoError::TimestampSkew(_, _))
        ));
    }

    #[test]
    fn test_replay_filter_rejects_expired_and_future_timestamps() {
        let filter = ReplayFilter::new_strict(5 * 60 * 1000, 20_000);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let nonce1 = [10u8; 16];
        let nonce2 = [11u8; 16];

        // 10 minutes in past (exceeds 5 min max skew in strict mode)
        let old_time = now.saturating_sub(10 * 60 * 1000);
        let res = filter.check_and_record(old_time, &nonce1);
        assert!(matches!(res, Err(CryptoError::TimestampSkew(_, _))));

        // 10 minutes in future (exceeds 5 min max skew)
        let future_time = now + 10 * 60 * 1000;
        let res = filter.check_and_record(future_time, &nonce2);
        assert!(matches!(res, Err(CryptoError::TimestampSkew(_, _))));
    }

    #[test]
    fn test_replay_filter_capacity_pruning() {
        let filter = ReplayFilter::new_strict(60_000, 2);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let n1 = [1u8; 16];
        let n2 = [2u8; 16];
        let n3 = [3u8; 16];

        assert!(filter.check_and_record(now, &n1).is_ok());
        assert!(filter.check_and_record(now, &n2).is_ok());
        // Capacity is 2; inserting 3rd should evict n1
        assert!(filter.check_and_record(now, &n3).is_ok());

        // n2 and n3 are still present
        assert!(matches!(filter.check_and_record(now, &n2), Err(CryptoError::ReplayDetected(_))));
        assert!(matches!(filter.check_and_record(now, &n3), Err(CryptoError::ReplayDetected(_))));
        // n1 was evicted due to capacity
        assert!(filter.check_and_record(now, &n1).is_ok());
    }
}
