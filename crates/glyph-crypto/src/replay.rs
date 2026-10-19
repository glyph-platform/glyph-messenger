pub use iroh_p2p_core::ReplayFilter;
pub use iroh_p2p_core::replay::{
    DEFAULT_CAPACITY, DEFAULT_MAX_CLOCK_SKEW_MS, DEFAULT_MAX_FUTURE_SKEW_MS,
    DEFAULT_MAX_PAST_AGE_MS,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CryptoError;
    use std::time::{SystemTime, UNIX_EPOCH};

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
        let res = filter.check_and_record(now, &nonce).map_err(CryptoError::from);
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
            filter.check_and_record(time_2hr_ago, &nonce_2hr_ago).map_err(CryptoError::from),
            Err(CryptoError::ReplayDetected(_))
        ));

        // 35 days in past (exceeds default 30 days max past age)
        let nonce_too_old = [56u8; 16];
        let time_too_old = now.saturating_sub(35 * 24 * 3600 * 1000);
        assert!(matches!(
            filter.check_and_record(time_too_old, &nonce_too_old).map_err(CryptoError::from),
            Err(CryptoError::TimestampSkew(_, _))
        ));

        // 10 minutes in future (exceeds 5 min future skew)
        let nonce_future = [57u8; 16];
        let time_future = now + 10 * 60 * 1000;
        assert!(matches!(
            filter.check_and_record(time_future, &nonce_future).map_err(CryptoError::from),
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
        let res = filter.check_and_record(old_time, &nonce1).map_err(CryptoError::from);
        assert!(matches!(res, Err(CryptoError::TimestampSkew(_, _))));

        // 10 minutes in future (exceeds 5 min max skew)
        let future_time = now + 10 * 60 * 1000;
        let res = filter.check_and_record(future_time, &nonce2).map_err(CryptoError::from);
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
        assert!(matches!(
            filter.check_and_record(now, &n2).map_err(CryptoError::from),
            Err(CryptoError::ReplayDetected(_))
        ));
        assert!(matches!(
            filter.check_and_record(now, &n3).map_err(CryptoError::from),
            Err(CryptoError::ReplayDetected(_))
        ));
        // n1 was evicted due to capacity
        assert!(filter.check_and_record(now, &n1).is_ok());
    }
}
