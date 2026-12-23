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

/// Geometry follows terminal dimensions only. Queue and log updates never move panels.
pub fn unified(area: Rect, input: bool, preference: Preference) -> Option<UnifiedRects> {
    unified_with_context(area, input, preference, false)
}
pub fn unified_with_context(
    area: Rect,
    input: bool,
    preference: Preference,
    context: bool,
) -> Option<UnifiedRects> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let activity_height = if area.height >= 32 {
        5
    } else if area.height >= 24 || (input && area.height >= 22) {
        3
    } else {
        1
    };
    let [title, body, activity, footer] = Layout::vertical([
        Constraint::Length(if context && area.height >= 24 { 2 } else { 1 }),
        Constraint::Fill(1),
        Constraint::Length(activity_height),
        Constraint::Length(1),
    ])
    .areas(area);
    let connection_height = (area.height / 5).clamp(4, 10);
    let header_height = |width: u16| if width < 48 { 7 } else { 6 };
    let (header, connections, tasks) = if area.width < 100 {
        let [header, connections, tasks] = Layout::vertical([
            Constraint::Length(if preference != Preference::Classic && area.height >= 24 {
                if area.height >= 32 {
                    14
                } else {
                    9
                }
            } else if preference == Preference::Classic && area.height >= 24 {
                if area.width >= 72 {
                    9
                } else {
                    8
                }
            } else {
                header_height(body.width)
            }),
            Constraint::Length(if preference != Preference::Classic && area.height >= 24 {
                4
            } else {
                connection_height
            }),
            Constraint::Min(6),
        ])
        .areas(body);
        (header, connections, tasks)
    } else {
        match preference {
            Preference::Classic => {
                let [header, _, lower] = Layout::vertical([
                    Constraint::Length(if area.height >= 24 {
                        9
                    } else {
                        header_height(body.width)
                    }),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(body);
                let [left, _, tasks] = Layout::horizontal([
                    Constraint::Percentage(40),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(lower);
                (header, left, tasks)
            }
            Preference::Compact => {
                let [left, _, tasks] = Layout::horizontal([
                    Constraint::Percentage(44),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(body);
                let [header, _, connections] = Layout::vertical([
                    Constraint::Length(if body.height >= 21 {
                        16
                    } else if body.height >= 19 {
                        14
                    } else {
                        12
                    }),
                    Constraint::Length(1),
                    Constraint::Min(4),
                ])
                .areas(left);
                (header, connections, tasks)
            }
            Preference::Inspector => {
                let [tasks, _, right] = Layout::horizontal([
                    Constraint::Percentage(42),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(body);
                let [header, _, lower] = Layout::vertical([
                    Constraint::Length(16.min(right.height.saturating_sub(5))),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(right);
                (header, lower, tasks)
            }
        }
    };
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
                let rects = unified(area, input, Preference::Classic).unwrap();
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
        assert!(unified(Rect::new(0, 0, 39, 24), false, Preference::Classic).is_none());
        assert!(unified(Rect::new(0, 0, 80, 19), false, Preference::Classic).is_none());
    }
}

#[cfg(test)]
mod responsive_tests {
    use super::*;
    #[test]
    fn list_fills_remaining_space_and_activity_stays_above_footer() {
        for preference in [
            Preference::Classic,
            Preference::Compact,
            Preference::Inspector,
        ] {
            for (w, h) in [(40, 20), (80, 24), (100, 20), (120, 36), (180, 60)] {
                let area = Rect::new(3, 5, w, h);
                let r = unified(area, false, preference).unwrap();
                assert_eq!(r.activity.bottom(), r.footer.top());
                assert_eq!(r.footer.bottom(), area.bottom());
                assert!(r.header.height <= 16);
                assert!(r.tasks.height >= 6);
                assert!(r.connections.height >= 4);
                for rect in [r.header, r.connections, r.tasks, r.activity] {
                    assert_eq!(rect.intersection(area), rect);
                }
                if h >= 36 {
                    assert!(r.tasks.height > h / 2);
                }
            }
        }
    }
}
