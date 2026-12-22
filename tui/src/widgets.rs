use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Gauge, Paragraph, Row, Table};
use ratatui::Frame;
use zing_core::human::{human_bytes, human_speed};

use crate::app::{Entry, Overlay};
use crate::layout;
use crate::task::TaskUiStatus;

mod activity;

pub(crate) struct ViewState<'a> {
    pub input: Option<&'a str>,
    pub input_error: Option<&'a str>,
    pub overlay: Overlay,
    pub activity_scroll: usize,
    pub can_add: bool,
    pub confirm_remove: bool,
    pub connection_scroll: usize,
    pub notice: Option<&'a str>,
}

pub(crate) fn render_unified(
    frame: &mut Frame,
    area: Rect,
    entries: &[Entry],
    selected: usize,
    logs: &[String],
    view: &ViewState<'_>,
) -> usize {
    let entry = entries.get(selected);
    let count = entry
        .and_then(|e| e.snapshot.as_ref())
        .map_or(0, |s| s.connections.len());
    let Some(rects) = layout::unified(area, count, view.input.is_some()) else {
        frame.render_widget(
            Paragraph::new("Terminal too small: use at least 40 x 20").alignment(Alignment::Center),
            area,
        );
        return 0;
    };
    let connection_scroll = view
        .connection_scroll
        .min(count.saturating_sub(rects.connections.height.saturating_sub(2) as usize));
    render_title(frame, rects.title, entries);
    if let Some(entry) = entry {
        render_header(frame, rects.header, entry);
        render_connections(frame, rects.connections, entry, connection_scroll);
    } else {
        frame.render_widget(
            Paragraph::new("No downloads. Press a to add a URL."),
            rects.header,
        );
    }
    render_tasks(frame, rects.tasks, entries, selected);
    if let Some(input) = view.input {
        render_input(frame, rects.activity, input, view.input_error);
    } else if view.confirm_remove {
        let prompt = if entry.is_some_and(|e| {
            matches!(
                e.ui_status(),
                TaskUiStatus::Downloading | TaskUiStatus::Paused | TaskUiStatus::Queued
            )
        }) {
            "Stop and remove? File retained."
        } else {
            "Remove from list? File retained."
        };
        frame.render_widget(
            Paragraph::new(prompt).style(Style::default().fg(Color::Yellow)),
            rects.activity,
        );
    } else if let Some(notice) = view.notice {
        frame.render_widget(Paragraph::new(notice), rects.activity);
    } else if let Some(error) = entry
        .filter(|e| e.ui_status() == TaskUiStatus::Failed)
        .and_then(|e| e.control.failure_reason())
    {
        frame.render_widget(
            Paragraph::new(error).style(Style::default().fg(Color::Red)),
            rects.activity,
        );
    } else if let Some(line) = logs.last() {
        frame.render_widget(
            Paragraph::new(activity::styled_log_line(line)),
            rects.activity,
        );
    }
    render_footer(frame, rects.footer, entry, view);
    if view.overlay != Overlay::None {
        let mut activity = logs.to_vec();
        if let Some(reason) = entry.and_then(|e| e.control.failure_reason()) {
            activity.push(format!("ERROR: {reason}"));
        }
        render_overlay(frame, area, &activity, view.overlay, view.activity_scroll);
    }
    connection_scroll
}

fn status(status: TaskUiStatus) -> (&'static str, Color) {
    match status {
        TaskUiStatus::Queued => ("Queued", Color::Gray),
        TaskUiStatus::Downloading => ("Active", Color::Green),
        TaskUiStatus::Paused => ("Paused", Color::Yellow),
        TaskUiStatus::Done => ("Complete", Color::Gray),
        TaskUiStatus::Failed => ("Failed", Color::Red),
        TaskUiStatus::Stopped => ("Stopped", Color::Gray),
    }
}

fn render_title(frame: &mut Frame, area: Rect, entries: &[Entry]) {
    let [brand, counts] =
        Layout::horizontal([Constraint::Length(15), Constraint::Fill(1)]).areas(area);
    frame.render_widget(
        Line::from(vec![
            Span::styled("zing ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(env!("CARGO_PKG_VERSION")),
        ]),
        brand,
    );
    let active = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Downloading)
        .count();
    let paused = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Paused)
        .count();
    let queued = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Queued)
        .count();
    let label = if area.width >= 64 {
        format!("{active} active · {paused} paused · {queued} queued")
    } else {
        format!("{} downloads", entries.len())
    };
    frame.render_widget(Line::from(label).right_aligned(), counts);
}

fn render_header(frame: &mut Frame, area: Rect, entry: &Entry) {
    let Some(snap) = &entry.snapshot else {
        frame.render_widget(Paragraph::new("Waiting for task information…"), area);
        return;
    };
    let narrow = area.width < 64;
    let [heading, progress, metrics, technical] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(if narrow { 2 } else { 1 }),
        Constraint::Length(1),
    ])
    .areas(area);
    let (label, color) = status(entry.ui_status());
    let [filename, state] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(10)]).areas(heading);
    frame.render_widget(
        Line::from(Span::styled(
            truncate(entry.label(), filename.width as usize),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        filename,
    );
    frame.render_widget(
        Line::from(Span::styled(label, Style::default().fg(color))).right_aligned(),
        state,
    );
    let percentage = entry.progress();
    let [bar, percent] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(8)]).areas(progress);
    let gauge = Gauge::default()
        .ratio(percentage.unwrap_or(0.0) / 100.0)
        .label("")
        .gauge_style(Style::default().fg(color));
    frame.render_widget(gauge, bar);
    frame.render_widget(
        Line::from(percentage.map_or_else(|| "—".into(), |p| format!("{p:.1}%"))).right_aligned(),
        percent,
    );
    let size = if snap.total_bytes == 0 {
        "unknown".into()
    } else {
        human_bytes(snap.total_bytes)
    };
    let bytes = format!("{} / {size}", human_bytes(snap.bytes_downloaded));
    let active = entry.ui_status() == TaskUiStatus::Downloading;
    let speed = if active {
        human_speed(snap.speed)
    } else {
        "—".into()
    };
    let eta = if active && snap.total_bytes > 0 && snap.speed > 0 {
        duration(snap.total_bytes.saturating_sub(snap.bytes_downloaded) / snap.speed)
    } else {
        "—".into()
    };
    let rate_eta = format!("{speed}  ETA {eta}");
    if narrow {
        let [size_area, rate_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(metrics);
        frame.render_widget(Line::from(bytes), size_area);
        frame.render_widget(Line::from(rate_eta).right_aligned(), rate_area);
    } else {
        let [size_area, rate_area] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length(Line::from(rate_eta.as_str()).width() as u16),
        ])
        .areas(metrics);
        frame.render_widget(Line::from(bytes), size_area);
        frame.render_widget(Line::from(rate_eta).right_aligned(), rate_area);
    }
    let blocks = if snap.total_blocks == 0 {
        "—".into()
    } else {
        format!("{}/{}", snap.completed_blocks, snap.total_blocks)
    };
    let peak = format!("Peak {} · Blocks {blocks}", human_speed(snap.peak_speed));
    let host = url::Url::parse(&snap.url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    let endgame = if snap.endgame {
        if narrow {
            " · EG"
        } else {
            " · end-game"
        }
    } else {
        ""
    };
    let detail = if narrow || host.is_empty() {
        format!("{peak}{endgame}")
    } else {
        let host_width = (technical.width as usize)
            .saturating_sub(Line::from(format!(" · {peak}{endgame}")).width());
        format!("{} · {peak}{endgame}", truncate(&host, host_width))
    };
    frame.render_widget(
        Line::from(truncate(&detail, technical.width as usize)),
        technical,
    );
}

fn duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m{:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn panel(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::TOP)
        .title(format!(" {title} "))
}

fn render_connections(frame: &mut Frame, area: Rect, entry: &Entry, scroll: usize) {
    let Some(snap) = &entry.snapshot else {
        return;
    };
    let visible = area.height.saturating_sub(2) as usize;
    let start = scroll.min(snap.connections.len().saturating_sub(visible));
    let title = if snap.connections.len() > visible {
        format!(
            "Connections · {}–{} of {} · [/] scroll",
            start + 1,
            (start + visible).min(snap.connections.len()),
            snap.connections.len()
        )
    } else {
        format!("Connections · {}", snap.connections.len())
    };
    let block = panel(&title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if snap.connections.is_empty() {
        let message = match entry.ui_status() {
            TaskUiStatus::Queued => "Waiting for a download slot",
            TaskUiStatus::Downloading => "Probing server / preparing download",
            TaskUiStatus::Paused => "Paused · partial file retained",
            TaskUiStatus::Done => "Download complete · no active connections",
            TaskUiStatus::Failed => "Download failed · l shows the error and activity",
            TaskUiStatus::Stopped => "Stopped · partial file retained",
        };
        frame.render_widget(Paragraph::new(message), inner);
        return;
    }
    let wide = area.width >= 80;
    let rows = snap.connections.iter().skip(start).take(visible).map(|c| {
        let state = if entry.ui_status() == TaskUiStatus::Downloading {
            if c.segment_id.is_some() {
                "active"
            } else {
                "idle"
            }
        } else {
            status(entry.ui_status()).0
        };
        let speed = if entry.ui_status() == TaskUiStatus::Downloading {
            human_speed(c.speed_bytes_per_sec.max(0.0) as u64)
        } else {
            "—".into()
        };
        let mut cells = vec![
            c.id.to_string(),
            truncate(&c.addr, if wide { 28 } else { 13 }),
            speed,
        ];
        if wide {
            cells.push(human_bytes(c.bytes_downloaded));
        }
        cells.push(state.into());
        Row::new(cells)
    });
    let (head, widths) = if wide {
        (
            vec!["#", "HOST", "SPEED", "RECEIVED", "STATE"],
            vec![
                Constraint::Length(3),
                Constraint::Fill(1),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Length(8),
            ],
        )
    } else {
        (
            vec!["#", "HOST", "SPEED", "STATE"],
            vec![
                Constraint::Length(2),
                Constraint::Fill(1),
                Constraint::Length(11),
                Constraint::Length(7),
            ],
        )
    };
    frame.render_widget(
        Table::new(rows, widths).header(Row::new(head).style(Style::default().fg(Color::Gray))),
        inner,
    );
}

fn render_tasks(frame: &mut Frame, area: Rect, entries: &[Entry], selected: usize) {
    let block = panel(&format!(
        "Downloads · {} / {}",
        if entries.is_empty() { 0 } else { selected + 1 },
        entries.len()
    ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if entries.is_empty() {
        frame.render_widget(Paragraph::new("Press a to add your first download"), inner);
        return;
    }
    let visible = inner.height.saturating_sub(1) as usize;
    let start = selected
        .saturating_sub(visible / 2)
        .min(entries.len().saturating_sub(visible));
    let filename_width = inner.width.saturating_sub(22) as usize;
    let rows = entries
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(i, e)| {
            let (label, color) = status(e.ui_status());
            Row::new(vec![
                Span::raw(if i == selected { ">" } else { " " }),
                Span::raw(truncate(e.label(), filename_width)),
                Span::styled(label, Style::default().fg(color)),
                Span::raw(
                    e.progress()
                        .map_or_else(|| "—".into(), |p| format!("{p:.1}%")),
                ),
            ])
            .style(if i == selected {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            })
        });
    frame.render_widget(
        Table::new(
            rows,
            [
                Constraint::Length(1),
                Constraint::Fill(1),
                Constraint::Length(9),
                Constraint::Length(7),
            ],
        )
        .header(Row::new(["", "FILE", "STATUS", "DONE"]).style(Style::default().fg(Color::Gray))),
        inner,
    );
}

fn render_input(frame: &mut Frame, area: Rect, input: &str, error: Option<&str>) {
    let width = area.width.saturating_sub(7) as usize;
    let mut visible = input.to_string();
    while Line::from(visible.as_str()).width() > width {
        visible.remove(0);
    }
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!("URL > {visible}")),
            Line::from(error.unwrap_or("Enter adds · Esc cancels")),
        ])
        .style(Style::default().fg(if error.is_some() {
            Color::Yellow
        } else {
            Color::Reset
        })),
        area,
    );
    frame.set_cursor_position((area.x + 6 + Line::from(visible).width() as u16, area.y));
}

fn render_footer(frame: &mut Frame, area: Rect, entry: Option<&Entry>, view: &ViewState<'_>) {
    let text = if view.input.is_some() {
        "Enter add · Esc cancel".into()
    } else if view.confirm_remove {
        "Enter confirm · Esc cancel".into()
    } else if area.width < 64 {
        let pause = match entry.map(Entry::ui_status) {
            Some(TaskUiStatus::Paused) => "p resume ",
            Some(TaskUiStatus::Downloading) => "p pause ",
            Some(TaskUiStatus::Failed) if view.can_add => "R retry ",
            _ => "",
        };
        format!(
            "j/k {pause}{}l logs ? help q quit",
            if view.can_add { "a add " } else { "" }
        )
    } else {
        let pause = match entry.map(Entry::ui_status) {
            Some(TaskUiStatus::Paused) => "p resume  ",
            Some(TaskUiStatus::Downloading) => "p pause  ",
            Some(TaskUiStatus::Failed) if view.can_add => "R retry  ",
            _ => "",
        };
        format!(
            "j/k select  {pause}{}l activity  ? help  q quit",
            if view.can_add { "a add  " } else { "" }
        )
    };
    frame.render_widget(Line::from(text), area);
}

fn render_overlay(frame: &mut Frame, area: Rect, logs: &[String], overlay: Overlay, scroll: usize) {
    let popup = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(if overlay == Overlay::Activity {
            " Activity · arrows scroll · l/Esc close "
        } else {
            " Help · ?/Esc close "
        });
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    if overlay == Overlay::Activity {
        activity::render_logs(frame, inner, logs, scroll);
    } else {
        frame.render_widget(Paragraph::new("j/k or arrows  Select download\np / Space      Pause or resume selected\nP              Pause or resume all active\n[ / ]          Scroll connections\na              Add HTTP(S) URL\nx / s          Stop selected; retain partial file\nr              Remove from list (confirmation)\nR              Retry selected (requires URL factory)\nl              Show recent activity\n?              Show help\nEsc            Close input, confirmation, or overlay\nq / Ctrl+C     Quit and retain resumable downloads"),inner);
    }
}

fn truncate(text: &str, width: usize) -> String {
    if Line::from(text).width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    for c in text.chars() {
        if Line::from(format!("{result}{c}…")).width() > width {
            break;
        }
        result.push(c);
    }
    result.push('…');
    result
}
