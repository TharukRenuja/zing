use serde_json::Value;
#[cfg(feature = "tui")]
pub use zing_core::rpc::{add_uri, forget_task, halt_task, pause_task, resume_task, tell_status};
pub use zing_core::rpc::{daemon_is_running, daemon_version, send_request, set_max_concurrent};

/// Stop only event listeners when the user detaches; task ownership stays
/// with the daemon. JoinSet removes completed listeners before interruption.
pub async fn finish_display_listeners(
    handles: &mut tokio::task::JoinSet<()>,
    interrupt: impl std::future::Future<Output = ()>,
) {
    tokio::select! {
        _ = async {while handles.join_next().await.is_some() {}} => {},
        _ = interrupt => {
            handles.abort_all();
            while handles.join_next().await.is_some() {}
        },
    }
}

/// Drive the shared bar display from daemon events.
///
/// This used to carry its own copy of the progress templates, which is why
/// daemon mode rendered differently from standalone and missed every later
/// display fix. Both paths now share `BarDisplay`.
pub async fn subscribe_and_show_progress(
    mut stream: zing_core::rpc::EventStream,
    task_id: u64,
    progress_type: crate::args::ProgressType,
    display: &std::sync::Arc<std::sync::Mutex<crate::progress::BarDisplay>>,
    filename: String,
    summary: &std::sync::Arc<std::sync::Mutex<RemoteSummary>>,
) -> Option<Completion> {
    let mut done = None;

    loop {
        let event: Value = match stream.next().await {
            Some(v) => v,
            None => break,
        };

        let event_type = event.get("event").and_then(|v| v.as_str()).unwrap_or("");
        let id = event.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        if id != task_id {
            continue;
        }

        summary.lock().unwrap().apply_event(&event);
        use crate::args::ProgressType;
        match progress_type {
            ProgressType::Json => {
                println!("{}", serde_json::to_string(&event).unwrap_or_default());
            }
            ProgressType::Bar => match event_type {
                "TaskCreated" => {
                    lock(display).on_created(id, &filename);
                    lock(display).on_phase(id, "Queued");
                }
                "TaskRenamed" => {
                    if let Some(name) = event.get("filename").and_then(|v| v.as_str()) {
                        lock(display).on_renamed(id, name);
                    }
                }
                "TaskPhase" => {
                    if let Some(phase) = event.get("phase").and_then(|v| v.as_str()) {
                        lock(display).on_phase(id, phase);
                    }
                }
                "TaskProgress" => {
                    let num = |k: &str| event.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
                    lock(display).on_progress(
                        id,
                        Some(&filename),
                        &crate::progress::ProgressView {
                            bytes_downloaded: num("bytes_downloaded"),
                            total_bytes: event.get("total_bytes").and_then(|v| v.as_u64()),
                            speed_bytes_per_sec: event
                                .get("speed_bytes_per_sec")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0),
                            connections: num("connections") as usize,
                            completed_blocks: num("completed_blocks") as u32,
                            total_blocks: num("total_block_count") as u32,
                            endgame: event
                                .get("endgame")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                        },
                    );
                }
                "TaskCompleted" => lock(display).on_completed(id),
                "TaskFailed" => lock(display).on_failed(id),
                _ => {}
            },
            ProgressType::None => {}
        }
        if event_type == "TaskCompleted" {
            done = Some(Completion {
                total_bytes: event
                    .get("total_bytes")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                duration_secs: event
                    .get("duration_secs")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
                filename: event
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&filename)
                    .to_owned(),
            });
            break;
        }
        if event_type == "TaskFailed" {
            break;
        }
    }
    done
}

/// A finished task, as reported by the daemon.
#[derive(Clone)]
pub struct Completion {
    pub total_bytes: u64,
    pub duration_secs: f64,
    pub filename: String,
}

fn lock(
    display: &std::sync::Arc<std::sync::Mutex<crate::progress::BarDisplay>>,
) -> std::sync::MutexGuard<'_, crate::progress::BarDisplay> {
    display.lock().unwrap_or_else(|e| e.into_inner())
}

/// Last observed state of one task owned by this CLI invocation.
#[derive(Clone)]
pub struct RemoteSummary {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub status: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub completion: Option<Completion>,
    pub error: Option<String>,
}
impl RemoteSummary {
    pub fn new(id: u64, url: String) -> Self {
        Self {
            id,
            filename: zing_core::filename::from_url(&url),
            url,
            status: "Pending".into(),
            downloaded: 0,
            total: None,
            completion: None,
            error: None,
        }
    }
    pub fn apply_status(&mut self, value: &Value) {
        if let Some(name) = value["filename"].as_str() {
            self.filename = name.into();
        }
        if let Some(status) = value["status"].as_str() {
            self.status = status.into();
        }
        self.downloaded = value["downloaded"].as_u64().unwrap_or(self.downloaded);
        self.total = value["total_bytes"].as_u64().or(self.total);
        self.error = value["error"]
            .as_str()
            .map(str::to_owned)
            .or(self.error.take());
    }
    fn apply_event(&mut self, value: &Value) {
        match value["event"].as_str().unwrap_or("") {
            "TaskPhase" => self.status = "Downloading".into(),
            "TaskRenamed" => {
                if let Some(name) = value["filename"].as_str() {
                    self.filename = name.into()
                }
            }
            "TaskProgress" => {
                self.downloaded = value["bytes_downloaded"]
                    .as_u64()
                    .unwrap_or(self.downloaded);
                self.total = value["total_bytes"].as_u64().or(self.total);
            }
            "Paused" => self.status = "Paused".into(),
            "Resumed" => self.status = "Downloading".into(),
            "TaskCompleted" => {
                self.status = "Completed".into();
                self.completion = Some(Completion {
                    filename: value["filename"].as_str().unwrap_or(&self.filename).into(),
                    total_bytes: value["total_bytes"].as_u64().unwrap_or(self.downloaded),
                    duration_secs: value["duration_secs"].as_f64().unwrap_or(0.0),
                });
            }
            "TaskFailed" => {
                self.status = "Failed".into();
                self.error = value["error"].as_str().map(str::to_owned)
            }
            _ => {}
        }
    }
    pub fn queued(&self) -> bool {
        self.status == "Pending"
    }
    pub fn unfinished(&self) -> bool {
        !matches!(self.status.as_str(), "Completed" | "Stopped")
            && !self.status.starts_with("Failed")
    }
    pub fn lines(&self) -> Vec<String> {
        use crate::output::{self, Role};
        let name = format!(
            "{} [#{}]",
            crate::progress::base_name(&self.filename),
            self.id
        );
        if let Some(done) = &self.completion {
            return output::completion(
                &format!("{} [#{}]", done.filename, self.id),
                done.total_bytes,
                std::time::Duration::from_secs_f64(done.duration_secs.max(0.0)),
                None,
            );
        }
        let (label, role) = match self.status.as_str() {
            "Completed" => ("✓ Complete", Role::Success),
            "Pending" => ("○ Queued in background", Role::Muted),
            "Paused" => ("⏸ Paused", Role::Warning),
            "Stopped" => ("■ Stopped", Role::Muted),
            s if s.starts_with("Failed") => ("✗ Failed", Role::Error),
            "Unknown" => ("? Status unavailable", Role::Warning),
            _ => ("↗ Running in background", Role::Accent),
        };
        let suffix = if let Some(error) = &self.error {
            format!(" — {error}")
        } else if self.queued() {
            format!(" [#{}]", self.id)
        } else if self.status == "Completed" {
            format!(" — {}", output::bytes(self.downloaded))
        } else {
            format!(
                " — {}",
                output::transfer_progress(self.downloaded, self.total)
            )
        };
        let label_name = if self.queued() {
            self.url.as_str()
        } else {
            &name
        };
        vec![output::status_line(label, role, label_name, &suffix)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn detaching_after_an_earlier_completion_never_polls_it_twice() {
        let mut handles = tokio::task::JoinSet::new();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        handles.spawn(async move {
            let _ = done_tx.send(());
        });
        handles.spawn(std::future::pending());
        done_rx.await.unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            finish_display_listeners(&mut handles, async {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }),
        )
        .await
        .unwrap();
        assert!(handles.is_empty());
    }

    #[test]
    fn events_and_status_refresh_distinguish_background_ownership() {
        let mut task = RemoteSummary::new(42, "https://example.com/encoded-token".into());
        assert!(task.queued());
        task.apply_event(&json!({"event":"TaskPhase","phase":"Probing"}));
        assert!(!task.queued());
        task.apply_status(
            &json!({"status":"Paused","filename":"file.bin","downloaded":1024,"total_bytes":4096}),
        );
        assert!(task.unfinished());
        let text = task.lines().join("\n");
        assert!(text.contains("Paused") && text.contains("#42") && !text.contains("Running"));
        task.apply_event(&json!({"event":"TaskCompleted","filename":"file.bin","total_bytes":4096,"duration_secs":2.0}));
        assert!(!task.unfinished());
        let text = task.lines().join("\n");
        assert!(
            text.contains("Complete")
                && text.contains("4.00 KiB")
                && text.contains("avg 2.00 KiB/s")
        );
    }
}
