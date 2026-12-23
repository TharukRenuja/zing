use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tokio::sync::broadcast;
use zing_core::downloader::{DownloadTask, TaskSnapshot};

/// The UI-facing status of a task, independent of whether it is driven
/// in-process (standalone) or by the daemon (remote).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskUiStatus {
    Queued,
    Downloading,
    Paused,
    Done,
    Failed,
    Stopped,
}

/// Abstraction over a download task so the TUI can drive both in-process
/// tasks and daemon-managed tasks through one interface.
pub trait TaskControl: Send + Sync {
    /// Begin driving the task. Returns a join handle for in-process tasks
    /// (used to abort/await on exit); remote tasks return `None`.
    fn start(
        &self,
        shutdown: broadcast::Receiver<()>,
        sem: Option<Arc<tokio::sync::Semaphore>>,
    ) -> Option<tokio::task::JoinHandle<()>>;

    /// Fetch the latest snapshot of this task.
    fn snapshot(&self) -> Pin<Box<dyn Future<Output = TaskSnapshot> + Send + '_>>;

    fn pause(&self);
    fn resume(&self);
    fn stop(&self);
    /// Stop and forget the task, retaining downloaded data and resume files.
    fn remove(&self);
    fn is_paused(&self) -> bool;
    fn ui_status(&self) -> TaskUiStatus;

    fn presentation(&self) -> zing_core::presentation::TaskPresentation {
        Default::default()
    }

    fn daemon_id(&self) -> Option<u64> {
        None
    }

    fn failure_reason(&self) -> Option<String> {
        None
    }
}

/// In-process task driven by the TUI's own runtime.
pub struct LocalTask {
    presentation: zing_core::presentation::TaskPresentation,
    task: Arc<DownloadTask>,
    flags: Arc<EntryFlags>,
}

#[derive(Default)]
struct EntryFlags {
    started: std::sync::atomic::AtomicBool,
    finished: std::sync::atomic::AtomicBool,
    ok: std::sync::atomic::AtomicBool,
    stopped: std::sync::atomic::AtomicBool,
    error: std::sync::Mutex<Option<String>>,
}

impl LocalTask {
    pub fn new(task: Arc<DownloadTask>) -> Arc<Self> {
        Arc::new(Self {
            task,
            presentation: Default::default(),
            flags: Arc::new(EntryFlags::default()),
        })
    }
    pub fn with_presentation(
        task: Arc<DownloadTask>,
        presentation: zing_core::presentation::TaskPresentation,
    ) -> Arc<Self> {
        Arc::new(Self {
            task,
            presentation,
            flags: Arc::new(EntryFlags::default()),
        })
    }
}

impl TaskControl for LocalTask {
    fn presentation(&self) -> zing_core::presentation::TaskPresentation {
        self.presentation.clone()
    }
    fn start(
        &self,
        shutdown: broadcast::Receiver<()>,
        sem: Option<Arc<tokio::sync::Semaphore>>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let flags = Arc::clone(&self.flags);
        let task = Arc::clone(&self.task);
        let mut shutdown = shutdown;
        Some(tokio::spawn(async move {
            let mut interrupted = shutdown.resubscribe();
            if !matches!(
                shutdown.try_recv(),
                Err(broadcast::error::TryRecvError::Empty)
            ) {
                return;
            }
            // Wait for a concurrency permit, but stay responsive to shutdown so
            // quitting the TUI never blocks behind queued tasks.
            let _permit = if let Some(ref s) = sem {
                let permit = tokio::select! {
                    biased;
                    _ = shutdown.recv() => None,
                    permit = s.acquire() => permit.ok(),
                };
                match permit {
                    Some(permit) => Some(permit),
                    None => {
                        tracing::debug!("Task released before starting: shutdown requested");
                        return;
                    }
                }
            } else {
                None
            };
            flags.started.store(true, Ordering::Release);
            let res = task.run_with_shutdown(shutdown).await;
            if matches!(
                interrupted.try_recv(),
                Ok(()) | Err(broadcast::error::TryRecvError::Lagged(_))
            ) {
                flags.stopped.store(true, Ordering::Release);
            }
            if let Err(error) = &res {
                *flags.error.lock().unwrap() = Some(format!("{error:#}"));
                tracing::error!(%error, "Download failed");
            }
            flags.ok.store(res.is_ok(), Ordering::Release);
            flags.finished.store(true, Ordering::Release);
        }))
    }

    fn snapshot(&self) -> Pin<Box<dyn Future<Output = TaskSnapshot> + Send + '_>> {
        Box::pin(self.task.snapshot())
    }

    fn pause(&self) {
        self.task.pause();
        let task = self.task.clone();
        tokio::spawn(async move {
            task.save_control_file().await;
        });
    }

    fn resume(&self) {
        self.task.resume();
    }

    fn stop(&self) {
        self.flags.stopped.store(true, Ordering::Release);
        self.task.stop();
    }

    fn remove(&self) {
        self.stop();
    }

    fn is_paused(&self) -> bool {
        self.task.is_paused()
    }

    fn failure_reason(&self) -> Option<String> {
        self.flags
            .error
            .lock()
            .unwrap()
            .as_deref()
            .map(zing_core::presentation::redact_urls)
    }

    fn ui_status(&self) -> TaskUiStatus {
        use std::sync::atomic::Ordering;
        if self.flags.stopped.load(Ordering::Acquire) {
            return TaskUiStatus::Stopped;
        }
        if self.flags.finished.load(Ordering::Acquire) {
            return if self.flags.ok.load(Ordering::Acquire) {
                TaskUiStatus::Done
            } else {
                TaskUiStatus::Failed
            };
        }
        if !self.flags.started.load(Ordering::Acquire) {
            return TaskUiStatus::Queued;
        }
        if self.task.is_paused() {
            return TaskUiStatus::Paused;
        }
        TaskUiStatus::Downloading
    }
}
