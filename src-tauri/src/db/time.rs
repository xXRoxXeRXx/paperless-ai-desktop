//! Timestamps in the database are Unix milliseconds (UTC).

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch, now.
pub fn now_ms() -> i64 {
    to_ms(SystemTime::now())
}

/// Milliseconds since the Unix epoch for `time` (negative before 1970).
pub fn to_ms(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn converts_both_sides_of_the_epoch() {
        assert_eq!(to_ms(UNIX_EPOCH + Duration::from_millis(1_500)), 1_500);
        assert_eq!(to_ms(UNIX_EPOCH - Duration::from_millis(2_000)), -2_000);
        assert!(now_ms() > 1_700_000_000_000);
    }
}
