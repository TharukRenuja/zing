//! Human download output. Status colors carry meaning; file names stay neutral.
use std::{io::IsTerminal, time::Duration};
#[derive(Clone, Copy)]
pub enum Role {
    Accent,
    Success,
    Warning,
    Error,
    Muted,
    Bold,
}
pub fn colors_enabled() -> bool {
    std::io::stderr().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}
pub fn configure_colors() {
    let enabled = colors_enabled();
    console::set_colors_enabled(enabled);
    console::set_colors_enabled_stderr(enabled);
}
fn styled(text: &str, role: Role, color: bool) -> String {
    let style = match role {
        Role::Accent => console::Style::new().cyan(),
        Role::Success => console::Style::new().green(),
        Role::Warning => console::Style::new().yellow(),
        Role::Error => console::Style::new().red(),
        Role::Muted => console::Style::new().dim(),
        Role::Bold => console::Style::new().bold(),
    };
    style.force_styling(color).apply_to(text).to_string()
}
pub fn paint(text: &str, role: Role) -> String {
    styled(text, role, colors_enabled())
}
pub fn paint_stdout(text: &str, role: Role) -> String {
    styled(
        text,
        role,
        colors_enabled() && std::io::stdout().is_terminal(),
    )
}
pub fn bytes(value: u64) -> String {
    indicatif::HumanBytes(value).to_string()
}
pub fn speed(value: u64) -> String {
    format!("{}/s", bytes(value))
}
pub fn duration(value: Duration) -> String {
    if value.as_secs() < 60 {
        format!("{:.1}s", value.as_secs_f64())
    } else {
        format!("{}m{:02}s", value.as_secs() / 60, value.as_secs() % 60)
    }
}
pub fn completion(
    filename: &str,
    size: u64,
    elapsed: Duration,
    verified: Option<bool>,
) -> Vec<String> {
    let success = verified != Some(false);
    let status = paint(
        if success {
            "✓ Complete"
        } else {
            "✗ Failed"
        },
        if success { Role::Success } else { Role::Error },
    );
    let average = if elapsed.as_secs_f64() > 0.0 {
        (size as f64 / elapsed.as_secs_f64()) as u64
    } else {
        0
    };
    let separator = paint(" · ", Role::Muted);
    let mut lines = vec![format!(
        "{status} {} {} {}{separator}{}{separator}{} {}",
        paint(filename, Role::Bold),
        paint("—", Role::Muted),
        bytes(size),
        duration(elapsed),
        paint("avg", Role::Muted),
        speed(average)
    )];
    if let Some(ok) = verified {
        lines.push(format!(
            "  {}",
            paint(
                if ok {
                    "Checksum: OK"
                } else {
                    "Checksum: MISMATCH"
                },
                if ok { Role::Success } else { Role::Error }
            )
        ));
    }
    lines
}
pub fn paused(filename: &str, downloaded: u64, total: Option<u64>) -> String {
    let width = crate::progress::terminal_width();
    let progress = match total.filter(|n| *n > 0) {
        Some(total) if width < 60 => format!("{:.1}%", downloaded as f64 / total as f64 * 100.0),
        Some(total) => format!(
            "{} / {} · {:.1}%",
            bytes(downloaded),
            bytes(total),
            downloaded as f64 / total as f64 * 100.0
        ),
        None => bytes(downloaded),
    };
    let suffix = format!(" — {progress}");
    let label = "⏸ Paused ";
    let budget = width.saturating_sub(
        console::measure_text_width(label) + console::measure_text_width(&suffix) + 1,
    );
    format!(
        "{} {}{suffix}",
        paint("⏸ Paused", Role::Warning),
        paint(
            &crate::progress::truncate_name(crate::progress::base_name(filename), budget),
            Role::Bold
        )
    )
}
pub fn failure(message: &str) -> String {
    format!("{} {message}", paint("✗ Failed", Role::Error))
}

pub fn not_started(filename: &str) -> String {
    let label = url::Url::parse(filename)
        .ok()
        .map(|url| format!("{}{}", url.authority(), url.path()))
        .unwrap_or_else(|| crate::progress::base_name(filename).to_owned());
    let suffix = " — cancelled while queued";
    let budget = crate::progress::terminal_width().saturating_sub(
        console::measure_text_width("○ Not started ") + console::measure_text_width(suffix) + 1,
    );
    format!(
        "{} {}{suffix}",
        paint("○ Not started", Role::Muted),
        crate::progress::truncate_name(&label, budget),
    )
}

/// Console logs use the same severity colors as download outcomes. File logs
/// keep the subscriber's detailed format instead.
pub struct HumanLogs;
impl<S, N> tracing_subscriber::fmt::FormatEvent<S, N> for HumanLogs
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    N: for<'a> tracing_subscriber::fmt::FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &tracing_subscriber::fmt::FmtContext<'_, S, N>,
        mut writer: tracing_subscriber::fmt::format::Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> std::fmt::Result {
        let level = *event.metadata().level();
        let role = match level {
            tracing::Level::ERROR => Role::Error,
            tracing::Level::WARN => Role::Warning,
            tracing::Level::INFO => Role::Accent,
            _ => Role::Muted,
        };
        let level = styled(
            level.as_str(),
            role,
            colors_enabled() && writer.has_ansi_escapes(),
        );
        write!(writer, "{level}: ")?;
        ctx.field_format().format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statuses_have_color_but_neutral_names_and_readable_plain_text() {
        assert_eq!(styled("file.pdf", Role::Bold, false), "file.pdf");
        assert!(styled("Complete", Role::Success, true).contains("32m"));
        assert!(!styled("file.pdf", Role::Bold, true).contains("32m"));
        let lines = completion("file.pdf", 1024 * 1024, Duration::from_secs(2), None);
        let plain = console::strip_ansi_codes(&lines[0]);
        assert!(plain.contains("Complete file.pdf"));
        assert!(plain.contains("1.00 MiB"));
        assert!(plain.contains("avg 512.00 KiB/s"));
    }
}
