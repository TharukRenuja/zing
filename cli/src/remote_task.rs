use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use zing_core::downloader::TaskSnapshot;
use zing_core::segment::manager::ConnectionInfo;
use zing_tui::task::{TaskControl, TaskUiStatus};

use crate::daemon_client;

/// A task driven by the zing daemon over its RPC socket.
///
/// The TUI does not spawn a run loop for remote tasks (the daemon owns the
/// download); it polls `zing.tellStatus` for snapshots and proxies control
/// actions (pause/resume/remove) back to the daemon.
pub struct RemoteTask {
    id: u64,
    presentation: Mutex<zing_core::presentation::TaskPresentation>,
    label: Mutex<String>,
    url: String,
    last_snapshot: Mutex<Option<TaskSnapshot>>,
    last_status: Mutex<String>,
    paused: Arc<AtomicBool>,
}

impl RemoteTask {
    pub fn with_status(id: u64, url: String, label: String, initial_status: &str) -> Arc<Self> {
        let paused = initial_status == "Paused";
        Arc::new(Self {
            id,
            presentation: Mutex::new(Default::default()),
            url,
            label: Mutex::new(label),
            last_snapshot: Mutex::new(None),
            last_status: Mutex::new(initial_status.to_string()),
            paused: Arc::new(AtomicBool::new(paused)),
        })
    }

    pub fn set_presentation(&self, presentation: zing_core::presentation::TaskPresentation) {
        *self.presentation.lock().unwrap() = presentation;
    }

    fn apply_status(&self, status: &str) {
        *self.last_status.lock().unwrap() = status.to_string();
        self.paused.store(status == "Paused", Ordering::Release);
    }
}

impl TaskControl for RemoteTask {
    fn presentation(&self) -> zing_core::presentation::TaskPresentation {
        self.presentation.lock().unwrap().clone()
    }
    fn daemon_id(&self) -> Option<u64> {
        Some(self.id)
    }
    fn start(
        &self,
        _shutdown: broadcast::Receiver<()>,
        _sem: Option<Arc<tokio::sync::Semaphore>>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        None
    }

    fn snapshot(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = TaskSnapshot> + Send + '_>> {
        Box::pin(async move {
            match daemon_client::tell_status(self.id).await {
                Ok(v) => {
                    if let Ok(mut details) = serde_json::from_value::<
                        zing_core::presentation::TaskPresentation,
                    >(v["presentation"].clone())
                    {
                        details.preserve_sources(&self.presentation.lock().unwrap());
                        *self.presentation.lock().unwrap() = details;
                    }
                    let status = v
                        .get("status")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string();
                    self.apply_status(&status);
                    let done = v
                        .get("done")
                        .and_then(|x| x.as_bool())
                        .unwrap_or_else(|| status == "Completed" || status.starts_with("Failed"));
                    let paused = v
                        .get("paused")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(status == "Paused");
                    let now = Instant::now();
                    let connections = v
                        .get("connections")
                        .and_then(|c| c.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|c| {
                                    Some(ConnectionInfo {
                                        id: c.get("id")?.as_u64()? as usize,
                                        segment_id: c
                                            .get("segment_id")?
                                            .as_u64()
                                            .map(|s| s as usize),
                                        speed_bytes_per_sec: c
                                            .get("speed_bytes_per_sec")?
                                            .as_f64()?,
                                        bytes_downloaded: c.get("bytes_downloaded")?.as_u64()?,
                                        started_at: now
                                            - Duration::from_secs(
                                                c.get("started_secs_ago")?.as_u64()?,
                                            ),
                                        last_update: now,
                                        addr: c.get("addr")?.as_str()?.to_string(),
                                    })
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let snap = TaskSnapshot {
                        phase: v["phase"].as_str().map(str::to_owned),
                        connection_note: v["connection_note"].as_str().map(str::to_owned),
                        rename_note: v["rename_note"].as_str().map(str::to_owned),
                        resumed: v["resumed"].as_bool().unwrap_or(false),
                        url: v
                            .get("url")
                            .and_then(|x| x.as_str())
                            .unwrap_or(&self.url)
                            .to_string(),
                        filename: v
                            .get("filename")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        bytes_downloaded: v.get("downloaded").and_then(|x| x.as_u64()).unwrap_or(0),
                        total_bytes: v.get("total_bytes").and_then(|x| x.as_u64()).unwrap_or(0),
                        speed: v
                            .get("speed")
                            .and_then(|x| x.as_f64().map(|f| f as u64))
                            .unwrap_or(0),
                        peak_speed: v
                            .get("peak_speed")
                            .and_then(|x| x.as_f64().map(|f| f as u64))
                            .unwrap_or(0),
                        done,
                        endgame: false,
                        paused,
                        connections,
                        completed_blocks: v
                            .get("completed_blocks")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0) as u32,
                        total_blocks: v.get("total_blocks").and_then(|x| x.as_u64()).unwrap_or(0)
                            as u32,
                    };
                    if !snap.filename.is_empty() {
                        *self.label.lock().unwrap() = snap.filename.clone();
                    }
                    *self.last_snapshot.lock().unwrap() = Some(snap.clone());
                    snap
                }
                Err(_) => {
                    let fallback =
                        self.last_snapshot
                            .lock()
                            .unwrap()
                            .clone()
                            .unwrap_or_else(|| TaskSnapshot {
                                phase: None,
                                connection_note: None,
                                rename_note: None,
                                resumed: false,
                                url: self.url.clone(),
                                filename: self.label.lock().unwrap().clone(),
                                bytes_downloaded: 0,
                                total_bytes: 0,
                                speed: 0,
                                peak_speed: 0,
                                done: false,
                                endgame: false,
                                paused: false,
                                connections: Vec::new(),
                                completed_blocks: 0,
                                total_blocks: 0,
                            });
                    fallback
                }
            }
        })
    }

    fn pause(&self) {
        self.paused.store(true, Ordering::Release);
        let id = self.id;
        tokio::spawn(async move {
            if let Err(e) = daemon_client::pause_task(id).await {
                tracing::warn!("pause RPC failed for task {id}: {e}");
            }
        });
    }

    fn resume(&self) {
        self.paused.store(false, Ordering::Release);
        let id = self.id;
        tokio::spawn(async move {
            if let Err(e) = daemon_client::resume_task(id).await {
                tracing::warn!("resume RPC failed for task {id}: {e}");
            }
        });
    }

    fn stop(&self) {
        let id = self.id;
        tokio::spawn(async move {
            if let Err(e) = daemon_client::halt_task(id).await {
                // Old daemons do not support non-destructive stop. Pausing is
                // safe; falling back to zing.stop would delete partial data.
                let _ = daemon_client::pause_task(id).await;
                tracing::warn!(
                    "Could not stop task {id} while retaining its files; pause requested: {e}"
                );
            }
        });
    }

    fn remove(&self) {
        let id = self.id;
        tokio::spawn(async move {
            // A separate method is intentional: older daemons must reject
            // forgetting instead of interpreting it as destructive removal.
            if let Err(e) = daemon_client::forget_task(id).await {
                let _ = daemon_client::pause_task(id).await;
                tracing::warn!("Task {id} could not be forgotten; its record was retained and pause requested: {e}");
            }
        });
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    fn failure_reason(&self) -> Option<String> {
        let status = self.last_status.lock().unwrap();
        if !status.starts_with("Failed") {
            return None;
        }
        // The daemon serializes TaskStatus::Failed(String) using Debug.
        let reason = status
            .strip_prefix("Failed(")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| serde_json::from_str::<String>(s).ok())
            .unwrap_or_else(|| status.clone());
        Some(zing_core::presentation::redact_urls(&reason))
    }

    fn ui_status(&self) -> TaskUiStatus {
        let status = self.last_status.lock().unwrap().clone();
        match status.as_str() {
            "Pending" => TaskUiStatus::Queued,
            "Paused" => TaskUiStatus::Paused,
            "Completed" => TaskUiStatus::Done,
            "Stopped" => TaskUiStatus::Stopped,
            s if s.starts_with("Failed") => TaskUiStatus::Failed,
            _ => TaskUiStatus::Downloading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_failure_exposes_the_daemon_reason() {
        let task = RemoteTask::with_status(
            1,
            "https://example.com/file".into(),
            "file".into(),
            r#"Failed("HTTP 503")"#,
        );
        assert_eq!(task.failure_reason().as_deref(), Some("HTTP 503"));
        task.apply_status("Downloading");
        assert!(task.failure_reason().is_none());
    }
}
