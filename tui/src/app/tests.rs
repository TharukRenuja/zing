use super::*;
use ratatui::{backend::TestBackend, Terminal};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use zing_core::segment::manager::ConnectionInfo;

struct Stub {
    state: Mutex<TaskUiStatus>,
    snap: Mutex<TaskSnapshot>,
    removed: AtomicBool,
    gate: Option<Arc<tokio::sync::Notify>>,
    presentation: Mutex<zing_core::presentation::TaskPresentation>,
}

impl Stub {
    fn new(state: TaskUiStatus, filename: &str) -> Arc<Self> {
        let task = Arc::new(Self {
            state: Mutex::new(state),
            removed: AtomicBool::new(false),
            gate: None,
            presentation: Mutex::new(Default::default()),
            snap: Mutex::new(TaskSnapshot {
                phase: None,
                connection_note: None,
                rename_note: None,
                resumed: false,
                url: "https://example.com/file.bin".into(),
                filename: filename.into(),
                bytes_downloaded: 4 * 1024 * 1024,
                total_bytes: 8 * 1024 * 1024,
                speed: 1024 * 1024,
                peak_speed: 2 * 1024 * 1024,
                done: matches!(
                    state,
                    TaskUiStatus::Done | TaskUiStatus::Failed | TaskUiStatus::Stopped
                ),
                endgame: false,
                paused: state == TaskUiStatus::Paused,
                connections: (0..8)
                    .map(|id| ConnectionInfo {
                        id,
                        segment_id: Some(id),
                        speed_bytes_per_sec: 131072.0,
                        bytes_downloaded: 524288,
                        started_at: std::time::Instant::now(),
                        last_update: std::time::Instant::now(),
                        addr: format!("203.0.113.{}", id + 1),
                    })
                    .collect(),
                completed_blocks: 64,
                total_blocks: 128,
            }),
        });
        {
            let mut snap = task.snap.lock().unwrap();
            if state != TaskUiStatus::Downloading {
                snap.speed = 0;
            }
            if state == TaskUiStatus::Queued {
                snap.bytes_downloaded = 0;
                snap.total_bytes = 0;
                snap.completed_blocks = 0;
                snap.total_blocks = 0;
                snap.connections.clear();
            } else if state == TaskUiStatus::Done {
                snap.bytes_downloaded = snap.total_bytes;
                snap.completed_blocks = snap.total_blocks;
                snap.connections.clear();
            }
        }
        task
    }
}
impl TaskControl for Stub {
    fn presentation(&self) -> zing_core::presentation::TaskPresentation {
        self.presentation.lock().unwrap().clone()
    }
    fn start(
        &self,
        _: broadcast::Receiver<()>,
        _: Option<Arc<tokio::sync::Semaphore>>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        None
    }
    fn snapshot(&self) -> Pin<Box<dyn Future<Output = TaskSnapshot> + Send + '_>> {
        Box::pin(async move {
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            self.snap.lock().unwrap().clone()
        })
    }
    fn pause(&self) {
        *self.state.lock().unwrap() = TaskUiStatus::Paused;
    }
    fn resume(&self) {
        *self.state.lock().unwrap() = TaskUiStatus::Downloading;
    }
    fn stop(&self) {
        *self.state.lock().unwrap() = TaskUiStatus::Stopped;
    }
    fn remove(&self) {
        self.removed.store(true, Ordering::Release);
        self.stop();
    }
    fn failure_reason(&self) -> Option<String> {
        (self.ui_status() == TaskUiStatus::Failed).then(|| "HTTP 503: server unavailable".into())
    }

    fn is_paused(&self) -> bool {
        self.ui_status() == TaskUiStatus::Paused
    }
    fn ui_status(&self) -> TaskUiStatus {
        *self.state.lock().unwrap()
    }
}

fn app(tasks: &[Arc<Stub>]) -> TuiApp {
    let mut app = TuiApp::new(crate::TuiOptions {
        session: Default::default(),
        daemon: false,
        tasks: tasks
            .iter()
            .map(|t| t.clone() as Arc<dyn TaskControl>)
            .collect(),
        logs: LogBuffer::new(20),
        max_concurrent: 3,
        layout: crate::layout::Preference::Classic,
        auto_close_delay: None,
        factory: None,
    });
    app.no_color = false;
    for (entry, task) in app.entries.iter_mut().zip(tasks) {
        entry.snapshot = Some(task.snap.lock().unwrap().clone());
    }
    app
}

fn capture(app: &TuiApp, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|f| {
            widgets::render_unified(
                f,
                f.area(),
                &app.entries,
                app.selected,
                &app.logs.lines(),
                &app.view(),
            );
        })
        .unwrap();
    let buffer = terminal.backend().buffer();

    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                + "\n"
        })
        .collect()
}

async fn settle(app: &mut TuiApp, predicate: impl Fn(&TuiApp) -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            app.refresh().await;
            if predicate(app) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background update did not finish");
}

#[test]
fn task_navigation_and_technical_details_survive_all_supported_sizes() {
    let mut app = app(&[
        Stub::new(TaskUiStatus::Downloading, "active.iso"),
        Stub::new(TaskUiStatus::Paused, "paused.zip"),
        Stub::new(TaskUiStatus::Queued, "queued.pdf"),
    ]);
    for (width, height) in [(40, 20), (80, 24), (120, 36)] {
        for input in [false, true] {
            app.input = if input {
                InputMode::AddUrl {
                    buffer: "https://example.com/new.zip".into(),
                    error: None,
                }
            } else {
                InputMode::None
            };
            let screen = capture(&app, width, height);
            if let Some(dir) = std::env::var_os("ZING_TUI_CAPTURE_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{width}x{height}-input-{input}.txt")),
                    &screen,
                )
                .unwrap();
            }
            assert!(screen.contains("Connections"), "{width}x{height}\n{screen}");
            assert!(screen.contains("203.0.113.1"), "{screen}");
            assert!(screen.contains("Downloads"), "{screen}");
            assert!(screen.contains("paused.zip"), "{screen}");
            assert!(screen.contains("queued.pdf"), "{screen}");
            assert!(screen.contains("Peak"), "{screen}");
            assert!(screen.contains("Blocks"), "{screen}");
        }
    }
}

#[test]
fn speed_is_immediately_left_of_eta_and_right_aligned() {
    let app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    for (width, height) in [(40, 20), (80, 24), (120, 36)] {
        let screen = capture(&app, width, height);
        let line = screen.lines().find(|l| l.contains("ETA 4s")).unwrap();
        assert!(
            line.trim_end_matches([' ', '│'])
                .ends_with("1.00 MiB/s  ETA 4s"),
            "{line}"
        );
        assert!(
            line.find("1.00 MiB/s").unwrap() >= width as usize - 25,
            "{line}"
        );
    }
}

#[test]
fn failed_unknown_size_is_not_success_or_full_progress() {
    let failed = Stub::new(TaskUiStatus::Failed, "failed.bin");
    {
        let mut s = failed.snap.lock().unwrap();
        s.total_bytes = 0;
        s.total_blocks = 0;
        s.bytes_downloaded = 0;
        s.connections.clear();
    }
    let app = app(&[failed]);
    assert_eq!(app.entries[0].progress(), None);
    let screen = capture(&app, 80, 24);
    assert!(screen.contains("Failed"), "{screen}");
    assert!(screen.contains("unknown"), "{screen}");
    assert!(screen.contains("HTTP 503"), "{screen}");
    assert!(!screen.contains("Complete"), "{screen}");
    assert!(!screen.contains("100.0%"), "{screen}");
}

#[test]
fn selected_status_is_independent_of_other_paused_tasks() {
    let app = app(&[
        Stub::new(TaskUiStatus::Downloading, "active.iso"),
        Stub::new(TaskUiStatus::Paused, "paused.zip"),
    ]);
    let screen = capture(&app, 80, 24);
    let heading = screen
        .lines()
        .find(|line| line.contains("active.iso"))
        .unwrap();
    assert!(
        heading.contains("active.iso") && heading.contains("Active"),
        "{heading}"
    );
    assert!(!heading.contains("Paused"));
}

#[test]
fn help_activity_and_confirmation_close_without_quitting() {
    let mut app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    for key in ['?', 'l'] {
        app.handle_key(KeyCode::Char(key), KeyModifiers::NONE);
        let screen = capture(&app, 80, 24);
        assert!(screen.contains(if key == '?' { "Help" } else { "Activity" }));
        app.handle_key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.should_exit);
        assert!(app.overlay == Overlay::None);
    }
    app.handle_key(KeyCode::Char('r'), KeyModifiers::NONE);
    app.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.entries.len(), 1);
    assert!(!app.should_exit);
}

#[tokio::test]
async fn slow_snapshots_do_not_block_progress_or_url_input() {
    let mut slow = Stub::new(TaskUiStatus::Downloading, "slow.iso");
    Arc::get_mut(&mut slow).unwrap().gate = Some(Arc::new(tokio::sync::Notify::new()));
    let fast = Stub::new(TaskUiStatus::Downloading, "fast.iso");
    let mut app = app(&[slow, fast.clone()]);
    app.entries.iter_mut().for_each(|e| e.snapshot = None);
    app.input = InputMode::AddUrl {
        buffer: "https://example.com/".into(),
        error: None,
    };
    settle(&mut app, |a| a.entries[1].snapshot.is_some()).await;
    assert!(app.entries[0].snapshot.is_none());
    assert_eq!(
        app.entries[1].snapshot.as_ref().unwrap().bytes_downloaded,
        4 * 1024 * 1024
    );
    app.handle_key(KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(!app.should_exit);
    assert!(app.view().input.unwrap().ends_with('q'));
    assert!(!app.view().can_add);
    app.shutdown_tasks().await;
}

#[tokio::test]
async fn invalid_urls_stay_in_prompt_and_valid_urls_use_factory() {
    let mut app = app(&[]);
    let added = Stub::new(TaskUiStatus::Queued, "new.zip");
    let factory_task = added.clone();
    app.factory = Some(Arc::new(move |url| {
        assert_eq!(url, "https://example.com/new.zip");
        let t = factory_task.clone();
        Box::pin(async move { Ok(t as Arc<dyn TaskControl>) })
    }));
    app.handle_key(KeyCode::Char('a'), KeyModifiers::NONE);
    if let InputMode::AddUrl { buffer, .. } = &mut app.input {
        *buffer = "ftp://example.com/file".into();
    }
    app.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.view().input_error.is_some());
    assert!(app.add_job.is_none());
    if let InputMode::AddUrl { buffer, .. } = &mut app.input {
        *buffer = "https://example.com/new.zip".into();
    }
    app.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut app, |a| a.entries.len() == 1).await;
    assert!(app.view().input.is_none());
    assert!(!app.should_exit);
    app.shutdown_tasks().await;
}

#[tokio::test]
async fn removal_requires_confirmation_and_allows_worker_to_flush() {
    let task = Stub::new(TaskUiStatus::Downloading, "active.iso");
    let mut app = app(std::slice::from_ref(&task));
    let flushed = Arc::new(AtomicBool::new(false));
    let completed = flushed.clone();
    app.entries[0].handle = Some(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        completed.store(true, Ordering::Release);
    }));
    app.handle_key(KeyCode::Char('r'), KeyModifiers::NONE);
    assert_eq!(app.entries.len(), 1);
    assert!(!task.removed.load(Ordering::Acquire));
    app.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.entries.is_empty());
    assert!(task.removed.load(Ordering::Acquire));
    app.shutdown_tasks().await;
    assert!(flushed.load(Ordering::Acquire));
}

#[tokio::test]
async fn retry_replaces_failed_task_only_after_factory_succeeds() {
    let failed = Stub::new(TaskUiStatus::Failed, "failed.iso");
    let replacement = Stub::new(TaskUiStatus::Queued, "retry.iso");
    let mut app = app(std::slice::from_ref(&failed));
    let new = replacement.clone();
    app.factory = Some(Arc::new(move |_| {
        let t = new.clone();
        Box::pin(async move { Ok(t as Arc<dyn TaskControl>) })
    }));
    app.handle_key(KeyCode::Char('R'), KeyModifiers::NONE);
    assert!(!failed.removed.load(Ordering::Acquire));
    settle(&mut app, |a| a.add_job.is_none()).await;
    assert_eq!(app.entries.len(), 1);
    assert!(failed.removed.load(Ordering::Acquire));
    assert_eq!(app.entries[0].ui_status(), TaskUiStatus::Queued);
    app.shutdown_tasks().await;
}

#[tokio::test]
async fn failed_retry_keeps_original_task_visible() {
    let failed = Stub::new(TaskUiStatus::Failed, "failed.iso");
    let mut app = app(std::slice::from_ref(&failed));
    app.factory = Some(Arc::new(|_| {
        Box::pin(async { Err("server unavailable".into()) })
    }));
    app.handle_key(KeyCode::Char('R'), KeyModifiers::NONE);
    settle(&mut app, |a| a.add_job.is_none()).await;
    assert_eq!(app.entries.len(), 1);
    assert!(!failed.removed.load(Ordering::Acquire));
    assert!(app.notice.as_ref().unwrap().contains("server unavailable"));
    app.shutdown_tasks().await;
}

#[test]
fn batch_pause_does_not_touch_completed_or_failed_tasks() {
    let active = Stub::new(TaskUiStatus::Downloading, "active.iso");
    let done = Stub::new(TaskUiStatus::Done, "done.iso");
    let failed = Stub::new(TaskUiStatus::Failed, "failed.iso");
    let app = app(&[active.clone(), done.clone(), failed.clone()]);
    app.toggle_pause_all();
    assert_eq!(active.ui_status(), TaskUiStatus::Paused);
    assert_eq!(done.ui_status(), TaskUiStatus::Done);
    assert_eq!(failed.ui_status(), TaskUiStatus::Failed);
}

#[test]
fn activity_history_can_be_scrolled_without_changing_selection() {
    let mut app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    for i in 0..20 {
        app.logs.push(format!("INFO message-{i:02}"));
    }
    app.handle_key(KeyCode::Char('l'), KeyModifiers::NONE);
    app.handle_key(KeyCode::Home, KeyModifiers::NONE);
    assert!(capture(&app, 80, 24).contains("message-00"));
    app.handle_key(KeyCode::End, KeyModifiers::NONE);
    assert!(capture(&app, 80, 24).contains("message-19"));
    assert_eq!(app.selected, 0);
}

#[test]
fn stopping_completed_download_does_not_change_success() {
    let task = Stub::new(TaskUiStatus::Done, "done.iso");
    let mut app = app(std::slice::from_ref(&task));
    app.handle_key(KeyCode::Char('x'), KeyModifiers::NONE);
    assert_eq!(task.ui_status(), TaskUiStatus::Done);
}

#[test]
fn connection_scrolling_has_no_dead_zone_after_reaching_the_end() {
    let mut app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    for _ in 0..20 {
        app.handle_key(KeyCode::Char(']'), KeyModifiers::NONE);
        terminal.draw(|f| app.draw(f)).unwrap();
    }
    assert!(capture(&app, 80, 24).contains("203.0.113.8"));
    let end_scroll = app.connection_scroll;
    app.handle_key(KeyCode::Char('['), KeyModifiers::NONE);
    terminal.draw(|f| app.draw(f)).unwrap();
    assert_eq!(app.connection_scroll, end_scroll - 1);
    assert!(capture(&app, 80, 24).contains(&format!("203.0.113.{end_scroll}")));
}

#[test]
fn layouts_preserve_selection_and_transfer_data() {
    let mut app = app(&[
        Stub::new(TaskUiStatus::Downloading, "selected.iso"),
        Stub::new(TaskUiStatus::Paused, "other.zip"),
    ]);
    for layout in [
        crate::layout::Preference::Classic,
        crate::layout::Preference::Compact,
        crate::layout::Preference::Inspector,
    ] {
        app.layout = layout;
        for (width, height) in [(40, 20), (80, 24), (100, 24), (120, 36)] {
            let screen = capture(&app, width, height);
            for label in [
                "selected.iso",
                "other.zip",
                "Connections",
                "Downloads",
                "ETA",
                "Peak",
                "Blocks",
            ] {
                assert!(
                    screen.contains(label),
                    "{layout:?} {width}x{height}: missing {label}\n{screen}"
                );
            }
        }
    }
}

#[test]
fn completion_countdown_only_closes_success_and_resets_for_inspection() {
    let mut app = app(&[Stub::new(TaskUiStatus::Done, "complete.zip")]);
    app.auto_close_delay = Some(Duration::from_secs(5));
    let now = Instant::now();
    app.update_completion(now);
    assert!(!app.should_exit);
    app.overlay = Overlay::Help;
    app.update_completion(now + Duration::from_secs(10));
    assert!(app.close_deadline.is_none());
    assert!(!app.should_exit);
    app.overlay = Overlay::None;
    app.update_completion(now + Duration::from_secs(10));
    app.update_completion(now + Duration::from_secs(15));
    assert!(app.should_exit);
}

#[test]
fn failures_empty_queue_and_stay_open_never_auto_close() {
    for state in [
        TaskUiStatus::Failed,
        TaskUiStatus::Stopped,
        TaskUiStatus::Paused,
    ] {
        let mut app = app(&[Stub::new(state, "file.zip")]);
        app.auto_close_delay = Some(Duration::ZERO);
        app.update_completion(Instant::now());
        assert!(!app.should_exit);
    }
    let mut empty = app(&[]);
    empty.auto_close_delay = Some(Duration::ZERO);
    empty.update_completion(Instant::now());
    assert!(!empty.should_exit);
    let mut done = app(&[Stub::new(TaskUiStatus::Done, "complete.zip")]);
    done.auto_close_delay = Some(Duration::from_secs(5));
    done.update_completion(Instant::now());
    done.handle_key(KeyCode::Char('o'), KeyModifiers::NONE);
    done.update_completion(Instant::now() + Duration::from_secs(30));
    assert!(!done.should_exit);
    assert!(done.auto_close_delay.is_none());
    let screen = capture(&done, 80, 24);
    assert!(screen.contains("1 finished"));
    assert!(!screen.contains("ETA"));
}

#[test]
fn keep_open_during_transfer_never_stops_download_and_stop_is_unambiguous() {
    let task = Stub::new(TaskUiStatus::Downloading, "active.iso");
    let mut app = app(std::slice::from_ref(&task));
    app.auto_close_delay = Some(Duration::from_secs(5));
    app.handle_key(KeyCode::Char('o'), KeyModifiers::NONE);
    assert_eq!(task.ui_status(), TaskUiStatus::Downloading);
    assert!(app.auto_close_delay.is_none());
    app.handle_key(KeyCode::Char('s'), KeyModifiers::NONE);
    assert_eq!(task.ui_status(), TaskUiStatus::Stopped);
}

#[test]
fn spare_width_preserves_connection_addresses_and_inactive_metrics_are_useful() {
    let task = Stub::new(TaskUiStatus::Stopped, "retained.iso");
    let app = app(&[task]);
    let screen = capture(&app, 120, 36);
    assert!(screen.contains("203.0.113.1"), "{screen}");
    assert!(screen.contains("partial file retained"), "{screen}");
    assert!(screen.contains("1 stopped"), "{screen}");
    assert!(!screen.contains("ETA"), "{screen}");
}

#[test]
fn activity_covers_the_content_edges_and_replaces_download_controls() {
    let mut app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    app.logs.push("INFO: connection ready");
    app.overlay = Overlay::Activity;
    for (width, height) in [(40, 20), (80, 24), (120, 36)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 1)].symbol(), "┌");
        assert_eq!(buffer[(width - 1, 1)].symbol(), "┐");
        assert_eq!(buffer[(width - 1, height - 2)].symbol(), "┘");
        assert_eq!(buffer[(1, 2)].fg, ratatui::style::Color::Cyan);
        let screen = capture(&app, width, height);
        assert!(!screen.contains("Selected download"));
        assert!(!screen.contains("Downloads"));
        assert!(!screen.contains("p pause"));
    }
}

#[test]
fn wrapped_activity_scrolls_by_visible_rows_without_a_home_dead_zone() {
    let mut app = app(&[]);
    app.logs
        .push(format!("INFO: {} tail-marker", "长消息abcdef ".repeat(200)));
    app.overlay = Overlay::Activity;
    let mut terminal = Terminal::new(TestBackend::new(40, 20)).unwrap();
    app.handle_key(KeyCode::Home, KeyModifiers::NONE);
    terminal.draw(|f| app.draw(f)).unwrap();
    let top = app.activity_scroll;
    assert!(top > 20);
    assert!(capture(&app, 40, 20).contains("INFO:"));
    app.handle_key(KeyCode::Down, KeyModifiers::NONE);
    terminal.draw(|f| app.draw(f)).unwrap();
    assert_eq!(app.activity_scroll, top - 1);
    app.handle_key(KeyCode::End, KeyModifiers::NONE);
    assert!(capture(&app, 40, 20).contains("tail-marker"));
}

#[test]
fn classic_groups_peak_before_blocks_and_keeps_equal_lower_panels() {
    let app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    let r = crate::layout::unified(
        ratatui::layout::Rect::new(0, 0, 120, 36),
        false,
        crate::layout::Preference::Classic,
    )
    .unwrap();
    assert_eq!(r.connections.height, r.tasks.height);
    assert!(r.tasks.width > r.connections.width);
    let screen = capture(&app, 120, 36);
    let metrics = screen.lines().find(|l| l.contains("ETA 4s")).unwrap();
    assert!(!metrics.contains("Peak"));
    let technical = screen
        .lines()
        .find(|l| l.contains("Blocks 64/128"))
        .unwrap();
    assert!(technical.contains("example.com"));
    assert!(technical.contains("Peak 2.00 MiB/s   Blocks 64/128"));
    let technical_index = screen
        .lines()
        .position(|line| line.contains("Blocks 64/128"))
        .unwrap();
    assert!(screen
        .lines()
        .nth(technical_index + 1)
        .unwrap()
        .contains("Saving to  active.iso"));
}

#[test]
fn mode_presentations_have_distinct_details_and_preserve_compact_table() {
    let mut app = app(&[
        Stub::new(TaskUiStatus::Downloading, "selected.iso"),
        Stub::new(TaskUiStatus::Paused, "other.zip"),
    ]);
    for layout in [
        crate::layout::Preference::Classic,
        crate::layout::Preference::Compact,
        crate::layout::Preference::Inspector,
    ] {
        app.layout = layout;
        let screen = capture(&app, 120, 36);
        if let Some(dir) = std::env::var_os("ZING_TUI_CAPTURE_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                std::path::Path::new(&dir).join(format!("mode-{}.txt", layout.as_str())),
                &screen,
            )
            .unwrap();
        }
        match layout {
            crate::layout::Preference::Compact => {
                assert!(screen.contains("FILE"));
                assert!(screen.contains("STATUS"));
                let speed = screen.lines().position(|l| l.contains("Speed")).unwrap();
                let eta = screen.lines().position(|l| l.contains("ETA")).unwrap();
                assert_eq!(eta, speed + 1);
            }
            crate::layout::Preference::Inspector => {
                assert!(screen.contains("Destination"));
                let row = screen
                    .lines()
                    .find(|l| l.contains("Active") && l.contains("4.00 MiB / 8.00 MiB"))
                    .unwrap();
                assert!(row.find("Active") < row.find("4.00 MiB"));
                assert!(row.find("4.00 MiB") < row.find("50.0%"));
            }
            _ => {}
        }
    }
}

#[test]
fn completed_selected_views_do_not_repeat_complete_or_live_connection_states() {
    let done = Stub::new(TaskUiStatus::Done, "finished.iso");
    done.snap.lock().unwrap().connections = Stub::new(TaskUiStatus::Downloading, "source")
        .snap
        .lock()
        .unwrap()
        .connections
        .clone();
    let mut app = app(&[done]);
    for layout in [
        crate::layout::Preference::Classic,
        crate::layout::Preference::Compact,
        crate::layout::Preference::Inspector,
    ] {
        app.layout = layout;
        let screen = capture(&app, 120, 36);
        assert!(screen.contains("Connection history"));
        assert!(!screen.contains("ETA"));
        let rect = crate::layout::unified(ratatui::layout::Rect::new(0, 0, 120, 36), false, layout)
            .unwrap()
            .header;
        let selected = screen
            .lines()
            .skip(rect.y as usize)
            .take(rect.height as usize)
            .map(|line| {
                line.chars()
                    .skip(rect.x as usize)
                    .take(rect.width as usize)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(selected.matches("Complete").count(), 1, "{selected}");
    }
}

#[test]
fn inspector_displays_known_destination_and_failure_without_url_credentials() {
    let failed = Stub::new(TaskUiStatus::Failed, "/downloads/actual.zip");
    failed.snap.lock().unwrap().url = "https://user:secret@example.com/file?token=hidden".into();
    let mut app = app(&[failed]);
    app.layout = crate::layout::Preference::Inspector;
    let screen = capture(&app, 120, 36);
    assert!(screen.contains("/downloads/actual.zip"));
    let error = screen.lines().position(|l| l.contains("HTTP 503")).unwrap();
    let activity = screen.lines().position(|l| l.contains("Activity")).unwrap();
    assert!(error < activity);
    assert!(!screen.contains("secret"));
    assert!(!screen.contains("token=hidden"));
}

#[test]
fn detail_values_share_a_left_edge_and_destination_is_last() {
    let task = Stub::new(TaskUiStatus::Downloading, "/downloads/selected.iso");
    let mut app = app(&[task]);
    for preference in [
        crate::layout::Preference::Compact,
        crate::layout::Preference::Inspector,
    ] {
        app.layout = preference;
        for (width, height) in [(100, 24), (120, 36)] {
            let screen = capture(&app, width, height);
            let field_value = |label: &str, value: &str| {
                screen
                    .lines()
                    .find(|line| line.contains(label) && line.contains(value))
                    .unwrap()
                    .find(value)
                    .unwrap()
            };
            let edge = field_value("Downloaded", "4.00 MiB / 8.00 MiB");
            for (label, value) in [
                ("Source", "example.com"),
                ("Speed", "1.00 MiB/s"),
                ("Peak", "2.00 MiB/s"),
                ("Blocks", "64/128"),
            ] {
                assert_eq!(
                    field_value(label, value),
                    edge,
                    "{preference:?} {label}\n{screen}"
                );
            }
            let blocks = screen
                .lines()
                .position(|line| line.contains("Blocks") && line.contains("64/128"))
                .unwrap();
            let destination = screen
                .lines()
                .position(|line| line.contains("Destination"))
                .unwrap();
            assert!(destination > blocks);
            assert!(screen
                .lines()
                .nth(destination + 1)
                .unwrap()
                .contains("/downloads/selected.iso"));
        }
    }
}

#[test]
fn inspector_selection_fills_both_rows_including_empty_columns() {
    let mut app = app(&[
        Stub::new(TaskUiStatus::Downloading, "a.iso"),
        Stub::new(TaskUiStatus::Paused, "b.iso"),
    ]);
    app.layout = crate::layout::Preference::Inspector;
    for selected in [0, 1] {
        app.selected = selected;
        let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let tasks =
            crate::layout::unified(ratatui::layout::Rect::new(0, 0, 120, 36), false, app.layout)
                .unwrap()
                .tasks;
        let buffer = terminal.backend().buffer();
        for row in 0..4 {
            for x in tasks.x + 2..tasks.right() - 2 {
                let highlighted =
                    buffer[(x, tasks.y + 1 + row)].bg == ratatui::style::Color::Indexed(24);
                assert_eq!(
                    highlighted,
                    row as usize / 2 == selected,
                    "row {row}, col {x}"
                );
            }
        }
    }
}

#[tokio::test]
async fn daemon_exit_report_keeps_tasks_running_and_footer_explains_detach() {
    let task = Stub::new(TaskUiStatus::Downloading, "background.bin");
    let mut app = app(std::slice::from_ref(&task));
    app.daemon = true;
    let screen = capture(&app, 100, 30);
    assert!(
        screen.contains("daemon") && screen.contains("q detach"),
        "{screen}"
    );
    app.shutdown_tasks().await;
    let report = app.exit_report().await;
    assert_eq!(report.len(), 1);
    assert_eq!(report[0].status, TaskUiStatus::Downloading);
    assert_eq!(task.ui_status(), TaskUiStatus::Downloading);
}

#[test]
fn no_color_keeps_task_text_and_selection_without_palette_styles() {
    let mut app = app(&[Stub::new(TaskUiStatus::Downloading, "active.iso")]);
    app.no_color = true;
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    for cell in &terminal.backend().buffer().content {
        assert_eq!(cell.fg, ratatui::style::Color::Reset);
        assert_eq!(cell.bg, ratatui::style::Color::Reset);
    }
    assert!(capture(&app, 100, 30).contains("active.iso"));
}

#[test]
fn batch_context_and_options_are_visible_and_scroll_at_all_supported_sizes() {
    use zing_core::presentation::SettingSource;
    let task = Stub::new(TaskUiStatus::Downloading, "active.iso");
    task.presentation.lock().unwrap().add(
        "connections",
        "Connections",
        "Fixed limit 8",
        SettingSource::CommandLine,
    );
    task.presentation.lock().unwrap().add(
        "max_download_rate",
        "Speed limit",
        "500.00 KiB/s",
        SettingSource::Configuration,
    );
    for n in 0..20 {
        task.presentation.lock().unwrap().add(
            &format!("extra_{n}"),
            &format!("Extra setting {n}"),
            "Configured",
            SettingSource::Default,
        );
    }
    task.snap.lock().unwrap().connection_note =
        Some("Range requests unavailable; using one connection".into());
    let mut app = app(std::slice::from_ref(&task));
    app.session = crate::SessionContext {
        input_name: Some("batch.txt".into()),
        initial_count: 10,
        limit: Some(3),
        limit_source: SettingSource::Configuration,
        attached: false,
    };
    for layout in [
        crate::layout::Preference::Classic,
        crate::layout::Preference::Compact,
        crate::layout::Preference::Inspector,
    ] {
        app.layout = layout;
        for (width, height) in [(40, 20), (80, 24), (120, 36)] {
            let screen = capture(&app, width, height);
            if height >= 24 {
                assert!(screen.contains("batch.txt"), "{screen}");
            }
            app.handle_key(KeyCode::Char('d'), KeyModifiers::NONE);
            assert!(app.overlay == Overlay::Options);
            let screen = capture(&app, width, height);
            assert!(
                screen.contains("Download options") && screen.contains("batch.txt"),
                "{screen}"
            );
            app.handle_key(KeyCode::End, KeyModifiers::NONE);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            assert!(app.activity_scroll > 0 || height >= 36);
            app.handle_key(KeyCode::Esc, KeyModifiers::NONE);
            assert!(app.overlay == Overlay::None);
        }
    }
    app.layout = crate::layout::Preference::Inspector;
    let screen = capture(&app, 120, 36);
    assert!(
        screen.contains("ranges unavailable") && screen.contains("500.00 KiB/s"),
        "{screen}"
    );
}

#[test]
fn checksum_pending_or_unverified_never_starts_successful_auto_close() {
    let task = Stub::new(TaskUiStatus::Done, "verified.iso");
    let mut app = app(std::slice::from_ref(&task));
    app.auto_close_delay = Some(Duration::from_secs(1));
    for verification in [
        "SHA-256 · pending",
        "SHA-256 · Not verified",
        "SHA-256 · Mismatch",
    ] {
        task.presentation.lock().unwrap().verification = Some(verification.into());
        app.update_completion(Instant::now());
        assert!(app.close_deadline.is_none());
    }
    task.presentation.lock().unwrap().verification = Some("SHA-256 · Verified".into());
    app.update_completion(Instant::now());
    assert!(app.close_deadline.is_some());
}

#[tokio::test]
async fn activity_reports_engine_facts_once_instead_of_repeating_every_refresh() {
    let task = Stub::new(TaskUiStatus::Downloading, "renamed.iso");
    {
        let mut snapshot = task.snap.lock().unwrap();
        snapshot.rename_note = Some("Existing file renamed: renamed.iso".into());
        snapshot.resumed = true;
        snapshot.connection_note = Some("Range requests unavailable; using one connection".into());
    }
    let mut app = app(std::slice::from_ref(&task));
    app.refresh().await;
    app.refresh().await;
    let text = app.logs.lines().join("\n");
    assert_eq!(text.matches("Existing file renamed").count(), 1);
    assert_eq!(text.matches("Resumed partial download").count(), 1);
    assert_eq!(text.matches("Range requests unavailable").count(), 1);
    assert!(text.contains("WARN:"));
}
