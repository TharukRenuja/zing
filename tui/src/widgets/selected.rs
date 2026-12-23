//! Presentation of the selected transfer in each layout.
use super::*;

pub(super) fn render_header(
    frame: &mut Frame,
    area: Rect,
    entry: &Entry,
    preference: layout::Preference,
) {
    if preference != layout::Preference::Classic && area.height >= 9 {
        render_detail_header(frame, area, entry, preference, true);
        return;
    }

    let block = panel("Selected download")
        .padding(Padding::horizontal(1))
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let area = inner;
    let Some(snap) = &entry.snapshot else {
        frame.render_widget(Paragraph::new("Waiting for task information…"), area);
        return;
    };
    if area.height >= 7 {
        let details = entry.control.presentation();
        let mut facts = Vec::new();
        if let Some(rate) = details
            .value("max_download_rate")
            .filter(|rate| *rate != "Unlimited")
        {
            facts.push(format!("Limit {rate}"));
        }
        if let Some(value) = details.verification {
            facts.push(value);
        }
        if facts.is_empty() {
            if let Some(note) = snap
                .connection_note
                .as_ref()
                .filter(|note| !note.starts_with("Range requests supported"))
            {
                facts.push(note.clone());
            }
        }
        if facts.is_empty()
            && entry.ui_status() == TaskUiStatus::Downloading
            && snap.bytes_downloaded == 0
        {
            if let Some(phase) = &snap.phase {
                facts.push(phase.clone());
            }
        }
        if !facts.is_empty() {
            frame.render_widget(
                Line::from(truncate(&facts.join(" · "), area.width as usize))
                    .style(Style::default().fg(Color::Gray)),
                Rect {
                    y: area.y + 1,
                    height: 1,
                    ..area
                },
            );
        }
    }
    let narrow = area.width < 44;
    let spacious = area.height >= 6 && !narrow;
    let gap = u16::from(spacious);
    let destination_height = u16::from(area.height >= if narrow { 6 } else { 5 + 2 * gap });
    let [heading, _, progress, _, metrics, technical, destination] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(gap),
        Constraint::Length(1),
        Constraint::Length(gap),
        Constraint::Length(if narrow { 2 } else { 1 }),
        Constraint::Length(1),
        Constraint::Length(destination_height),
    ])
    .areas(area);
    let (label, color) = status(entry.ui_status());
    let [filename, state] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(10)]).areas(heading);
    frame.render_widget(
        Line::from(Span::styled(
            filename_label(entry.label(), filename.width as usize),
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
        .gauge_style(Style::default().fg(Color::Cyan).bg(Color::DarkGray));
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
    let bytes = if entry.ui_status() == TaskUiStatus::Done {
        format!("{} downloaded", human_bytes(snap.bytes_downloaded))
    } else {
        format!("{} / {size}", human_bytes(snap.bytes_downloaded))
    };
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
    let rate_eta = if entry.ui_status() == TaskUiStatus::Done {
        String::new()
    } else if active {
        format!("{speed}  ETA {eta}")
    } else {
        match entry.ui_status() {
            TaskUiStatus::Paused => "Paused · p resume",
            TaskUiStatus::Stopped => "Stopped · partial file retained",
            TaskUiStatus::Failed => "Failed · l details",
            _ => "Waiting for a slot",
        }
        .into()
    };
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
    let peak = format!("Peak {}   Blocks {blocks}", human_speed(snap.peak_speed));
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
    if spacious && area.width >= 72 {
        let group = format!("{peak}{endgame}");
        let [source, stats] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length(Line::from(group.as_str()).width() as u16),
        ])
        .areas(technical);
        frame.render_widget(
            Line::from(truncate(&host, source.width.saturating_sub(2) as usize)),
            source,
        );
        frame.render_widget(Line::from(group).right_aligned(), stats);
    } else {
        frame.render_widget(
            Line::from(truncate(&detail, technical.width as usize)),
            technical,
        );
    }
    if destination.height > 0 && !snap.filename.is_empty() {
        let label = "Saving to  ";
        frame.render_widget(
            Line::from(format!(
                "{label}{}",
                filename_label(
                    &snap.filename,
                    destination.width.saturating_sub(label.len() as u16) as usize
                )
            )),
            destination,
        );
    }
}

pub(super) fn render_detail_header(
    frame: &mut Frame,
    area: Rect,
    entry: &Entry,
    preference: layout::Preference,
    framed: bool,
) {
    let inner = if framed {
        let block = panel("Selected download").border_style(Style::default().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    } else {
        area
    };
    let Some(snap) = &entry.snapshot else {
        frame.render_widget(Paragraph::new("Waiting for task information…"), inner);
        return;
    };
    if inner.height < 10 {
        render_dense_details(frame, inner, entry);
        return;
    }
    let total = if snap.total_bytes > 0 {
        human_bytes(snap.total_bytes)
    } else {
        "unknown".into()
    };
    let bytes = if entry.ui_status() == TaskUiStatus::Done {
        human_bytes(snap.bytes_downloaded)
    } else {
        format!("{} / {total}", human_bytes(snap.bytes_downloaded))
    };
    let mut fields = vec![("Downloaded", bytes)];
    if entry.ui_status() == TaskUiStatus::Downloading {
        fields.push(("Speed", human_speed(snap.speed)));
        fields.push((
            "ETA",
            if snap.speed > 0 && snap.total_bytes > 0 {
                duration(snap.total_bytes.saturating_sub(snap.bytes_downloaded) / snap.speed)
            } else {
                "—".into()
            },
        ));
    }
    let host = url::Url::parse(&snap.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into());
    fields.push(("Source", host));
    let details = entry.control.presentation();
    if let Some(mode) = details.value("connections") {
        let value = match snap.connection_note.as_deref() {
            Some(note) if note.starts_with("Range requests unavailable") => {
                "Single stream · ranges unavailable".into()
            }
            Some(note) if note.starts_with("Size unavailable") => {
                "Single stream · unknown size".into()
            }
            Some(note) if note.starts_with("Small-file policy") => {
                format!("{} · small-file policy", snap.connections.len())
            }
            _ => format!("{} · {}", snap.connections.len(), mode.to_lowercase()),
        };
        fields.push(("Connections", value));
    }
    if let Some(rate) = details
        .value("max_download_rate")
        .filter(|rate| *rate != "Unlimited")
    {
        fields.push(("Speed limit", rate.into()));
    }
    if let Some(verification) = &details.verification {
        fields.push(("Verification", verification.clone()));
    }
    if entry.ui_status() == TaskUiStatus::Downloading && snap.bytes_downloaded == 0 {
        if let Some(phase) = &snap.phase {
            fields.insert(0, ("Phase", phase.clone()));
        }
    }
    fields.push(("Peak", human_speed(snap.peak_speed)));
    fields.push((
        "Blocks",
        if snap.total_blocks > 0 {
            format!("{}/{}", snap.completed_blocks, snap.total_blocks)
        } else {
            "—".into()
        },
    ));
    if snap.endgame {
        fields.push(("End-game", "Enabled".into()));
    }
    let destination_rows = if snap.filename.is_empty() {
        0
    } else if inner.height >= 12 {
        2
    } else {
        1
    };
    let gap = u16::from(inner.height as usize >= 3 + fields.len() + destination_rows + 2);
    let row = |y| Rect {
        y,
        height: 1,
        ..inner
    };
    let mut y = inner.y;
    let (state, color) = status(entry.ui_status());
    frame.render_widget(
        Line::from(Span::styled(
            filename_label(entry.label(), inner.width as usize),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        row(y),
    );
    y += 1;
    frame.render_widget(
        Line::from(Span::styled(state, Style::default().fg(color))),
        row(y),
    );
    y += 1 + gap;
    let [bar, percent] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(8)]).areas(row(y));
    y += 1 + gap;
    frame.render_widget(
        Gauge::default()
            .ratio(entry.progress().unwrap_or(0.0) / 100.0)
            .label("")
            .gauge_style(Style::default().fg(Color::Cyan).bg(Color::DarkGray)),
        bar,
    );
    frame.render_widget(
        Line::from(
            entry
                .progress()
                .map_or_else(|| "—".into(), |p| format!("{p:.1}%")),
        )
        .right_aligned(),
        percent,
    );
    let field_end = inner.bottom().saturating_sub(destination_rows as u16);
    // Tight detail panes combine the two technical counters before losing useful facts.
    if fields.len() > field_end.saturating_sub(y) as usize {
        let blocks = fields
            .iter()
            .find(|(key, _)| *key == "Blocks")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        fields.retain(|(key, _)| *key != "Blocks");
        if let Some((key, value)) = fields.iter_mut().find(|(key, _)| *key == "Peak") {
            *key = "Peak/Blocks";
            *value = format!("{value} · {blocks}");
        }
    }
    for (label, value) in fields {
        if y >= field_end {
            break;
        }
        let [key, val] =
            Layout::horizontal([Constraint::Length(12), Constraint::Fill(1)]).areas(row(y));
        y += 1;
        frame.render_widget(
            Line::from(label).style(Style::default().fg(Color::Gray)),
            key,
        );
        frame.render_widget(Line::from(filename_label(&value, val.width as usize)), val);
    }
    if preference == layout::Preference::Inspector {
        if let Some(reason) = entry.control.failure_reason() {
            if y < field_end {
                frame.render_widget(
                    Paragraph::new(reason)
                        .wrap(Wrap { trim: false })
                        .style(Style::default().fg(Color::Red)),
                    Rect {
                        y,
                        height: field_end - y,
                        ..inner
                    },
                );
            }
        }
    }
    if destination_rows == 2 {
        frame.render_widget(
            Line::from("Destination").style(Style::default().fg(Color::Gray)),
            row(field_end),
        );
        frame.render_widget(
            Line::from(filename_label(&snap.filename, inner.width as usize)),
            row(field_end + 1),
        );
    } else if destination_rows == 1 {
        frame.render_widget(
            Line::from(format!(
                "Destination {}",
                filename_label(&snap.filename, inner.width.saturating_sub(12) as usize)
            )),
            row(field_end),
        );
    }
}

/// Short terminals retain vertical rate/ETA reading without sacrificing technical facts.
fn render_dense_details(frame: &mut Frame, area: Rect, entry: &Entry) {
    let Some(snap) = &entry.snapshot else {
        return;
    };
    let (state, color) = status(entry.ui_status());
    let total = if snap.total_bytes > 0 {
        human_bytes(snap.total_bytes)
    } else {
        "unknown".into()
    };
    let bytes = if entry.ui_status() == TaskUiStatus::Done {
        format!("{} downloaded", human_bytes(snap.bytes_downloaded))
    } else {
        format!("{} / {total}", human_bytes(snap.bytes_downloaded))
    };
    let host = url::Url::parse(&snap.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                filename_label(entry.label(), area.width.saturating_sub(10) as usize),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" {state}"), Style::default().fg(color)),
        ]),
        Line::default(),
        Line::from(bytes),
    ];
    if entry.ui_status() == TaskUiStatus::Downloading {
        lines.push(Line::from(format!("Speed  {}", human_speed(snap.speed))));
        lines.push(Line::from(format!(
            "ETA    {}",
            if snap.speed > 0 && snap.total_bytes > 0 {
                duration(snap.total_bytes.saturating_sub(snap.bytes_downloaded) / snap.speed)
            } else {
                "—".into()
            }
        )));
    }
    lines.push(Line::from(format!("Source {host}")));
    lines.push(Line::from(format!(
        "Peak {} · Blocks {}/{}",
        human_speed(snap.peak_speed),
        snap.completed_blocks,
        snap.total_blocks
    )));
    frame.render_widget(Paragraph::new(lines), area);
    let progress = Rect {
        y: area.y + 1,
        height: 1,
        ..area
    };
    let [bar, percent] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(8)]).areas(progress);
    frame.render_widget(
        Gauge::default()
            .ratio(entry.progress().unwrap_or(0.0) / 100.0)
            .label("")
            .gauge_style(Style::default().fg(Color::Cyan).bg(Color::DarkGray)),
        bar,
    );
    frame.render_widget(
        Line::from(
            entry
                .progress()
                .map_or_else(|| "—".into(), |p| format!("{p:.1}%")),
        )
        .right_aligned(),
        percent,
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
