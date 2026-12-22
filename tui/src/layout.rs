use ratatui::layout::{Constraint, Layout, Rect};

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
pub fn unified(area: Rect, connection_count: usize, input: bool) -> Option<UnifiedRects> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let header_height = if area.width < 64 { 5 } else { 4 };
    let activity_height = if input { 3 } else { 1 };
    let connection_budget = area
        .height
        .saturating_sub(1 + header_height + 6 + activity_height + 1);
    let connection_height = (connection_count.saturating_add(3).min(9) as u16)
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
                let rects = unified(area, 16, input).unwrap();
                assert!(rects.tasks.height >= 6, "{width}x{height}, input={input}");
                assert!(rects.connections.height >= 4);
                assert_eq!(rects.footer.bottom(), area.bottom());
                assert_eq!(rects.connections.bottom(), rects.tasks.top());
                assert_eq!(rects.tasks.bottom(), rects.activity.top());
            }
        }
    }

    #[test]
    fn rejects_unusable_terminal_sizes() {
        assert!(unified(Rect::new(0, 0, 39, 24), 4, false).is_none());
        assert!(unified(Rect::new(0, 0, 80, 19), 4, false).is_none());
    }
}
