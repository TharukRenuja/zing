use rand::Rng;
use std::time::{Duration, SystemTime};

/// Longest server-requested wait honoured, whatever the header says.
///
/// A `Retry-After` of a day would otherwise strand a task until `--max-time`
/// fires. Backoff stays in charge past this point.
pub const DEFAULT_MAX_SERVER_BACKOFF: Duration = Duration::from_secs(300);

static MAX_SERVER_BACKOFF_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(DEFAULT_MAX_SERVER_BACKOFF.as_millis() as u64);

/// Override the cap applied to `Retry-After`. Values of 0 are rejected and
/// leave the current cap unchanged, so a misconfigured "no wait" cannot
/// accidentally strand or hot-loop a transfer.
pub fn set_max_server_backoff(d: Duration) {
    let ms = d.as_millis() as u64;
    if ms > 0 {
        MAX_SERVER_BACKOFF_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
    }
}

fn max_server_backoff() -> Duration {
    Duration::from_millis(MAX_SERVER_BACKOFF_MS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Parse a `Retry-After` header value into a wait.
///
/// RFC 9110 allows a count of seconds or an HTTP-date, and both are honoured:
/// a server saying "come back at 12:00" should not be retried early just
/// because the date form went unparsed. Returns `None` when the value is
/// neither form, so the caller falls back to its own backoff.
///
/// `now` is passed in so the date form is testable.
pub fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds).min(max_server_backoff()));
    }
    let target = httpdate::parse_http_date(value).ok()?;
    // A date already in the past means retry now, not never.
    Some(target.duration_since(now).unwrap_or(Duration::ZERO))
}

/// The wait still owed to the server, given a deadline in epoch millis.
///
/// `0` means no instruction was recorded. The deadline is absolute so a later
/// 429 cannot shorten a wait an earlier one already imposed.
pub fn remaining_server_backoff(deadline_ms: u64, now: SystemTime) -> Duration {
    if deadline_ms == 0 {
        return Duration::ZERO;
    }
    let now_ms = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if deadline_ms <= now_ms {
        return Duration::ZERO;
    }
    Duration::from_millis(deadline_ms - now_ms).min(max_server_backoff())
}

/// Convert a wait into the absolute epoch-millis deadline used to store it.
pub fn server_backoff_deadline(wait: Duration) -> u64 {
    let now_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    now_ms.saturating_add(wait.as_millis() as u64)
}

pub struct RetryManager {
    max_retries: u32,
    base_delay: Duration,
    max_delay: Duration,
    attempt: u32,
}

impl RetryManager {
    pub fn new(max_retries: u32, base_delay: Duration, max_delay: Duration) -> Self {
        Self {
            max_retries,
            base_delay,
            max_delay,
            attempt: 0,
        }
    }

    /// Create a RetryManager with sensible defaults (5 retries, 500ms–10s backoff).
    pub fn with_defaults() -> Self {
        Self::new(
            crate::constants::RETRY_COUNT,
            Duration::from_millis(crate::constants::RETRY_BACKOFF_MIN_MS),
            Duration::from_millis(crate::constants::RETRY_BACKOFF_MAX_MS),
        )
    }

    pub fn next_delay(&mut self) -> Option<Duration> {
        if self.attempt >= self.max_retries {
            return None;
        }
        self.attempt += 1;

        let exp = self.base_delay.as_millis() as f64 * 2f64.powi(self.attempt as i32 - 1);
        let delay = exp.min(self.max_delay.as_millis() as f64);

        let jitter = 1.0 + (rand::thread_rng().gen_range(0.0..1.0) * 0.2 - 0.1);
        let jittered = delay * jitter;

        Some(Duration::from_millis(jittered as u64))
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_accepts_delta_seconds() {
        let now = SystemTime::UNIX_EPOCH;
        assert_eq!(
            parse_retry_after("120", now),
            Some(Duration::from_secs(120))
        );
        assert_eq!(
            parse_retry_after("  30 ", now),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn retry_after_accepts_an_http_date() {
        // Without the date form a server saying "come back at 12:00" would be
        // retried immediately, which is the thing the header exists to prevent.
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let wait = parse_retry_after("Sun, 06 Nov 2044 08:49:37 GMT", now)
            .expect("an RFC 9110 HTTP-date should parse");
        assert!(
            wait > Duration::ZERO,
            "a future date should yield a positive wait, got {wait:?}"
        );
    }

    #[test]
    fn retry_after_ignores_a_date_already_past() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", now),
            Some(Duration::ZERO),
            "a past date means retry now, not never"
        );
    }

    #[test]
    fn retry_after_rejects_nonsense() {
        let now = SystemTime::UNIX_EPOCH;
        assert_eq!(parse_retry_after("", now), None);
        assert_eq!(parse_retry_after("soon", now), None);
    }

    #[test]
    fn an_absurd_retry_after_is_capped() {
        // A hostile or broken server must not be able to strand a task.
        let now = SystemTime::UNIX_EPOCH;
        assert_eq!(
            parse_retry_after("86400", now),
            Some(max_server_backoff()),
            "a day should be clamped, not obeyed"
        );
    }

    #[test]
    fn a_deadline_in_the_past_owes_nothing() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000);
        assert_eq!(remaining_server_backoff(0, now), Duration::ZERO);
        assert_eq!(
            remaining_server_backoff(1_000_000, now),
            Duration::ZERO,
            "an expired deadline owes no wait"
        );
    }

    #[test]
    fn a_live_deadline_owes_the_remainder() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000);
        assert_eq!(
            remaining_server_backoff(2_500_000, now),
            Duration::from_millis(500_000).min(max_server_backoff())
        );
    }

    #[test]
    fn a_deadline_beyond_the_cap_is_clamped() {
        // The cap applies to the wait actually taken, not just to what a header
        // is parsed into, so a long deadline cannot outlive the cap.
        let now = SystemTime::UNIX_EPOCH;
        let far = server_backoff_deadline(Duration::from_secs(10_000));
        assert_eq!(
            remaining_server_backoff(far, now),
            DEFAULT_MAX_SERVER_BACKOFF
        );
    }

    #[test]
    fn test_retry_basic_backoff() {
        let mut rm = RetryManager::new(3, Duration::from_millis(100), Duration::from_secs(10));
        let d1 = rm.next_delay().unwrap();
        assert!(
            d1 >= Duration::from_millis(90),
            "first delay too short: {d1:?}"
        );
        assert!(
            d1 <= Duration::from_millis(110),
            "first delay too long: {d1:?}"
        );

        let d2 = rm.next_delay().unwrap();
        assert!(
            d2 >= Duration::from_millis(180),
            "second delay too short: {d2:?}"
        );

        let d3 = rm.next_delay().unwrap();
        assert!(
            d3 >= Duration::from_millis(360),
            "third delay too short: {d3:?}"
        );
    }

    #[test]
    fn test_retry_exhausted() {
        let mut rm = RetryManager::new(2, Duration::from_millis(10), Duration::from_secs(1));
        assert!(rm.next_delay().is_some());
        assert!(rm.next_delay().is_some());
        assert!(rm.next_delay().is_none());
    }

    #[test]
    fn test_retry_max_delay_cap() {
        let mut rm =
            RetryManager::new(10, Duration::from_millis(1000), Duration::from_millis(3000));
        for _ in 0..10 {
            let d = rm.next_delay().unwrap();
            assert!(
                d <= Duration::from_millis(3300),
                "delay exceeded max: {d:?}"
            );
        }
    }

    #[test]
    fn test_retry_reset() {
        let mut rm = RetryManager::new(3, Duration::from_millis(10), Duration::from_secs(1));
        rm.next_delay();
        rm.next_delay();
        assert_eq!(rm.attempt(), 2);
        rm.reset();
        assert_eq!(rm.attempt(), 0);
        assert!(rm.next_delay().is_some());
    }

    #[test]
    fn test_retry_jitter_variation() {
        let mut delays = Vec::new();
        for _ in 0..10 {
            let mut rm = RetryManager::new(3, Duration::from_millis(100), Duration::from_secs(1));
            delays.push(rm.next_delay().unwrap());
        }
        // With jitter, delays should not all be identical
        let all_same = delays.iter().all(|d| *d == delays[0]);
        assert!(!all_same, "jitter should produce variation: {delays:?}");
    }
}
