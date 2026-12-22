use super::*;

pub(super) fn styled_log_line(text: &str) -> Line<'static> {
    let clean = clean_log_line(text);
    let level = ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"]
        .into_iter()
        .find(|level| {
            clean
                .strip_prefix(level)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', ' ']))
        });
    let Some(level) = level else {
        return Line::from(clean);
    };
    let color = match level {
        "ERROR" => Color::Red,
        "WARN" => Color::Yellow,
        "INFO" => Color::Cyan,
        _ => Color::Gray,
    };
    Line::from(vec![
        Span::styled(
            level.to_owned(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(clean[level.len()..].to_owned()),
    ])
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
    let level_end = rest.find([' ', ':']).unwrap_or(rest.len());
    if rest[level_end..].starts_with(':') {
        return rest.to_owned();
    }
    // Cut at the first ": " which separates the module target from the
    // message (e.g. "INFO zing_core::downloader: Probe: ..." -> "INFO Probe: ...").
    if let Some(colon) = rest.find(": ") {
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

/// Wrap styled graphemes rather than bytes, retaining severity colors and wide characters.
pub(super) fn wrapped_logs(logs: &[String], width: u16) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for log in logs {
        for text in log.lines() {
            let line = styled_log_line(text);
            let mut row = Vec::new();
            let mut used = 0;
            for glyph in line.styled_graphemes(Style::default()) {
                let size = Span::raw(glyph.symbol).width();
                if used + size > width as usize && !row.is_empty() {
                    rows.push(Line::from(std::mem::take(&mut row)));
                    used = 0;
                }
                row.push(Span::styled(glyph.symbol.to_owned(), glyph.style));
                used += size;
            }
            rows.push(Line::from(row));
        }
    }
    rows
}

pub(super) fn render_logs(frame: &mut Frame, area: Rect, logs: &[String], scroll: usize) -> usize {
    let height = area.height as usize;
    // Most frames need only the newest few rows, even with a full log buffer.
    let mut rows = logs
        .iter()
        .rev()
        .flat_map(|log| {
            wrapped_logs(std::slice::from_ref(log), area.width)
                .into_iter()
                .rev()
        })
        .take(height.saturating_add(scroll))
        .collect::<Vec<_>>();
    let effective_scroll = scroll.min(rows.len().saturating_sub(height));
    rows.reverse();
    frame.render_widget(
        Paragraph::new(rows.into_iter().take(height).collect::<Vec<_>>()),
        area,
    );
    effective_scroll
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

#[cfg(test)]
mod rendering_tests {
    use super::*;
    #[test]
    fn levels_are_colored_while_messages_keep_terminal_foreground() {
        for (level, color) in [
            ("INFO", Color::Cyan),
            ("WARN", Color::Yellow),
            ("ERROR", Color::Red),
            ("DEBUG", Color::Gray),
            ("TRACE", Color::Gray),
        ] {
            let line = styled_log_line(&format!("{level}: message: details"));
            assert_eq!(line.spans[0].content, level);
            assert_eq!(line.spans[0].style.fg, Some(color));
            assert_eq!(line.spans[1].content, ": message: details");
            assert_eq!(line.spans[1].style.fg, None);
        }
    }
    #[test]
    fn wrapping_preserves_unicode_and_the_entire_message() {
        let text = "INFO: café 下载 👩‍💻 abcdefghijklmnopqrstuvwxyz";
        let rows = wrapped_logs(&[text.into()], 12);
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|r| r.width() <= 12));
        let joined = rows
            .iter()
            .flat_map(|r| r.spans.iter().map(|s| s.content.as_ref()))
            .collect::<String>();
        assert_eq!(joined, text);
    }
}
