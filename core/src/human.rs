/// Format a byte count in a human-readable form (e.g. "16.0 MB").
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    if bytes == 0 {
        return "0 B".to_string();
    }
    let mut b = bytes as f64;
    let mut unit = 0;
    while b >= 1024.0 && unit < UNITS.len() - 1 {
        b /= 1024.0;
        unit += 1;
    }
    format!("{:.1} {}", b, UNITS[unit])
}

/// Format a speed in bytes/second (e.g. "5.0 MB/s").
pub fn human_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", human_bytes(bytes_per_sec))
}

/// Binary units shared by interactive interfaces and CLI progress summaries.
pub fn binary_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", units[unit])
}
pub fn binary_speed(bytes: u64) -> String {
    format!("{}/s", binary_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_units_match_progress_and_preserve_byte_counts() {
        assert_eq!(binary_bytes(0), "0 B");
        assert_eq!(binary_bytes(1023), "1023 B");
        assert_eq!(binary_bytes(1024), "1.00 KiB");
        assert_eq!(binary_bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(binary_speed(1024), "1.00 KiB/s");
    }

    #[test]
    fn test_human_bytes() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(512), "512.0 B");
        assert_eq!(human_bytes(1024), "1.0 KB");
        assert_eq!(human_bytes(16 * 1024 * 1024), "16.0 MB");
        assert_eq!(human_bytes(1024 * 1024 * 1024), "1.0 GB");
    }

    #[test]
    fn test_human_speed() {
        assert_eq!(human_speed(0), "0 B/s");
        assert_eq!(human_speed(512), "512.0 B/s");
        assert_eq!(human_speed(5 * 1024 * 1024), "5.0 MB/s");
        assert_eq!(human_speed(2 * 1024 * 1024 * 1024), "2.0 GB/s");
    }
}
