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
    zing_core::human::binary_bytes(value)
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
        .map(|url| {
            format!(
                "{}{}",
                &url[url::Position::BeforeHost..url::Position::AfterPort],
                url.path()
            )
        })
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

pub fn transfer_progress(downloaded: u64, total: Option<u64>) -> String {
    match total.filter(|n| *n > 0) {
        Some(total) => format!(
            "{} / {} · {:.1}%",
            bytes(downloaded),
            bytes(total),
            (downloaded as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
        ),
        None => bytes(downloaded),
    }
}

pub fn status_line(label: &str, role: Role, name: &str, suffix: &str) -> String {
    let name = url::Url::parse(name)
        .ok()
        .map(|url| {
            format!(
                "{}{}",
                &url[url::Position::BeforeHost..url::Position::AfterPort],
                url.path()
            )
        })
        .unwrap_or_else(|| name.to_owned());
    let budget = crate::progress::terminal_width().saturating_sub(
        console::measure_text_width(label) + console::measure_text_width(suffix) + 2,
    );
    format!(
        "{} {}{suffix}",
        paint(label, role),
        crate::progress::truncate_name(&name, budget)
    )
}

pub fn print_lines(lines: &[String], clear_echo: bool) {
    if lines.is_empty() {
        return;
    }
    if clear_echo {
        let terminal = console::Term::stderr();
        if terminal.is_term() {
            let _ = terminal.clear_line();
        }
    }
    eprintln!();
    for line in lines {
        eprintln!("{line}");
    }
}

pub fn remote_lines(tasks: &[crate::daemon_client::RemoteSummary]) -> Vec<String> {
    let mut lines = Vec::new();
    for queued in [false, true] {
        let group: Vec<_> = tasks
            .iter()
            .filter(|task| task.queued() == queued)
            .collect();
        if group.is_empty() {
            continue;
        }
        if queued && !lines.is_empty() {
            lines.push(String::new());
        }
        for task in group {
            lines.extend(task.lines());
        }
    }
    let unfinished = tasks.iter().filter(|task| task.unfinished()).count();
    if unfinished > 0 {
        lines.push(String::new());
        lines.push(format!(
            "{} · {unfinished} unfinished tasks",
            paint("Detached", Role::Warning)
        ));
        lines.push("View: zing task list · Open: zing tui · Pause: zing task pause <id>".into());
    }
    lines
}

#[cfg(feature = "tui")]
pub fn tui_lines(tasks: &[zing_tui::ExitTask], daemon: bool) -> Vec<String> {
    use zing_tui::task::TaskUiStatus as Status;
    if daemon {
        let summaries: Vec<_> = tasks
            .iter()
            .map(|task| {
                let snapshot = task.snapshot.as_ref();
                let mut summary = crate::daemon_client::RemoteSummary::new(
                    task.id.unwrap_or(0),
                    snapshot.map(|s| s.url.clone()).unwrap_or_default(),
                );
                summary.filename = snapshot
                    .map(|s| s.filename.clone())
                    .unwrap_or_else(|| "Task".into());
                summary.status = if snapshot.is_none() {
                    "Unknown"
                } else {
                    match task.status {
                        Status::Queued => "Pending",
                        Status::Paused => "Paused",
                        Status::Done => "Completed",
                        Status::Failed => "Failed",
                        Status::Stopped => "Stopped",
                        Status::Downloading => "Downloading",
                    }
                }
                .into();
                summary.downloaded = snapshot.map_or(0, |s| s.bytes_downloaded);
                summary.total = snapshot.map(|s| s.total_bytes);
                summary.error = task.error.clone();
                summary
            })
            .collect();
        return remote_lines(&summaries);
    }
    let mut lines = Vec::new();
    for queued in [false, true] {
        let group: Vec<_> = tasks
            .iter()
            .filter(|t| (t.status == Status::Queued) == queued)
            .collect();
        if group.is_empty() {
            continue;
        }
        if queued && !lines.is_empty() {
            lines.push(String::new());
        }
        for task in group {
            let Some(snapshot) = &task.snapshot else {
                lines.push(status_line(
                    "? Status unavailable",
                    Role::Warning,
                    "Task",
                    "",
                ));
                continue;
            };
            match task.status {
                Status::Queued => lines.push(not_started(&snapshot.url)),
                Status::Paused | Status::Downloading => lines.push(paused(
                    &snapshot.filename,
                    snapshot.bytes_downloaded,
                    Some(snapshot.total_bytes),
                )),
                Status::Done => lines.push(status_line(
                    "✓ Complete",
                    Role::Success,
                    crate::progress::base_name(&snapshot.filename),
                    &format!(" — {}", bytes(snapshot.bytes_downloaded)),
                )),
                Status::Stopped => lines.push(status_line(
                    "■ Stopped",
                    Role::Muted,
                    crate::progress::base_name(&snapshot.filename),
                    &format!(
                        " — {}",
                        transfer_progress(snapshot.bytes_downloaded, Some(snapshot.total_bytes))
                    ),
                )),
                Status::Failed => lines.push(status_line(
                    "✗ Failed",
                    Role::Error,
                    crate::progress::base_name(&snapshot.filename),
                    &format!(" — {}", task.error.as_deref().unwrap_or("download failed")),
                )),
            }
        }
    }
    lines
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_summary_groups_queue_last_and_counts_only_unfinished_tasks() {
        use crate::daemon_client::RemoteSummary;
        let mut done = RemoteSummary::new(1, "https://example.com/done".into());
        done.apply_status(
            &serde_json::json!({"status":"Completed","filename":"done.bin","downloaded":1024}),
        );
        let queued = RemoteSummary::new(2, "https://example.com/encoded-token".into());
        let mut active = RemoteSummary::new(3, "https://example.com/active".into());
        active.apply_status(&serde_json::json!({"status":"Downloading","filename":"active.bin","downloaded":1024,"total_bytes":4096}));
        let lines = remote_lines(&[done, queued, active]);
        let text = console::strip_ansi_codes(&lines.join("\n")).into_owned();
        assert!(text.find("Complete").unwrap() < text.find("Running in background").unwrap());
        assert!(
            text.find("Running in background").unwrap()
                < text.find("Queued in background").unwrap()
        );
        let queue = lines
            .iter()
            .position(|line| line.contains("Queued in background"))
            .unwrap();
        assert!(lines[queue - 1].is_empty());
        assert!(text.contains("Detached · 2 unfinished tasks"));
        assert!(text.contains("#1") && text.contains("#2") && text.contains("#3"));
    }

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
