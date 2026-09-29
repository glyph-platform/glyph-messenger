use parking_lot::Mutex;
use std::collections::{HashSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{CryptoError, Result};

pub const DEFAULT_MAX_CLOCK_SKEW_MS: u64 = 5 * 60 * 1000; // 5 minutes
pub const DEFAULT_CAPACITY: usize = 20_000;

#[derive(Debug)]
pub struct ReplayFilter {
    inner: Mutex<ReplayInner>,
    max_skew_ms: u64,
}

#[derive(Debug)]
struct ReplayInner {
    seen: HashSet<[u8; 16]>,
    queue: VecDeque<(u64, [u8; 16])>,
    capacity: usize,
}

impl Default for ReplayFilter {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CLOCK_SKEW_MS, DEFAULT_CAPACITY)
    }
}

impl ReplayFilter {
    pub fn new(max_skew_ms: u64, capacity: usize) -> Self {
        Self {
            inner: Mutex::new(ReplayInner {
                seen: HashSet::with_capacity(capacity.min(4096)),
                queue: VecDeque::with_capacity(capacity.min(4096)),
                capacity,
            }),
            max_skew_ms,
        }
    }

    /// Check if timestamp is within bounds and nonce is fresh.
    /// If valid, records the nonce and returns Ok(()).
    pub fn check_and_record(&self, timestamp_ms: u64, nonce: &[u8; 16]) -> Result<()> {
        let now =
            SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);

        // Allow tolerance for clock skew in past and future
        if timestamp_ms.saturating_add(self.max_skew_ms) < now {
            return Err(CryptoError::TimestampSkew(timestamp_ms, now));
        }
        if timestamp_ms > now.saturating_add(self.max_skew_ms) {
            return Err(CryptoError::TimestampSkew(timestamp_ms, now));
        }

        let mut inner = self.inner.lock();

        if inner.seen.contains(nonce) {
            return Err(CryptoError::ReplayDetected(*nonce));
        }

        // Prune old entries past the skew window
        let cutoff = now.saturating_sub(self.max_skew_ms);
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
    fn test_replay_filter_rejects_expired_and_future_timestamps() {
        let filter = ReplayFilter::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        let nonce1 = [10u8; 16];
        let nonce2 = [11u8; 16];

        // 10 minutes in past (exceeds 5 min max skew)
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
        let filter = ReplayFilter::new(60_000, 2);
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
