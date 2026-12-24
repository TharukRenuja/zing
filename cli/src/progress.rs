//! Shared progress-bar rendering.
//!
//! Standalone downloads render [`zing_core::engine::EngineEvent`] directly,
//! while daemon mode receives the same events as JSON over a socket. Both feed
//! the same [`BarDisplay`] so the two paths cannot drift apart.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use indicatif::{MultiProgress, ProgressBar};

/// Registry for the active progress display.
///
/// Interactive prompts and log writes must suspend the bars: indicatif redraws
/// on a timer, so text written straight to stderr is erased within a frame.
static PROGRESS_DISPLAY: OnceLock<Mutex<Option<Arc<MultiProgress>>>> = OnceLock::new();

pub fn progress_display() -> &'static Mutex<Option<Arc<MultiProgress>>> {
    PROGRESS_DISPLAY.get_or_init(|| Mutex::new(None))
}

fn publish(mp: &Arc<MultiProgress>) {
    if let Ok(mut slot) = progress_display().lock() {
        *slot = Some(Arc::clone(mp));
    }
}

/// Run `f` with the progress bars suspended so its output stays visible.
pub fn without_progress<T>(f: impl FnOnce() -> T) -> T {
    // `try_lock` so a write racing the display registration cannot deadlock.
    let display = progress_display().try_lock().ok().and_then(|g| g.clone());
    match display {
        Some(mp) => mp.suspend(f),
        None => f(),
    }
}

/// How much of the layout fits in the current terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarLayout {
    /// Two full lines with every field.
    Wide,
    /// Two lines, smaller sizes and no block count.
    Medium,
    /// Two compact lines with the essentials only.
    Narrow,
}

impl BarLayout {
    pub fn for_width(width: usize) -> Self {
        match width {
            0..=59 => Self::Narrow,
            60..=95 => Self::Medium,
            _ => Self::Wide,
        }
    }
}

/// Right-hand status text for the first line: block count, connections, and
/// the end-game marker. Fields that do not apply are dropped so the line stays
/// readable instead of showing `0/0 blocks`.
pub fn status_text(
    connections: usize,
    completed_blocks: u32,
    total_blocks: u32,
    endgame: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if total_blocks > 0 {
        parts.push(format!("{completed_blocks}/{total_blocks} blocks"));
    }
    if connections > 0 {
        parts.push(if connections == 1 {
            "1 conn".to_string()
        } else {
            format!("{connections} conns")
        });
    }
    if endgame {
        parts.push("endgame".to_string());
    }
    parts.join("  ·  ")
}

/// Bar glyph sets. The first is the default; the others are one line of config
/// away in [`bar_style_for`].
pub const BAR_GLYPHS: [(&str, &str, &str); 4] = [
    ("=", ">", "."), // classic: [========>......]
    ("█", "█", "░"), // solid blocks
    ("━", "━", "╌"), // rounded
    ("▰", "▰", "▱"), // thin blocks
];

/// Build the two-line style for a layout tier and glyph set.
fn bar_style_for(layout: BarLayout, glyphs: (&str, &str, &str)) -> indicatif::ProgressStyle {
    let (fill, head, empty) = glyphs;
    let line1 = match layout {
        BarLayout::Narrow => "{prefix:.bold} {wide_msg:>}",
        _ => "{prefix:.bold}{wide_msg:>}",
    };
    let line2 = match layout {
        BarLayout::Wide => {
            "  [{wide_bar:.cyan}] {percent:>3}%  {bytes}/{total_bytes}  \
             {bytes_per_sec}  ETA {eta}  elapsed {elapsed}"
        }
        BarLayout::Medium => {
            "  [{wide_bar:.cyan}] {percent:>3}%  {bytes}/{total_bytes}  \
             {bytes_per_sec}  ETA {eta}"
        }
        BarLayout::Narrow => "  [{wide_bar:.cyan}] {percent:>3}%  {bytes_per_sec}",
    };
    indicatif::ProgressStyle::default_bar()
        .template(&format!("{line1}\n{line2}"))
        .unwrap_or_else(|_| indicatif::ProgressStyle::default_bar())
        .progress_chars(&format!("{fill}{head}{empty}"))
}

/// The style for downloads whose total size is unknown.
fn bar_style_unknown(layout: BarLayout) -> indicatif::ProgressStyle {
    let line1 = "{prefix:.bold}{wide_msg:>}";
    let line2 = match layout {
        BarLayout::Narrow => "  [{wide_bar:.cyan}] {bytes}  {bytes_per_sec}",
        _ => "  [{wide_bar:.cyan}] {bytes}  {bytes_per_sec}  elapsed {elapsed}",
    };
    indicatif::ProgressStyle::default_bar()
        .template(&format!("{line1}\n{line2}"))
        .unwrap_or_else(|_| indicatif::ProgressStyle::default_bar())
        .progress_chars("=>.")
}

pub fn terminal_width() -> usize {
    usize::from(console::Term::stderr().size().1).max(1)
}

/// Everything the bar needs about one transfer, independent of where the
/// event came from.
#[derive(Debug, Clone, Default)]
pub struct ProgressView {
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    #[allow(dead_code)]
    pub speed_bytes_per_sec: f64,
    pub connections: usize,
    pub completed_blocks: u32,
    pub total_blocks: u32,
    pub endgame: bool,
}

/// The trailing file name, without its directory.
///
/// The directory is the same for every file in a run and the user already
/// chose it, so spending bar columns on it pushes the status off the edge and
/// eats into the part that actually identifies the file.
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// Shorten a name to `max` display columns, keeping the tail.
///
/// The tail is what identifies a file — its extension and the end of a
/// generated token — so a long name loses its head rather than its end, and the
/// cut is marked so it is obvious the name is not whole.
pub fn truncate_name(name: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if console::measure_text_width(name) <= max {
        return name.to_owned();
    }
    if max <= 3 {
        return console::truncate_str(name, max, "").into_owned();
    }
    let budget = max - 3;
    let head_budget = (budget / 4).max(1);
    let head = console::truncate_str(name, head_budget, "");
    let mut tail = Vec::new();
    let mut used = 0;
    for glyph in name.graphemes(true).rev() {
        let width = console::measure_text_width(glyph);
        if used + width > budget - head_budget {
            break;
        }
        used += width;
        tail.push(glyph);
    }
    tail.reverse();
    format!("{head}...{}", tail.concat())
}

/// Leave two columns free for the terminal's Ctrl+C echo, and turn the
/// reported width into real line breaks ourselves. indicatif 0.18.6 formats
/// each line to the reported width and relies on terminal wrapping between
/// them; since the physical terminal is wider, it has to be told where the
/// line ends instead.
#[derive(Debug)]
struct ProgressTerminal {
    term: console::Term,
    col: AtomicU16,
}

impl ProgressTerminal {
    fn new(term: console::Term) -> Self {
        Self {
            term,
            col: AtomicU16::new(0),
        }
    }
}

impl indicatif::TermLike for ProgressTerminal {
    fn width(&self) -> u16 {
        self.term.size().1.saturating_sub(2).max(1)
    }
    fn height(&self) -> u16 {
        self.term.size().0
    }
    fn move_cursor_up(&self, n: usize) -> std::io::Result<()> {
        self.term.move_cursor_up(n)
    }
    fn move_cursor_down(&self, n: usize) -> std::io::Result<()> {
        self.term.move_cursor_down(n)
    }
    fn move_cursor_right(&self, n: usize) -> std::io::Result<()> {
        self.term.move_cursor_right(n)
    }
    fn move_cursor_left(&self, n: usize) -> std::io::Result<()> {
        self.term.move_cursor_left(n)
    }
    fn write_line(&self, s: &str) -> std::io::Result<()> {
        if !s.is_empty() {
            self.write_str(s)?;
        }
        self.term.write_str("\r\n")?;
        self.col.store(0, Ordering::Relaxed);
        Ok(())
    }
    fn write_str(&self, s: &str) -> std::io::Result<()> {
        if s.is_empty() {
            return Ok(());
        }
        if s == "\r" {
            self.col.store(0, Ordering::Relaxed);
            return self.term.write_str(s);
        }
        let width = self.width();
        if self.col.load(Ordering::Relaxed) >= width {
            self.term.write_str("\r\n")?;
            self.col.store(0, Ordering::Relaxed);
        }
        self.term.write_str(s)?;
        let added = console::measure_text_width(s).min(u16::MAX as usize) as u16;
        let col = self
            .col
            .load(Ordering::Relaxed)
            .saturating_add(added)
            .min(width);
        self.col.store(col, Ordering::Relaxed);
        Ok(())
    }
    fn clear_line(&self) -> std::io::Result<()> {
        self.col.store(0, Ordering::Relaxed);
        self.term.clear_line()
    }
    fn flush(&self) -> std::io::Result<()> {
        self.term.flush()
    }
}

/// Per-task render state.
struct Entry {
    bar: ProgressBar,
    total: Option<u64>,
    layout: BarLayout,
    /// Set while frozen by a pause, so the tick can be restarted on resume.
    paused: bool,
    /// Most recent pre-transfer stage, shown until real progress arrives.
    phase: Option<String>,
    /// The full name, re-truncated on every tick. The prefix is not width
    /// limited by indicatif, so a long name would push the right-hand status off
    /// the edge; keeping the whole name here means a resize can re-truncate it.
    name: String,
}

/// Renders one bar per task and adapts as the terminal changes size.
pub struct BarDisplay {
    mp: Arc<MultiProgress>,
    bars: HashMap<u64, Entry>,
    /// Tasks that have already reported their outcome. Their bars are gone, and
    /// any event still in flight for them must not bring the bar back.
    finished: std::collections::HashSet<u64>,
    glyphs: (&'static str, &'static str, &'static str),
    width: usize,
    layout: BarLayout,
}

impl BarDisplay {
    pub fn new() -> Self {
        let terminal = console::Term::stderr();
        let target = if terminal.is_term() {
            indicatif::ProgressDrawTarget::term_like(Box::new(ProgressTerminal::new(terminal)))
        } else {
            indicatif::ProgressDrawTarget::hidden()
        };
        let mp = Arc::new(MultiProgress::with_draw_target(target));
        publish(&mp);
        let width = terminal_width().saturating_sub(2).max(1);
        Self {
            mp,
            bars: HashMap::new(),
            finished: std::collections::HashSet::new(),
            glyphs: BAR_GLYPHS[0],
            width,
            layout: BarLayout::for_width(width),
        }
    }

    /// Start (or restart) a task's bar.
    ///
    /// TaskCreated is re-emitted on each resume cycle, so an existing bar is
    /// reused rather than orphaned: a bar dropped from the map stays registered
    /// with the MultiProgress and keeps rendering, which is how one task came
    /// to look like two.
    pub fn on_created(&mut self, id: u64, name: &str) {
        if self.finished.contains(&id) {
            return;
        }
        let layout = self.layout;
        let width = self.width;
        let entry = self.bars.entry(id).or_insert_with(|| {
            let bar = ProgressBar::hidden();
            bar.set_style(bar_style_unknown(layout));
            let bar = self.mp.add(bar);
            bar.enable_steady_tick(std::time::Duration::from_millis(100));
            Entry {
                bar,
                total: None,
                layout,
                paused: false,
                phase: None,
                name: String::new(),
            }
        });
        entry.name = base_name(name).to_string();
        // The status is not known yet, so leave the right-hand side free.
        Self::set_prefix(entry, width, 0);
        entry.bar.set_style(bar_style_unknown(entry.layout));
        entry.bar.set_length(0);
        entry.total = None;
        entry.paused = false;
        entry.phase = None;
    }

    /// Adopt the name the engine settled on.
    ///
    /// The name first seen comes from the URL, which for many download links is
    /// an opaque token rather than the file name. The real one only arrives with
    /// Content-Disposition, so without this the bar keeps naming a file the user
    /// never asked for.
    pub fn on_renamed(&mut self, id: u64, filename: &str) {
        if let Some(entry) = self.bars.get_mut(&id) {
            entry.name = base_name(filename).to_string();
            let width = self.width;
            Self::set_prefix(entry, width, 0);
        }
    }

    /// Record a pre-transfer stage, shown until real progress arrives.
    pub fn on_phase(&mut self, id: u64, phase: &str) {
        if let Some(entry) = self.bars.get_mut(&id) {
            entry.phase = Some(phase.to_string());
            entry.bar.set_message(format!("{phase}…"));
        }
    }

    /// `name` is used only if the bar has to be created here, which happens
    /// when the daemon subscription opened after `TaskCreated` was emitted and
    /// so the name from that event was never seen.
    pub fn on_progress(&mut self, id: u64, name: Option<&str>, view: &ProgressView) {
        // A task that has already reported its outcome must not be drawn again:
        // progress events are broadcast, so a frame that was queued before the
        // closing line still arrives afterwards and would redraw the bar over
        // the line that replaced it.
        if self.finished.contains(&id) {
            return;
        }
        // Re-read the width every tick so a resize is picked up live.
        let now = terminal_width().saturating_sub(2).max(1);
        if now != self.width {
            self.width = now;
            self.layout = BarLayout::for_width(now);
        }
        let layout = self.layout;

        if !self.bars.contains_key(&id) {
            // The daemon subscribe race can drop TaskCreated; create the bar now
            // rather than rendering nothing at all.
            self.on_created(id, name.unwrap_or_default());
        }
        let glyphs = self.glyphs;
        let width = self.width;
        if let Some(entry) = self.bars.get_mut(&id) {
            Self::apply(entry, view, layout, glyphs, width);
        }
    }

    /// Fit the name to whatever the right-hand status leaves over.
    ///
    /// `wide_msg` right-aligns whatever it is given, but the prefix is not width
    /// limited, so an untruncated name pushes the status off the right edge
    /// instead of being clipped. Budgeting the name against the status keeps
    /// both halves on screen at any width.
    fn set_prefix(entry: &mut Entry, width: usize, status_cols: usize) {
        // One column of gap, so the two halves never touch.
        let avail = width.saturating_sub(status_cols + 2);
        entry
            .bar
            .set_prefix(format!(" {}", truncate_name(&entry.name, avail)));
    }

    fn apply(
        entry: &mut Entry,
        view: &ProgressView,
        layout: BarLayout,
        glyphs: (&'static str, &'static str, &'static str),
        width: usize,
    ) {
        let stats = status_text(
            view.connections,
            view.completed_blocks,
            view.total_blocks,
            view.endgame,
        );
        // Before any bytes move there is nothing to report, so show the current
        // stage instead of an empty right-hand side.
        let mut newly_sized = false;
        if entry.total.is_none() {
            if let Some(t) = view.total_bytes.filter(|t| *t > 0) {
                entry.total = Some(t);
                // Without this the bar length stays 0 and indicatif reports 100%
                // at every position.
                entry.bar.set_length(t);
                newly_sized = true;
            }
        }

        let status = if entry.total.is_none() && view.bytes_downloaded == 0 {
            match entry.phase.clone() {
                Some(phase) => format!("{phase}…"),
                None => stats,
            }
        } else {
            stats
        };
        entry.phase = None;

        Self::set_prefix(entry, width, console::measure_text_width(&status));

        if entry.paused {
            entry
                .bar
                .enable_steady_tick(std::time::Duration::from_millis(100));
            entry.paused = false;
        }
        entry.bar.set_position(view.bytes_downloaded);
        entry.bar.set_message(status);

        if entry.layout != layout || newly_sized {
            entry.layout = layout;
            entry.bar.set_style(match entry.total {
                Some(_) => bar_style_for(layout, glyphs),
                None => bar_style_unknown(layout),
            });
        }
    }

    /// Clear the bar rather than finishing it: `finish()` forces the position
    /// to the bar length, and a two-line leftover reads as a second bar. The
    /// per-file summary line is printed separately.
    pub fn on_completed(&mut self, id: u64) {
        self.finished.insert(id);
        if let Some(entry) = self.bars.remove(&id) {
            entry.bar.disable_steady_tick();
            entry.bar.finish_and_clear();
            self.mp.remove(&entry.bar);
        }
    }

    /// Freeze the bar where it actually stopped. `finish()` would render an
    /// interrupted download as 100%.
    pub fn on_paused(&mut self, id: u64) {
        if let Some(entry) = self.bars.get_mut(&id) {
            entry.bar.set_message("paused".to_string());
            entry.bar.disable_steady_tick();
            entry.paused = true;
        }
    }

    pub fn on_failed(&mut self, id: u64) {
        self.finished.insert(id);
        if let Some(entry) = self.bars.remove(&id) {
            entry.bar.disable_steady_tick();
            entry.bar.finish_and_clear();
            self.mp.remove(&entry.bar);
        }
    }

    /// Print the closing lines for a task, replacing its bar.
    ///
    /// The bar goes first so the line does not land under something about to be
    /// torn down, and the task is marked finished so late progress frames cannot
    /// redraw over it. The lines go through the display rather than straight to
    /// stderr, because only the display knows how many rows its bars are holding.
    #[cfg(test)]
    pub fn print_final(&mut self, id: u64, lines: &[String]) {
        self.finished.insert(id);
        if let Some(entry) = self.bars.remove(&id) {
            entry.bar.disable_steady_tick();
            entry.bar.finish_and_clear();
            self.mp.remove(&entry.bar);
        }
        for line in lines {
            if self.mp.is_hidden() {
                eprintln!("{line}");
            } else {
                // Give the blank separator a visual cell so it remains a
                // full row when indicatif accounts for wrapped output.
                let _ = self.mp.println(if line.is_empty() { " " } else { line });
            }
        }
    }

    pub fn finish_all(&mut self) {
        for (_, entry) in self.bars.drain() {
            entry.bar.disable_steady_tick();
            entry.bar.finish_and_clear();
            self.mp.remove(&entry.bar);
        }
    }
}

impl Default for BarDisplay {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BarDisplay {
    fn drop(&mut self) {
        // Unregister, and release the lines the draw target still owns, so
        // anything printed afterwards lands in a clean terminal. Without this a
        // summary written while the bars are up gets erased when the display
        // drops.
        if let Ok(mut slot) = progress_display().lock() {
            *slot = None;
        }
        let _ = self.mp.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_picks_layout_tier() {
        assert_eq!(BarLayout::for_width(0), BarLayout::Narrow);
        assert_eq!(BarLayout::for_width(40), BarLayout::Narrow);
        assert_eq!(BarLayout::for_width(59), BarLayout::Narrow);
        assert_eq!(BarLayout::for_width(60), BarLayout::Medium);
        assert_eq!(BarLayout::for_width(95), BarLayout::Medium);
        assert_eq!(BarLayout::for_width(96), BarLayout::Wide);
        assert_eq!(BarLayout::for_width(200), BarLayout::Wide);
    }

    #[test]
    fn status_hides_fields_that_do_not_apply() {
        // Streaming has no block map: blocks are omitted, not shown as 0/0.
        assert_eq!(status_text(1, 0, 0, false), "1 conn");
        assert_eq!(
            status_text(4, 846, 3200, false),
            "846/3200 blocks  ·  4 conns"
        );
        assert_eq!(
            status_text(4, 3199, 3200, true),
            "3199/3200 blocks  ·  4 conns  ·  endgame"
        );
    }

    #[test]
    fn status_pluralises_connections() {
        assert_eq!(status_text(1, 0, 0, false), "1 conn");
        assert_eq!(status_text(2, 0, 0, false), "2 conns");
    }

    #[test]
    fn every_layout_builds_all_glyph_sets() {
        for layout in [BarLayout::Wide, BarLayout::Medium, BarLayout::Narrow] {
            for glyphs in BAR_GLYPHS {
                let _ = bar_style_for(layout, glyphs);
                let _ = bar_style_unknown(layout);
            }
        }
    }

    #[test]
    fn long_names_are_shortened_and_keep_their_tail() {
        // A generated name is told apart by its end, so the cut keeps the tail.
        let long = "gAAAAABqukLmxGwnsCJ7J9ZHWJvHTJur-qcxHZHxGx2xyU1IsVTqVy8_GGCHsELy6CZm0H8q4xho84Q9JgrEhql7gU5X90xH0qvKs-vKXQpPGd1Sgp4JomQ=";
        let short = truncate_name(long, 40);
        assert!(short.chars().count() <= 40, "{}", short.chars().count());
        assert!(short.contains("..."), "{short}");
        assert!(long.ends_with(&short[short.len() - 10..]), "{short}");

        // A name that already fits is left alone, including its exact width.
        assert_eq!(truncate_name("movie.mkv", 40), "movie.mkv");
        assert_eq!(truncate_name("exactly-ten", 12), "exactly-ten");
        // Degenerate budgets must not panic.
        assert_eq!(truncate_name("abc", 0), "");
        assert_eq!(truncate_name("abcdef", 3), "abc");
    }

    #[test]
    fn base_name_drops_the_directory() {
        assert_eq!(base_name("/home/u/Downloads/movie.mkv"), "movie.mkv");
        assert_eq!(base_name("relative/movie.mkv"), "movie.mkv");
        assert_eq!(base_name(r"C:\Users\u\movie.mkv"), "movie.mkv");
        // A bare name, a trailing slash, and an empty path must not panic.
        assert_eq!(base_name("movie.mkv"), "movie.mkv");
        assert_eq!(base_name("/a/b/"), "b");
        assert_eq!(base_name(""), "");
    }

    #[test]
    fn a_renamed_task_drops_the_guessed_name() {
        let mut d = BarDisplay::new();
        d.on_created(5, "gAAAAABqukLmxGwnsCJ7J9ZHWJvHTJur-longtoken");
        d.on_renamed(5, "/home/u/Downloads/movie.mkv");
        let entry = d.bars.get(&5).unwrap();
        assert_eq!(entry.name, "movie.mkv");
        assert!(entry.bar.prefix().to_string().contains("movie.mkv"));
    }

    #[test]
    fn a_reported_task_is_never_drawn_again() {
        // Progress events are broadcast, so a frame queued before the closing
        // line still arrives after it. Redrawing then would put the bar back
        // over the line that replaced it.
        let mut d = BarDisplay::new();
        d.on_created(3, "movie.mkv");
        d.on_progress(3, None, &ProgressView::default());
        d.print_final(3, &["done".to_string()]);
        assert!(d.bars.is_empty(), "the bar must be gone");

        // Late frames must not resurrect it.
        d.on_progress(3, Some("movie.mkv"), &ProgressView::default());
        d.on_created(3, "movie.mkv");
        d.on_renamed(3, "other.mkv");
        assert!(d.bars.is_empty(), "a reported task must stay gone");
    }

    #[test]
    fn display_handles_progress_without_task_created() {
        // The daemon subscribe race can drop TaskCreated; progress must still
        // produce a bar rather than nothing.
        let mut d = BarDisplay::new();
        d.on_progress(7, Some("late.bin"), &ProgressView::default());
        assert!(d.bars.contains_key(&7));
        assert_eq!(
            d.bars.get(&7).unwrap().bar.prefix().to_string().trim(),
            "late.bin"
        );
    }

    #[test]
    fn recreate_reuses_one_bar_per_task() {
        let mut d = BarDisplay::new();
        d.on_created(1, "a.iso");
        d.on_created(1, "a.iso");
        assert_eq!(d.bars.len(), 1, "re-creating must not orphan a bar");
    }

    #[test]
    fn completed_clears_the_bar() {
        let mut d = BarDisplay::new();
        d.on_created(2, "b.iso");
        d.on_completed(2);
        d.on_progress(2, Some("late.bin"), &ProgressView::default());
        assert!(d.bars.is_empty());
    }
}

#[cfg(test)]
mod terminal_cleanup_tests {
    use super::*;
    use indicatif::{InMemoryTerm, ProgressDrawTarget, TermLike};
    #[test]
    fn multiple_interrupted_bars_leave_only_final_lines_and_a_clean_prompt() {
        for width in [40, 80, 120] {
            let term = InMemoryTerm::new(40, width);
            term.write_line("COMMAND").unwrap();
            let mut display = BarDisplay::new();
            display.width = width as usize;
            display.layout = BarLayout::for_width(width as usize);
            display
                .mp
                .set_draw_target(ProgressDrawTarget::term_like_with_hz(
                    Box::new(term.clone()),
                    255,
                ));
            for id in 1..=3 {
                display.on_created(id, "long-文件-©-download-with-a-very-long-name.bin");
                display.on_progress(
                    id,
                    None,
                    &ProgressView {
                        bytes_downloaded: 1024,
                        total_bytes: Some(4096),
                        connections: 1,
                        ..Default::default()
                    },
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            for id in 1..=3 {
                display.on_paused(id);
                display.print_final(id, &[format!("Paused file-{id}")]);
            }
            display.finish_all();
            drop(display);
            term.write_line("PROMPT").unwrap();
            let screen = term.contents();
            assert_eq!(
                screen.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
                vec![
                    "COMMAND",
                    "Paused file-1",
                    "Paused file-2",
                    "Paused file-3",
                    "PROMPT"
                ],
                "width {width}:\n{screen}"
            );
        }
    }
}
