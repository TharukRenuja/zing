use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::DefaultTerminal;
use tokio::sync::broadcast;
use tokio::time::Instant;
use zing_core::downloader::TaskSnapshot;

use crate::logs::LogBuffer;
use crate::task::{TaskControl, TaskUiStatus};
use crate::{widgets, TaskFactory};

pub struct Entry {
    pub control: Arc<dyn TaskControl>,
    pub snapshot: Option<TaskSnapshot>,
    handle: Option<tokio::task::JoinHandle<()>>,
    snapshot_handle: Option<tokio::task::JoinHandle<TaskSnapshot>>,
    activity: ActivityState,
}

impl Entry {
    pub fn label(&self) -> &str {
        self.snapshot
            .as_ref()
            .filter(|s| !s.filename.is_empty())
            .map_or("…", |s| {
                s.filename.rsplit(['/', '\\']).next().unwrap_or(&s.filename)
            })
    }

    pub fn ui_status(&self) -> TaskUiStatus {
        self.control.ui_status()
    }

    /// Unknown size is distinct from zero progress and successful completion.
    pub fn progress(&self) -> Option<f64> {
        if self.ui_status() == TaskUiStatus::Done {
            return Some(100.0);
        }
        self.snapshot
            .as_ref()
            .filter(|s| s.total_bytes > 0)
            .map(|s| (s.bytes_downloaded as f64 / s.total_bytes as f64 * 100.0).clamp(0.0, 100.0))
    }
}

#[derive(Default)]
struct ActivityState {
    status: Option<TaskUiStatus>,
    filename: Option<String>,
    connection_note: Option<String>,
    rename_note: Option<String>,
    resumed: bool,
    verification: Option<String>,
    limit: Option<usize>,
}

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overlay {
    None,
    Activity,
    Help,
    Options,
}

enum InputMode {
    None,
    AddUrl {
        buffer: String,
        error: Option<String>,
    },
}

struct AddJob {
    handle: tokio::task::JoinHandle<std::result::Result<Arc<dyn TaskControl>, String>>,
    replace: Option<Arc<dyn TaskControl>>,
}

pub struct TuiApp {
    session: crate::SessionContext,
    daemon: bool,
    no_color: bool,
    exit_statuses: Vec<TaskUiStatus>,
    layout: crate::layout::Preference,
    auto_close_delay: Option<Duration>,
    close_deadline: Option<Instant>,
    entries: Vec<Entry>,
    selected: usize,
    logs: LogBuffer,
    should_exit: bool,
    input: InputMode,
    factory: Option<TaskFactory>,
    add_job: Option<AddJob>,
    retiring: Vec<tokio::task::JoinHandle<()>>,
    next_snapshot: Instant,
    overlay: Overlay,
    activity_scroll: usize,
    confirm_remove: bool,
    connection_scroll: usize,
    notice: Option<String>,
    sem: Option<Arc<tokio::sync::Semaphore>>,
    shutdown_tx: broadcast::Sender<()>,
}

impl TuiApp {
    pub fn new(opts: crate::TuiOptions) -> Self {
        let (shutdown_tx, _) = broadcast::channel(64);
        let sem = if opts.max_concurrent == 0 {
            None
        } else {
            Some(Arc::new(tokio::sync::Semaphore::new(opts.max_concurrent)))
        };
        let mut app = Self {
            session: opts.session,
            daemon: opts.daemon,
            no_color: std::env::var_os("NO_COLOR").is_some(),
            exit_statuses: Vec::new(),
            layout: opts.layout,
            auto_close_delay: opts.auto_close_delay,
            close_deadline: None,
            entries: Vec::new(),
            selected: 0,
            logs: opts.logs,
            should_exit: false,
            input: InputMode::None,
            factory: opts.factory,
            add_job: None,
            retiring: Vec::new(),
            next_snapshot: Instant::now(),
            overlay: Overlay::None,
            activity_scroll: 0,
            confirm_remove: false,
            connection_scroll: 0,
            notice: None,
            sem,
            shutdown_tx,
        };
        if let Some(name) = &app.session.input_name {
            app.logs.push(format!(
                "INFO: Loaded {} URLs from {name}",
                app.session.initial_count
            ));
        } else if app.session.attached {
            app.logs
                .push("INFO: Viewing existing daemon tasks; closing this view leaves them running");
        }
        for task in opts.tasks {
            let entry = app.make_entry(task);
            app.entries.push(entry);
        }
        app
    }

    fn make_entry(&self, control: Arc<dyn TaskControl>) -> Entry {
        let handle = control.start(self.shutdown_tx.subscribe(), self.sem.clone());
        Entry {
            control,
            snapshot: None,
            handle,
            snapshot_handle: None,
            activity: ActivityState::default(),
        }
    }

    pub async fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        let result = match crossterm::execute!(std::io::stdout(), EnableBracketedPaste) {
            Ok(()) => self.run_inner(terminal).await,
            Err(e) => Err(e.into()),
        };
        self.shutdown_tasks().await;
        let cleanup = crossterm::execute!(std::io::stdout(), DisableBracketedPaste);
        result.and(cleanup.map_err(Into::into))
    }

    async fn run_inner(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        while !self.should_exit {
            self.refresh().await;
            self.update_completion(Instant::now());
            terminal.draw(|frame| self.draw(frame))?;
            if event::poll(Duration::from_millis(50))? {
                match event::read()? {
                    Event::Key(key)
                        if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                    {
                        self.handle_key(key.code, key.modifiers)
                    }
                    Event::Paste(text) => {
                        if let InputMode::AddUrl { buffer, error } = &mut self.input {
                            buffer.push_str(&text);
                            *error = None;
                        }
                    }
                    Event::Resize(_, _) => terminal.autoresize()?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn draw(&mut self, frame: &mut ratatui::Frame) {
        let logs = self.logs.lines();
        let rendered = widgets::render_unified(
            frame,
            frame.area(),
            &self.entries,
            self.selected,
            &logs,
            &self.view(),
        );
        self.connection_scroll = rendered.connection_scroll;
        self.activity_scroll = rendered.activity_scroll;
        if self.no_color {
            for cell in &mut frame.buffer_mut().content {
                cell.set_style(ratatui::style::Style::reset());
            }
        }
    }

    fn view(&self) -> widgets::ViewState<'_> {
        let (input, input_error) = match &self.input {
            InputMode::None => (None, None),
            InputMode::AddUrl { buffer, error } => (Some(buffer.as_str()), error.as_deref()),
        };
        widgets::ViewState {
            daemon: self.daemon,
            session: &self.session,
            layout: self.layout,
            countdown: self.close_deadline.map(|d| {
                d.saturating_duration_since(Instant::now())
                    .as_secs()
                    .saturating_add(1)
            }),
            input,
            input_error,
            overlay: self.overlay,
            activity_scroll: self.activity_scroll,
            can_add: self.factory.is_some() && self.add_job.is_none(),
            confirm_remove: self.confirm_remove,
            connection_scroll: self.connection_scroll,
            notice: self.notice.as_deref(),
        }
    }

    /// Poll independently so a slow daemon request never blocks input or other
    /// downloads, and URL entry does not freeze the displayed progress.
    async fn refresh(&mut self) {
        if self
            .add_job
            .as_ref()
            .is_some_and(|j| j.handle.is_finished())
        {
            let job = self.add_job.take().unwrap();
            match job.handle.await {
                Ok(Ok(task)) => {
                    if let Some(previous) = job.replace {
                        if let Some(index) = self
                            .entries
                            .iter()
                            .position(|e| Arc::ptr_eq(&e.control, &previous))
                        {
                            let new = self.make_entry(task);
                            let old = std::mem::replace(&mut self.entries[index], new);
                            self.retire(old);
                            self.notice =
                                Some("Retry started; activity shows transfer details.".into());
                        } else {
                            task.remove();
                        }
                    } else {
                        let entry = self.make_entry(task);
                        self.entries.push(entry);
                        self.selected = self.entries.len() - 1;
                        self.connection_scroll = 0;
                        self.notice = Some("Download added.".into());
                    }
                }
                Ok(Err(e)) => self.notice = Some(format!("Cannot add download: {e}")),
                Err(e) => self.notice = Some(format!("Cannot add download: {e}")),
            }
        }
        let request_snapshots = Instant::now() >= self.next_snapshot;
        if request_snapshots {
            self.next_snapshot = Instant::now() + SNAPSHOT_INTERVAL;
        }
        for entry in &mut self.entries {
            if entry
                .snapshot_handle
                .as_ref()
                .is_some_and(|h| h.is_finished())
            {
                if let Ok(snapshot) = entry.snapshot_handle.take().unwrap().await {
                    entry.snapshot = Some(snapshot);
                }
            }
            if request_snapshots && entry.snapshot_handle.is_none() {
                let control = entry.control.clone();
                entry.snapshot_handle = Some(tokio::spawn(async move { control.snapshot().await }));
            }
        }
        for entry in &mut self.entries {
            let Some(snapshot) = &entry.snapshot else {
                continue;
            };
            let name = snapshot
                .filename
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("Download");
            let status = entry.control.ui_status();
            if entry.activity.status != Some(status) {
                let label = match status {
                    TaskUiStatus::Queued => "Queued",
                    TaskUiStatus::Downloading => "Downloading",
                    TaskUiStatus::Paused => "Paused",
                    TaskUiStatus::Done => "Transfer finished",
                    TaskUiStatus::Failed => "Download failed",
                    TaskUiStatus::Stopped => "Stopped; partial file retained",
                };
                self.logs.push(format!(
                    "{}: {label}: {name}",
                    if status == TaskUiStatus::Failed {
                        "ERROR"
                    } else {
                        "INFO"
                    }
                ));
                entry.activity.status = Some(status);
            }
            if snapshot.rename_note != entry.activity.rename_note {
                if let Some(note) = &snapshot.rename_note {
                    self.logs.push(format!("INFO: {note}"));
                }
                entry.activity.rename_note = snapshot.rename_note.clone();
            }
            if snapshot.rename_note.is_none()
                && entry
                    .activity
                    .filename
                    .as_deref()
                    .is_some_and(|old| old != snapshot.filename)
            {
                self.logs
                    .push(format!("INFO: Target filename changed to {name}"));
            }
            entry.activity.filename = Some(snapshot.filename.clone());
            if entry.activity.connection_note != snapshot.connection_note {
                if let Some(note) = &snapshot.connection_note {
                    self.logs.push(format!(
                        "{}: {name}: {note}",
                        if note.starts_with("Range requests unavailable") {
                            "WARN"
                        } else {
                            "INFO"
                        }
                    ));
                }
                entry.activity.connection_note = snapshot.connection_note.clone();
            }
            if snapshot.resumed && !entry.activity.resumed {
                self.logs
                    .push(format!("INFO: Resumed partial download: {name}"));
                entry.activity.resumed = true;
            }
            let details = entry.control.presentation();
            if self.daemon {
                if let Some(limit) = details.value("max_concurrent").and_then(|value| {
                    if value == "Unlimited" {
                        Some(0)
                    } else {
                        value.parse::<usize>().ok()
                    }
                }) {
                    if self.session.limit != Some(limit) && entry.activity.limit != Some(limit) {
                        self.logs.push(format!(
                            "INFO: Daemon concurrency changed to {}",
                            if limit == 0 {
                                "unlimited".into()
                            } else {
                                limit.to_string()
                            }
                        ));
                        self.session.limit = Some(limit);
                        self.session.limit_source = zing_core::presentation::SettingSource::Daemon;
                    }
                    entry.activity.limit = Some(limit);
                }
            }
            let verification = details.verification;
            if verification != entry.activity.verification {
                if let Some(value) = &verification {
                    self.logs.push(format!("INFO: {name}: {value}"));
                }
                entry.activity.verification = verification;
            }
        }
        self.retiring.retain(|h| !h.is_finished());
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
    }

    async fn shutdown_tasks(&mut self) {
        self.exit_statuses = self.entries.iter().map(Entry::ui_status).collect();
        let _ = self.shutdown_tx.send(());
        if let Some(job) = self.add_job.take() {
            job.handle.abort();
        }
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let mut handles = std::mem::take(&mut self.retiring);
        for entry in &mut self.entries {
            if let Some(h) = entry.snapshot_handle.take() {
                h.abort();
            }
            if let Some(h) = entry.handle.take() {
                handles.push(h);
            }
        }
        for mut handle in handles {
            if tokio::time::timeout_at(deadline, &mut handle)
                .await
                .is_err()
            {
                tracing::warn!("Task did not exit within shutdown timeout, aborting");
                handle.abort();
            }
        }
    }

    pub async fn exit_report(&mut self) -> Vec<crate::ExitTask> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut report = Vec::new();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            let snapshot = tokio::time::timeout_at(deadline, entry.control.snapshot())
                .await
                .ok()
                .or_else(|| entry.snapshot.clone());
            let mut status = entry.ui_status();
            if !self.daemon
                && status == TaskUiStatus::Stopped
                && self.exit_statuses.get(index) != Some(&TaskUiStatus::Stopped)
            {
                status = TaskUiStatus::Paused;
            }
            report.push(crate::ExitTask {
                id: entry.control.daemon_id(),
                status,
                snapshot,
                error: entry.control.failure_reason(),
            });
        }
        report
    }

    fn update_completion(&mut self, now: Instant) {
        let ready = !self.entries.is_empty()
            && self.entries.iter().all(|e| {
                e.ui_status() == TaskUiStatus::Done
                    && e.control
                        .presentation()
                        .verification
                        .as_deref()
                        .is_none_or(|value| value.ends_with(" · Verified"))
            })
            && self.add_job.is_none()
            && matches!(self.input, InputMode::None)
            && self.overlay == Overlay::None
            && !self.confirm_remove;
        if !ready {
            self.close_deadline = None;
            return;
        }
        if let Some(delay) = self.auto_close_delay {
            let deadline = self.close_deadline.get_or_insert_with(|| now + delay);
            if now >= *deadline {
                self.should_exit = true;
            }
        }
    }

    fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if code == KeyCode::Char('o')
            && matches!(self.input, InputMode::None)
            && self.overlay == Overlay::None
            && !self.confirm_remove
        {
            self.auto_close_delay = None;
            self.close_deadline = None;
            self.notice = Some("Keep open enabled for this session.".into());
            return;
        }
        self.close_deadline = None;
        if let InputMode::AddUrl { buffer, error } = &mut self.input {
            match code {
                KeyCode::Esc => self.input = InputMode::None,
                KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => {
                    self.input = InputMode::None
                }
                KeyCode::Char(c) => {
                    buffer.push(c);
                    *error = None;
                }
                KeyCode::Backspace => {
                    buffer.pop();
                    *error = None;
                }
                KeyCode::Enter => {
                    let candidate = buffer.trim().to_string();
                    let valid = !candidate.chars().any(char::is_control)
                        && url::Url::parse(&candidate)
                            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
                    if valid {
                        self.input = InputMode::None;
                        self.start_add(candidate, None);
                    } else {
                        *error = Some("Enter a complete http:// or https:// URL.".into());
                    }
                }
                _ => {}
            }
            return;
        }
        if matches!(code, KeyCode::Char('q') | KeyCode::Char('Q'))
            || (code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL))
        {
            self.should_exit = true;
            return;
        }
        if self.overlay == Overlay::Options {
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.activity_scroll = self.activity_scroll.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.activity_scroll = self.activity_scroll.saturating_add(1)
                }
                KeyCode::PageUp => self.activity_scroll = self.activity_scroll.saturating_sub(10),
                KeyCode::PageDown => self.activity_scroll = self.activity_scroll.saturating_add(10),
                KeyCode::Home => self.activity_scroll = 0,
                KeyCode::End => self.activity_scroll = usize::MAX,
                _ => {}
            }
        }
        if self.overlay == Overlay::Activity {
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.activity_scroll = self.activity_scroll.saturating_add(1)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.activity_scroll = self.activity_scroll.saturating_sub(1)
                }
                KeyCode::PageUp => self.activity_scroll = self.activity_scroll.saturating_add(10),
                KeyCode::PageDown => self.activity_scroll = self.activity_scroll.saturating_sub(10),
                KeyCode::Home => self.activity_scroll = usize::MAX,
                KeyCode::End => self.activity_scroll = 0,
                _ => {}
            }
        }
        if self.overlay != Overlay::None {
            if code == KeyCode::Esc
                || (self.overlay == Overlay::Activity && code == KeyCode::Char('l'))
                || (self.overlay == Overlay::Options && code == KeyCode::Char('d'))
                || (self.overlay == Overlay::Help && code == KeyCode::Char('?'))
            {
                self.overlay = Overlay::None;
            }
            return;
        }
        if self.confirm_remove {
            match code {
                KeyCode::Enter => {
                    self.confirm_remove = false;
                    self.remove_selected();
                }
                KeyCode::Esc => self.confirm_remove = false,
                _ => {}
            }
            return;
        }
        match code {
            KeyCode::Esc => self.should_exit = true,
            KeyCode::Char('v') => {
                self.layout = self.layout.next();
                self.notice = Some(format!("Layout: {} (this session).", self.layout.as_str()));
            }
            KeyCode::Char('a') if self.factory.is_some() && self.add_job.is_none() => {
                self.input = InputMode::AddUrl {
                    buffer: String::new(),
                    error: None,
                };
                self.notice = None;
            }
            KeyCode::Char('l') => {
                self.activity_scroll = 0;
                self.overlay = Overlay::Activity;
            }
            KeyCode::Char('?') => self.overlay = Overlay::Help,
            KeyCode::Char('d') => {
                self.activity_scroll = 0;
                self.overlay = Overlay::Options;
            }
            KeyCode::Char('p') | KeyCode::Char(' ') => self.toggle_pause(),
            KeyCode::Char('P') => self.toggle_pause_all(),
            KeyCode::Char('x') | KeyCode::Char('s') => {
                if let Some(entry) = self.entries.get(self.selected) {
                    if !matches!(
                        entry.ui_status(),
                        TaskUiStatus::Downloading | TaskUiStatus::Paused | TaskUiStatus::Queued
                    ) {
                        return;
                    }
                    entry.control.stop();
                    self.notice = Some("Stop requested; partial file retained.".into());
                }
            }
            KeyCode::Char('r') if !self.entries.is_empty() => self.confirm_remove = true,
            KeyCode::Char('R') => self.retry_selected(),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Char(']') => {
                let count = self
                    .entries
                    .get(self.selected)
                    .and_then(|e| e.snapshot.as_ref())
                    .map_or(0, |s| s.connections.len());
                self.connection_scroll = self
                    .connection_scroll
                    .saturating_add(1)
                    .min(count.saturating_sub(1));
            }
            KeyCode::Char('[') => self.connection_scroll = self.connection_scroll.saturating_sub(1),
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(self.entries.len().saturating_sub(1));
        self.connection_scroll = 0;
        self.notice = None;
    }

    fn toggle_pause(&self) {
        if let Some(entry) = self.entries.get(self.selected) {
            match entry.ui_status() {
                TaskUiStatus::Paused => entry.control.resume(),
                TaskUiStatus::Downloading => entry.control.pause(),
                _ => {}
            }
        }
    }

    fn toggle_pause_all(&self) {
        let pause = self
            .entries
            .iter()
            .any(|e| e.ui_status() == TaskUiStatus::Downloading);
        for entry in &self.entries {
            if pause && entry.ui_status() == TaskUiStatus::Downloading {
                entry.control.pause();
            } else if !pause && entry.ui_status() == TaskUiStatus::Paused {
                entry.control.resume();
            }
        }
    }

    fn retire(&mut self, mut entry: Entry) {
        entry.control.remove();
        if let Some(h) = entry.snapshot_handle.take() {
            h.abort();
        }
        // Let the stopped worker flush partial data and resume state. It is
        // still bounded by the common shutdown deadline when the TUI quits.
        if let Some(h) = entry.handle.take() {
            self.retiring.push(h);
        }
    }

    fn remove_selected(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        let entry = self.entries.remove(self.selected);
        self.retire(entry);
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        self.connection_scroll = 0;
        self.notice = Some("Removed from list; file retained.".into());
    }

    fn start_add(&mut self, url: String, replace: Option<Arc<dyn TaskControl>>) {
        let Some(factory) = self.factory.clone() else {
            return;
        };
        if self.add_job.is_some() {
            return;
        }
        self.add_job = Some(AddJob {
            handle: tokio::spawn(async move { factory(&url).await }),
            replace,
        });
        self.notice = Some("Adding download…".into());
    }

    fn retry_selected(&mut self) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        if entry.ui_status() != TaskUiStatus::Failed {
            return;
        }
        if let Some(snapshot) = &entry.snapshot {
            self.start_add(snapshot.url.clone(), Some(entry.control.clone()));
        }
    }
}

#[cfg(test)]
mod tests;
