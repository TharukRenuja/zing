use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, Gauge, Padding, Paragraph, Row, Table, Wrap,
};
use ratatui::Frame;
use zing_core::human::{binary_bytes as human_bytes, binary_speed as human_speed};

use crate::app::{Entry, Overlay};
use crate::layout;
use crate::task::TaskUiStatus;

mod activity;
mod selected;

#[derive(Default)]
pub(crate) struct RenderState {
    pub connection_scroll: usize,
    pub activity_scroll: usize,
}

pub(crate) struct ViewState<'a> {
    pub daemon: bool,
    pub session: &'a crate::SessionContext,
    pub layout: layout::Preference,
    pub countdown: Option<u64>,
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
) -> RenderState {
    let entry = entries.get(selected);
    let count = entry
        .and_then(|e| e.snapshot.as_ref())
        .map_or(0, |s| s.connections.len());
    let Some(rects) = layout::unified_with_context(
        area,
        view.input.is_some(),
        view.layout,
        view.session.input_name.is_some() || view.session.attached,
    ) else {
        frame.render_widget(
            Paragraph::new("Terminal too small: use at least 40 x 20").alignment(Alignment::Center),
            area,
        );
        return RenderState::default();
    };
    let connection_scroll = view
        .connection_scroll
        .min(count.saturating_sub(rects.connections.height.saturating_sub(3) as usize));
    render_title(
        frame,
        Rect {
            height: 1,
            ..rects.title
        },
        entries,
        view.daemon,
    );
    if rects.title.height > 1 {
        let source = if let Some(name) = &view.session.input_name {
            format!("Batch: {name} · {} loaded", view.session.initial_count)
        } else {
            "Viewing existing daemon tasks".into()
        };
        let limit = match view.session.limit {
            Some(0) => "Limit: unlimited".into(),
            Some(n) => format!("Limit: {n} simultaneous"),
            None => "Limit: not reported".into(),
        };
        let row = Rect {
            y: rects.title.y + 1,
            height: 1,
            ..rects.title
        };
        let [left, right] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(limit.len() as u16)])
                .areas(row);
        frame.render_widget(
            Line::from(truncate(&source, left.width.saturating_sub(1) as usize))
                .style(Style::default().fg(Color::Gray)),
            left,
        );
        frame.render_widget(
            Line::from(limit)
                .right_aligned()
                .style(Style::default().fg(Color::Gray)),
            right,
        );
    }
    if let Some(entry) = entry {
        if view.layout == layout::Preference::Inspector && area.width >= 100 {
            let outer = rects.header.union(rects.connections);
            frame.render_widget(
                panel("Selected download").border_style(Style::default().fg(Color::Cyan)),
                outer,
            );
            let details = Rect {
                x: outer.x + 2,
                y: outer.y + 1,
                width: outer.width.saturating_sub(4),
                height: rects.header.height.saturating_sub(1),
            };
            selected::render_detail_header(frame, details, entry, view.layout, false);
            let connections = Rect {
                x: outer.x + 2,
                width: outer.width.saturating_sub(4),
                height: rects.connections.height.saturating_sub(1),
                ..rects.connections
            };
            render_connections(frame, connections, entry, connection_scroll, false);
        } else {
            selected::render_header(frame, rects.header, entry, view.layout);
            render_connections(frame, rects.connections, entry, connection_scroll, true);
        }
    } else {
        frame.render_widget(
            Paragraph::new("No downloads. Press a to add a URL."),
            rects.header,
        );
    }
    render_tasks(
        frame,
        rects.tasks,
        entries,
        selected,
        area.width >= 100 && view.layout == layout::Preference::Inspector,
    );
    let activity_area = if view.input.is_none() && rects.activity.height >= 3 {
        let block = panel("Activity · l expand");
        let inner = block.inner(rects.activity);
        frame.render_widget(block, rects.activity);
        inner
    } else {
        rects.activity
    };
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
            activity_area,
        );
    } else if let Some(notice) = view.notice {
        frame.render_widget(
            Paragraph::new(notice).style(Style::default().fg(Color::Cyan)),
            Rect {
                height: 1.min(activity_area.height),
                ..activity_area
            },
        );
        if activity_area.height > 1 {
            activity::render_logs(
                frame,
                Rect {
                    y: activity_area.y + 1,
                    height: activity_area.height - 1,
                    ..activity_area
                },
                logs,
                0,
            );
        }
    } else if let Some(error) = entry
        .filter(|e| e.ui_status() == TaskUiStatus::Failed)
        .and_then(|e| e.control.failure_reason())
    {
        frame.render_widget(
            Paragraph::new(error).style(Style::default().fg(Color::Red)),
            activity_area,
        );
    } else if !logs.is_empty() {
        activity::render_logs(frame, activity_area, logs, 0);
    } else {
        frame.render_widget(
            Paragraph::new("No recent activity").style(Style::default().fg(Color::Gray)),
            activity_area,
        );
    }
    render_footer(frame, rects.footer, entry, view);
    let mut activity_scroll = view.activity_scroll;
    if view.overlay != Overlay::None {
        let activity = activity_content(logs, entry);
        activity_scroll = render_overlay(frame, area, &activity, entry, view);
    }
    RenderState {
        connection_scroll,
        activity_scroll,
    }
}

fn activity_content(logs: &[String], entry: Option<&Entry>) -> Vec<String> {
    let mut activity = logs.to_vec();
    if let Some(reason) = entry.and_then(|e| e.control.failure_reason()) {
        activity.push(format!("ERROR: {reason}"));
    }
    activity
}

fn status(status: TaskUiStatus) -> (&'static str, Color) {
    match status {
        TaskUiStatus::Queued => ("Queued", Color::Gray),
        TaskUiStatus::Downloading => ("Active", Color::Cyan),
        TaskUiStatus::Paused => ("Paused", Color::Yellow),
        TaskUiStatus::Done => ("Complete", Color::Green),
        TaskUiStatus::Failed => ("Failed", Color::Red),
        TaskUiStatus::Stopped => ("Stopped", Color::Gray),
    }
}

fn render_title(frame: &mut Frame, area: Rect, entries: &[Entry], daemon: bool) {
    let [brand, counts] =
        Layout::horizontal([Constraint::Length(25), Constraint::Fill(1)]).areas(area);
    frame.render_widget(
        Line::from(vec![
            Span::styled("zing ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(env!("CARGO_PKG_VERSION")),
            Span::styled(
                if daemon {
                    " · daemon"
                } else {
                    " · standalone"
                },
                Style::default().fg(Color::Gray),
            ),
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
    let complete = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Done)
        .count();
    let stopped = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Stopped)
        .count();
    let failed = entries
        .iter()
        .filter(|e| e.ui_status() == TaskUiStatus::Failed)
        .count();
    let label = if area.width >= 64 {
        let mut parts = Vec::new();
        for (count, name) in [
            (active, "active"),
            (paused, "paused"),
            (queued, "queued"),
            (complete, "finished"),
            (failed, "failed"),
            (stopped, "stopped"),
        ] {
            if count > 0 {
                parts.push(format!("{count} {name}"));
            }
        }
        if parts.is_empty() {
            format!("{} downloads", entries.len())
        } else {
            parts.join(" · ")
        }
    } else {
        format!("{} downloads", entries.len())
    };
    frame.render_widget(Line::from(label).right_aligned(), counts);
}

fn panel(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().fg(Color::Indexed(242)))
        .title(format!(" {title} "))
}

fn render_connections(frame: &mut Frame, area: Rect, entry: &Entry, scroll: usize, framed: bool) {
    let Some(snap) = &entry.snapshot else {
        return;
    };
    let visible = area.height.saturating_sub(3) as usize;
    let start = scroll.min(snap.connections.len().saturating_sub(visible));
    let history = entry.ui_status() == TaskUiStatus::Done;
    let name = if history {
        "Connection history"
    } else {
        "Connections"
    };
    let title = if snap.connections.len() > visible {
        format!(
            "{name} · {}–{} of {} · [/] scroll",
            start + 1,
            (start + visible).min(snap.connections.len()),
            snap.connections.len()
        )
    } else {
        format!("{name} · {}", snap.connections.len())
    };
    let block = if framed {
        panel(&title)
    } else {
        Block::default()
            .borders(Borders::TOP)
            .title(format!(" {title} "))
            .border_style(Style::default().fg(Color::Indexed(242)))
    };
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if snap.connections.is_empty() {
        let message = match entry.ui_status() {
            TaskUiStatus::Queued => "Waiting for a download slot",
            TaskUiStatus::Downloading => "Probing server / preparing download",
            TaskUiStatus::Paused => "Paused · partial file retained",
            TaskUiStatus::Done => "No retained connection history",
            TaskUiStatus::Failed => "Download failed · l shows the error and activity",
            TaskUiStatus::Stopped => "Stopped · partial file retained",
        };
        frame.render_widget(Paragraph::new(message), inner);
        return;
    }
    let active = entry.ui_status() == TaskUiStatus::Downloading;
    let wide = inner.width >= 62 && active;
    let show_state = !history && inner.width >= 42;
    let mut widths = vec![
        Constraint::Length(2),
        Constraint::Fill(1),
        Constraint::Length(12),
    ];
    let mut head = vec![
        Cell::from("#"),
        Cell::from("HOST"),
        Cell::from(Line::from(if active { "SPEED" } else { "RECEIVED" }).right_aligned()),
    ];
    if wide {
        widths.push(Constraint::Length(12));
        head.push(Cell::from(Line::from("RECEIVED").right_aligned()));
    }
    if show_state {
        widths.push(Constraint::Length(8));
        head.push(Cell::from("STATE"));
    }
    let host_width = inner.width.saturating_sub(
        2 + 12
            + if wide { 12 } else { 0 }
            + if show_state { 8 } else { 0 }
            + 2 * (widths.len() as u16 - 1),
    );
    let rows = snap.connections.iter().skip(start).take(visible).map(|c| {
        let value = if active {
            human_speed(c.speed_bytes_per_sec.max(0.0) as u64)
        } else {
            human_bytes(c.bytes_downloaded)
        };
        let mut cells = vec![
            Cell::from(c.id.to_string()),
            Cell::from(truncate(&c.addr, host_width as usize)),
            Cell::from(Line::from(value).right_aligned()),
        ];
        if wide {
            cells.push(Cell::from(
                Line::from(human_bytes(c.bytes_downloaded)).right_aligned(),
            ));
        }
        if show_state {
            cells.push(Cell::from(if active {
                if c.segment_id.is_some() {
                    "active"
                } else {
                    "idle"
                }
            } else {
                status(entry.ui_status()).0
            }));
        }
        Row::new(cells)
    });
    frame.render_widget(
        Table::new(rows, widths)
            .column_spacing(2)
            .header(Row::new(head).style(Style::default().fg(Color::Gray))),
        inner,
    );
}

fn render_tasks(frame: &mut Frame, area: Rect, entries: &[Entry], selected: usize, two_line: bool) {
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
    if two_line {
        let visible = (inner.height / 2).max(1) as usize;
        let start = selected
            .saturating_sub(visible / 2)
            .min(entries.len().saturating_sub(visible));
        let mut lines = Vec::new();
        for (i, e) in entries.iter().enumerate().skip(start).take(visible) {
            let (label, _) = status(e.ui_status());
            let style = if i == selected {
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            lines.push(Line::from(Span::styled(
                format!(
                    "{} {}",
                    if i == selected { ">" } else { " " },
                    filename_label(e.label(), inner.width.saturating_sub(2) as usize)
                ),
                style,
            )));
            let percent = e
                .progress()
                .map_or_else(|| "—".into(), |p| format!("{p:.1}%"));
            let size = e.snapshot.as_ref().map_or_else(
                || "unknown".into(),
                |snap| {
                    if inner.width >= 44 && snap.total_bytes > 0 {
                        format!(
                            "{} / {}",
                            human_bytes(snap.bytes_downloaded),
                            human_bytes(snap.total_bytes)
                        )
                    } else {
                        human_bytes(if e.ui_status() == TaskUiStatus::Queued {
                            snap.total_bytes
                        } else {
                            snap.bytes_downloaded
                        })
                    }
                },
            );
            let size_width = inner.width.saturating_sub(20) as usize;
            lines.push(Line::from(vec![
                Span::raw(format!("  {label:<8} ")),
                Span::raw(format!("{:>width$}", size, width = size_width)),
                Span::raw(format!(" {percent:>7}")),
            ]));
            if i == selected {
                for line in lines.iter_mut().rev().take(2) {
                    line.style = Style::default()
                        .bg(Color::Indexed(24))
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD);
                }
            }
        }
        frame.render_widget(Paragraph::new(lines), inner);
        let selection_y = inner.y + selected.saturating_sub(start) as u16 * 2;
        if selection_y < inner.bottom() {
            let selected_area = Rect {
                y: selection_y,
                height: 2.min(inner.bottom() - selection_y),
                ..inner
            };
            frame.buffer_mut().set_style(
                selected_area,
                Style::default()
                    .bg(Color::Indexed(24))
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            );
        }
        return;
    }
    let visible = inner.height.saturating_sub(1) as usize;
    let start = selected
        .saturating_sub(visible / 2)
        .min(entries.len().saturating_sub(visible));
    let filename_width = inner.width.saturating_sub(23) as usize;
    let rows = entries
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(i, e)| {
            let (label, color) = status(e.ui_status());
            Row::new(vec![
                Span::raw(if i == selected { ">" } else { " " }),
                Span::raw(filename_label(e.label(), filename_width)),
                Span::styled(
                    label,
                    if i == selected {
                        Style::default().fg(Color::White)
                    } else {
                        Style::default().fg(color)
                    },
                ),
                Span::raw(format!(
                    "{:>7}",
                    e.progress()
                        .map_or_else(|| "—".into(), |p| format!("{p:.1}%"))
                )),
            ])
            .style(if i == selected {
                Style::default()
                    .bg(Color::Indexed(24))
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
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
        .header(
            Row::new(["", "FILE", "STATUS", "   DONE"]).style(Style::default().fg(Color::Gray)),
        ),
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
    let exit = if view.daemon { "detach" } else { "quit & save" };
    let text = if let Some(seconds) = view.countdown {
        format!("Complete · closing in {seconds}s · o stay open · q {exit}")
    } else if view.input.is_some() {
        view.input_error.unwrap_or("Enter add · Esc cancel").into()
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
            "j/k {pause}{}d options o keep ? help q {exit}",
            if view.can_add { "a add " } else { "" }
        )
    } else {
        let pause = match entry.map(Entry::ui_status) {
            Some(TaskUiStatus::Paused) => "p resume s stop  ",
            Some(TaskUiStatus::Downloading) => "p pause s stop  ",
            Some(TaskUiStatus::Failed) if view.can_add => "R retry  ",
            _ => "",
        };
        format!(
            "j/k select {pause}{}v view d options o keep l logs ? help q {exit}",
            if view.can_add { "a add  " } else { "" }
        )
    };
    let show_exit = view.input.is_none() && !view.confirm_remove;
    let (body, exit_area) = if show_exit {
        let [body, exit_area] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length((exit.len() + 2) as u16),
        ])
        .areas(area);
        (body, Some(exit_area))
    } else {
        (area, None)
    };
    let suffix = format!(" q {exit}");
    let text = if show_exit {
        text.strip_suffix(&suffix).unwrap_or(&text)
    } else {
        &text
    };
    let keys = [
        "j/k", "p", "P", "a", "s", "v", "o", "l", "?", "q", "R", "Enter", "Esc", "d",
    ];
    let spans = text
        .split_inclusive(' ')
        .map(|part| {
            let style = if keys.contains(&part.trim()) {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            Span::styled(part, style)
        })
        .collect::<Vec<_>>();
    frame.render_widget(Line::from(spans), body);
    if let Some(area) = exit_area {
        frame.render_widget(
            Line::from(vec![
                Span::styled(
                    "q ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(exit, Style::default().fg(Color::Gray)),
            ]),
            area,
        );
    }
}

fn render_overlay(
    frame: &mut Frame,
    area: Rect,
    logs: &[String],
    entry: Option<&Entry>,
    view: &ViewState<'_>,
) -> usize {
    let overlay = view.overlay;
    let daemon = view.daemon;
    let scroll = view.activity_scroll;
    let session = view.session;
    let [_, popup, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    frame.render_widget(Clear, footer);
    let exit = if daemon { "detach" } else { "quit & save" };
    frame.render_widget(
        Line::from(if overlay == Overlay::Activity && area.width < 64 {
            format!("j/k scroll  l/Esc close  q {exit}")
        } else if overlay == Overlay::Activity {
            format!("↑/↓ scroll  PgUp/PgDn page  Home oldest  End latest  l/Esc close  q {exit}")
        } else if overlay == Overlay::Options {
            format!("↑/↓ scroll  PgUp/PgDn page  d/Esc close  q {exit}")
        } else {
            format!("?/Esc close  q {exit}")
        }),
        footer,
    );
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(if overlay == Overlay::Activity {
            " Activity · arrows scroll · l/Esc close "
        } else if overlay == Overlay::Options {
            " Download options · d/Esc close "
        } else {
            " Help · ?/Esc close "
        });
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    if overlay == Overlay::Activity {
        activity::render_logs(frame, inner, logs, scroll)
    } else if overlay == Overlay::Options {
        let mut rows = vec![Line::from(if session.attached {
            "Session: viewing daemon tasks"
        } else if session.input_name.is_some() {
            "Session: URL-file batch"
        } else {
            "Session: command-line URLs"
        })];
        if let Some(name) = &session.input_name {
            rows.push(Line::from(format!("Input file: {name}")));
        }
        let limit = session
            .limit
            .map(|n| {
                if n == 0 {
                    "Unlimited".into()
                } else {
                    n.to_string()
                }
            })
            .unwrap_or_else(|| "Not reported".into());
        rows.push(Line::from(format!(
            "Simultaneous downloads: {limit} ({})",
            session.limit_source.label()
        )));
        rows.push(Line::from(""));
        if let Some(entry) = entry {
            rows.push(
                Line::from(format!("Selected: {}", entry.label()))
                    .style(Style::default().add_modifier(Modifier::BOLD)),
            );
            if let Some(snapshot) = &entry.snapshot {
                rows.push(Line::from(format!(
                    "Saving to: {}",
                    zing_core::presentation::safe_text(&snapshot.filename)
                )));
                rows.push(Line::from(format!(
                    "Phase: {}",
                    if entry.ui_status() == TaskUiStatus::Downloading
                        && snapshot.bytes_downloaded > 0
                    {
                        "transferring"
                    } else {
                        match entry.ui_status() {
                            TaskUiStatus::Queued => "queued",
                            TaskUiStatus::Done => "complete",
                            TaskUiStatus::Paused => "paused",
                            TaskUiStatus::Stopped => "stopped",
                            TaskUiStatus::Failed => "failed",
                            _ => snapshot.phase.as_deref().unwrap_or("not reported"),
                        }
                    }
                )));
                if let Some(note) = &snapshot.connection_note {
                    rows.push(Line::from(note.clone()));
                }
            }
            let details = entry.control.presentation();
            let verification = details.verification.clone().unwrap_or_else(|| {
                if details.settings.is_empty() {
                    "Not reported".into()
                } else {
                    "Not configured".into()
                }
            });
            if details.settings.is_empty() {
                rows.push(Line::from("Settings were not reported by this task."));
            }
            for setting in details.settings {
                if inner.width >= 90 {
                    rows.push(Line::from(vec![
                        Span::raw(format!("{:<24}{:<28}", setting.label, setting.value)),
                        Span::styled(setting.source.label(), Style::default().fg(Color::Gray)),
                    ]));
                } else {
                    rows.push(Line::from(format!("{}: {}", setting.label, setting.value)));
                    rows.push(
                        Line::from(format!("  {}", setting.source.label()))
                            .style(Style::default().fg(Color::Gray)),
                    );
                }
            }
            rows.push(Line::from(format!("Verification: {}", verification)));
        } else {
            rows.push(Line::from("No selected download."));
        }
        rows.push(Line::from(""));
        rows.push(Line::from(
            "Settings describe the current task. Existing transfers are not changed here.",
        ));
        rows.push(Line::from(
            "Credentials, cookie values, header values, and hook commands are hidden.",
        ));
        let visual_rows: usize = rows
            .iter()
            .map(|row| row.width().max(1).div_ceil(inner.width.max(1) as usize))
            .sum();
        let scroll = scroll.min(visual_rows.saturating_sub(inner.height as usize));
        frame.render_widget(
            Paragraph::new(rows)
                .wrap(Wrap { trim: false })
                .scroll((scroll.min(u16::MAX as usize) as u16, 0)),
            inner,
        );
        scroll
    } else {
        let help="j/k or arrows  Select download\np / Space      Pause or resume selected\nP              Pause or resume all active\n[ / ]          Scroll connections\na              Add HTTP(S) URL\nv              Cycle layout (session only)\no              Keep open after completion (any time)\nx / s          Stop selected; retain partial file\nr              Remove from list (confirmation)\nR              Retry selected (requires URL factory)\nl              Show recent activity\nd              Show effective options and their sources\n?              Show help\nEsc            Close input, confirmation, or overlay\nq / Ctrl+C     EXIT_ACTION";
        let help = help.replace(
            "EXIT_ACTION",
            if daemon {
                "Detach; daemon downloads continue"
            } else {
                "Quit and save resumable downloads"
            },
        );
        frame.render_widget(Paragraph::new(help), inner);
        0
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

// Keep both the recognizable prefix and extension in crowded download lists.
fn filename_label(text: &str, width: usize) -> String {
    if Line::from(text).width() <= width || width < 8 {
        return truncate(text, width);
    }
    let tail: String = text
        .chars()
        .rev()
        .take(8.min(width / 3))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let prefix = truncate(
        text,
        width.saturating_sub(Line::from(tail.as_str()).width()),
    );
    format!("{prefix}{tail}")
}
