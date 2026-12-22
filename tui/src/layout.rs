use ratatui::layout::{Constraint, Layout, Rect};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    #[default]
    Classic,
    Compact,
    Inspector,
}
impl Preference {
    pub fn next(self) -> Self {
        match self {
            Self::Classic => Self::Compact,
            Self::Compact => Self::Inspector,
            Self::Inspector => Self::Classic,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Compact => "compact",
            Self::Inspector => "inspector",
        }
    }
}
impl std::str::FromStr for Preference {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "classic" => Ok(Self::Classic),
            "compact" => Ok(Self::Compact),
            "inspector" => Ok(Self::Inspector),
            _ => Err(format!("Unknown TUI layout: {value}")),
        }
    }
}

const MIN_WIDTH: u16 = 40;
const MIN_HEIGHT: u16 = 20;

pub struct UnifiedRects {
    pub title: Rect,
    pub header: Rect,
    pub connections: Rect,
    pub tasks: Rect,
    pub activity: Rect,
    pub footer: Rect,
}

/// Reserve navigation space before allocating the selected task's diagnostics.
pub fn unified(
    area: Rect,
    connection_count: usize,
    task_count: usize,
    input: bool,
    preference: Preference,
    activity_lines: usize,
) -> Option<UnifiedRects> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    if area.width >= 100 {
        // Diagnostics need rows, not a percentage of an arbitrarily tall terminal.
        let connection_height = connection_count.saturating_add(3).clamp(4, 12) as u16;
        let task_rows = if preference == Preference::Inspector {
            2
        } else {
            1
        };
        let task_height = task_count
            .saturating_mul(task_rows)
            .saturating_add(3)
            .clamp(6, 14) as u16;
        let desired = match preference {
            Preference::Classic => 7 + connection_height.max(task_height),
            Preference::Compact => 1 + 6.max(task_height) + connection_height,
            Preference::Inspector => task_height.max(7 + connection_height),
        };
        let body_height = desired.min(area.height.saturating_sub(5));
        let activity_height = (activity_lines.saturating_add(2).clamp(3, 7) as u16)
            .min(area.height.saturating_sub(body_height + 2));
        let [title, body, activity, _, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(body_height),
            Constraint::Length(activity_height),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);
        let (header, connections, tasks) = match preference {
            Preference::Classic => {
                let [header, _, lower] = Layout::vertical([
                    Constraint::Length(6),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(body);
                let [connections, _, tasks] = Layout::horizontal([
                    Constraint::Percentage(48),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(lower);
                (
                    header,
                    Rect {
                        height: connection_height.min(connections.height),
                        ..connections
                    },
                    Rect {
                        height: task_height.min(tasks.height),
                        ..tasks
                    },
                )
            }
            Preference::Compact => {
                let [upper, _, connections] = Layout::vertical([
                    Constraint::Min(6),
                    Constraint::Length(1),
                    Constraint::Length(connection_height),
                ])
                .areas(body);
                let [header, _, tasks] = Layout::horizontal([
                    Constraint::Percentage(48),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(upper);
                (
                    Rect {
                        height: 6,
                        ..header
                    },
                    connections,
                    tasks,
                )
            }
            Preference::Inspector => {
                let [tasks, _, right] = Layout::horizontal([
                    Constraint::Percentage(34),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(body);
                let tasks = Rect {
                    height: task_height.min(tasks.height),
                    ..tasks
                };
                let [header, _, connections] = Layout::vertical([
                    Constraint::Length(6),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(right);
                (header, connections, tasks)
            }
        };
        return Some(UnifiedRects {
            title,
            header,
            connections,
            tasks,
            activity,
            footer,
        });
    }
    let header_height = if area.width < 64 { 7 } else { 6 };
    let activity_height = if input && area.height >= 22 { 3 } else { 1 };
    let connection_budget = area
        .height
        .saturating_sub(1 + header_height + 6 + activity_height + 1);
    let connection_height = (connection_count.saturating_add(4).min(9) as u16)
        .max(3)
        .min(connection_budget);
    let [title, header, connections, tasks, activity, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(header_height),
        Constraint::Length(connection_height),
        Constraint::Min(6),
        Constraint::Length(activity_height),
        Constraint::Length(1),
    ])
    .areas(area);
    Some(UnifiedRects {
        title,
        header,
        connections,
        tasks,
        activity,
        footer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_survives_small_terminals_and_url_entry() {
        for (width, height) in [(40, 20), (80, 24), (120, 36)] {
            for input in [false, true] {
                let area = Rect::new(3, 5, width, height);
                let rects = unified(area, 16, 3, input, Preference::Classic, 0).unwrap();
                assert!(rects.tasks.height >= 6, "{width}x{height}, input={input}");
                assert!(rects.connections.height >= 4);
                assert_eq!(rects.footer.bottom(), area.bottom());
                if width < 100 {
                    assert_eq!(rects.connections.bottom(), rects.tasks.top());
                }
                assert!(rects.tasks.bottom() <= rects.activity.top());
            }
        }
    }

    #[test]
    fn rejects_unusable_terminal_sizes() {
        assert!(unified(Rect::new(0, 0, 39, 24), 4, 3, false, Preference::Classic, 0).is_none());
        assert!(unified(Rect::new(0, 0, 80, 19), 4, 3, false, Preference::Classic, 0).is_none());
    }
}

#[cfg(test)]
mod density_tests {
    use super::*;
    #[test]
    fn sparse_downloads_do_not_expand_panels_to_fill_tall_terminals() {
        for preference in [
            Preference::Classic,
            Preference::Compact,
            Preference::Inspector,
        ] {
            let rects = unified(Rect::new(0, 0, 120, 60), 1, 1, false, preference, 0).unwrap();
            assert!(rects.header.height <= 7);
            assert!(rects.connections.height <= 6);
            assert!(rects.tasks.height <= 6);
            assert!(rects.activity.height >= 3);
        }
    }
}
