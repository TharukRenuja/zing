use super::*;

pub(super) fn styled_log_line(text: &str) -> Line<'static> {
    let clean = clean_log_line(text);
    let (color, modifier) = if clean.starts_with("ERROR") {
        (Color::Red, Modifier::BOLD)
    } else if clean.starts_with("WARN") {
        (Color::Yellow, Modifier::empty())
    } else if clean.starts_with("DEBUG") || clean.starts_with("TRACE") {
        (Color::DarkGray, Modifier::empty())
    } else {
        (Color::Gray, Modifier::empty())
    };
    Line::styled(clean, Style::default().fg(color).add_modifier(modifier))
}

/// Remove ANSI escape sequences, the leading RFC3339 timestamp, and the
/// `target:` module path from a tracing log line. The subscriber emits
/// `compact()` formatted lines such as
/// `2026-08-01T12:34:56.123456Z  INFO zing_core::downloader: Probe: ...`;
/// in the TUI the timestamp, color codes, and module path are noise that eat
/// horizontal space, so we reduce this to `INFO: Probe: ...`.
fn clean_log_line(text: &str) -> String {
    let without_ansi = strip_ansi(text);
    let level_start = ["DEBUG", "INFO", "WARN", "ERROR", "TRACE"]
        .iter()
        .filter_map(|level| without_ansi.find(level))
        .min();
    let Some(idx) = level_start else {
        return without_ansi;
    };
    let rest = &without_ansi[idx..];
    // Cut at the first ": " which separates the module target from the
    // message (e.g. "INFO zing_core::downloader: Probe: ..." -> "INFO Probe: ...").
    if let Some(colon) = rest.find(": ") {
        let level_end = rest
            .find(' ')
            .or_else(|| rest.find(':'))
            .unwrap_or(rest.len());
        let level = &rest[..level_end];
        let message = rest[colon + 2..].trim_start();
        format!("{level}: {message}")
    } else {
        rest.to_string()
    }
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn render_logs(frame: &mut Frame, area: Rect, logs: &[String], scroll: usize) {
    let height = area.height as usize;
    let end = logs
        .len()
        .saturating_sub(scroll.min(logs.len().saturating_sub(height)));
    let start = end.saturating_sub(height);
    let lines = logs[start..end]
        .iter()
        .map(|line| styled_log_line(line))
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_log_line_strips_ansi_timestamp_and_target() {
        // Raw compact()-formatted line with ANSI colors and timestamp.
        let raw = "\u{1b}[2m2026-08-01T12:34:56.123456Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \u{1b}[2mzing_core::downloader\u{1b}[0m\u{1b}[2m:\u{1b}[0m Probe: https://example.com/file.bin";
        assert_eq!(
            clean_log_line(raw),
            "INFO: Probe: https://example.com/file.bin"
        );
    }

    #[test]
    fn clean_log_line_handles_message_with_colon() {
        // The message itself contains ": " — only the target separator is cut.
        let raw = "2026-08-01T12:00:00.000000Z  WARN zing_core::downloader: Conn 1: retrying...";
        assert_eq!(clean_log_line(raw), "WARN: Conn 1: retrying...");
    }

    #[test]
    fn clean_log_line_without_target_keeps_rest() {
        // No ": " separator (no module target) — keep the whole tail.
        let raw = "2026-08-01T12:00:00.000000Z  INFO message without target";
        assert_eq!(clean_log_line(raw), "INFO message without target");
    }

    #[test]
    fn unicode_messages_survive_ansi_cleanup() {
        assert_eq!(
            clean_log_line("\u{1b}[31mERROR zing: café 下载\u{1b}[0m"),
            "ERROR: café 下载"
        );
    }

    #[test]
    fn clean_log_line_no_level_returns_raw() {
        let raw = "some bare line without level";
        assert_eq!(clean_log_line(raw), "some bare line without level");
    }

    #[test]
    fn clean_log_line_errors_and_debug_levels() {
        let err = "2026-08-01T12:00:00.000000Z ERROR zing_core::downloader: boom";
        assert_eq!(clean_log_line(err), "ERROR: boom");
        let dbg = "2026-08-01T12:00:00.000000Z DEBUG zing_core::downloader: trace point";
        assert_eq!(clean_log_line(dbg), "DEBUG: trace point");
    }
}
