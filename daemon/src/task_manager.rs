use crate::concurrency::Limit;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::{broadcast, Mutex};
use zing_core::downloader::{ConflictPolicy, DownloadTask, TaskSnapshot};
use zing_core::engine::event::{EngineEvent, EventBus, TaskId};
use zing_core::storage::ControlFile;
use zing_core::util::run_hook;

/// Keep RPC/session metadata in sync with the core's authoritative file path.
fn update_snapshot(t: &mut TaskInfo, snap: &TaskSnapshot) {
    t.phase = snap.phase.clone();
    t.connection_note = snap.connection_note.clone();
    t.rename_note = snap.rename_note.clone();
    t.resumed = snap.resumed;
    if !snap.filename.is_empty() {
        t.filename = snap.filename.clone();
    }
    if snap.total_bytes > 0 {
        t.total_bytes = Some(snap.total_bytes);
    }
    t.downloaded = snap.bytes_downloaded;
    t.speed = snap.speed as f64;
    t.peak_speed = t.peak_speed.max(snap.peak_speed as f64);
    t.completed_blocks = snap.completed_blocks;
    t.total_blocks = snap.total_blocks;
    t.connections = snap
        .connections
        .iter()
        .map(|c| ConnInfo {
            id: c.id,
            segment_id: c.segment_id,
            speed_bytes_per_sec: c.speed_bytes_per_sec,
            bytes_downloaded: c.bytes_downloaded,
            addr: c.addr.clone(),
            started_secs_ago: c.started_at.elapsed().as_secs(),
        })
        .collect();
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_PENDING_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEntry {
    #[serde(default)]
    pub id: TaskId,
    pub url: String,
    pub filename: String,
    pub is_auto_name: bool,
    #[serde(default)]
    pub max_connections: Option<usize>,
    pub insecure: bool,
    pub max_download_rate: u64,
    pub proxy_url: Option<String>,
    pub mirrors: Vec<String>,
    pub bw_schedule: Option<String>,
    pub headers: Vec<(String, String)>,
    pub max_filesize: u64,
    pub checksum: Option<String>,
    pub low_speed_limit: u64,
    pub low_speed_time: u64,
    pub save_interval_secs: u64,
    pub on_download_complete: Option<String>,
    pub on_download_error: Option<String>,
    #[serde(default = "default_true")]
    pub end_game: bool,
    #[serde(default = "default_true")]
    pub throttle_reprobe: bool,
    #[serde(default)]
    pub auto_file_renaming: bool,
    #[serde(default)]
    pub allow_overwrite: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub retry_count: Option<u32>,
    #[serde(default)]
    pub retry_wait_ms: Option<u64>,
    #[serde(default)]
    pub connect_timeout_secs: Option<u64>,
    #[serde(default)]
    pub max_time_secs: Option<u64>,
    #[serde(default = "default_true_opt")]
    pub use_cd: Option<bool>,
    #[serde(default)]
    pub cert_path: Option<String>,
    #[serde(default)]
    pub cert_key_path: Option<String>,
    #[serde(default)]
    pub load_cookies: Option<String>,
    #[serde(default)]
    pub save_cookies: Option<String>,
    #[serde(default)]
    pub digest: bool,
    #[serde(default)]
    pub digest_user: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub body_content_type: Option<String>,
}

/// Per-task request options that used to be hardcoded in `spawn_worker` and
/// silently ignored the CLI flags that set them.
#[derive(Debug, Clone)]
pub struct RequestOptions {
    pub user_agent: Option<String>,
    pub retry_count: u32,
    pub retry_wait_ms: u64,
    pub connect_timeout_secs: u64,
    pub max_time_secs: u64,
    pub use_cd: bool,
    pub cert_path: Option<String>,
    pub cert_key_path: Option<String>,
    pub load_cookies: Option<String>,
    pub save_cookies: Option<String>,
    pub digest: bool,
    pub digest_user: Option<String>,
    pub spec: zing_core::http_method::RequestSpec,
}

impl Default for RequestOptions {
    /// Mirrors the values the daemon used to hardcode in `spawn_worker`, so an
    /// unset flag behaves exactly as before.
    fn default() -> Self {
        Self {
            user_agent: None,
            retry_count: 5,
            retry_wait_ms: 500,
            connect_timeout_secs: 30,
            max_time_secs: 300,
            use_cd: true,
            cert_path: None,
            cert_key_path: None,
            load_cookies: None,
            save_cookies: None,
            digest: false,
            digest_user: None,
            spec: zing_core::http_method::RequestSpec::get(),
        }
    }
}

fn default_true_opt() -> Option<bool> {
    Some(true)
}

/// Rebuild request options from a persisted session entry. Older session files
/// have no such fields, so every value falls back to the old daemon default.
pub fn opts_from_entry(entry: &SessionEntry) -> RequestOptions {
    let method = entry
        .method
        .as_deref()
        .and_then(|m| zing_core::http_method::HttpMethod::parse(m).ok())
        .unwrap_or_else(zing_core::http_method::HttpMethod::get);
    let body = entry.body.as_ref().map(|b| b.as_bytes().to_vec());
    RequestOptions {
        user_agent: entry.user_agent.clone(),
        retry_count: entry.retry_count.unwrap_or(5),
        retry_wait_ms: entry.retry_wait_ms.unwrap_or(500),
        connect_timeout_secs: entry.connect_timeout_secs.unwrap_or(30),
        max_time_secs: entry.max_time_secs.unwrap_or(300),
        use_cd: entry.use_cd.unwrap_or(true),
        cert_path: entry.cert_path.clone(),
        cert_key_path: entry.cert_key_path.clone(),
        load_cookies: entry.load_cookies.clone(),
        save_cookies: entry.save_cookies.clone(),
        digest: entry.digest,
        digest_user: entry.digest_user.clone(),
        spec: zing_core::http_method::RequestSpec::with_body(
            method,
            body,
            entry.body_content_type.clone(),
        ),
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct TaskInfo {
    pub phase: Option<String>,
    pub connection_note: Option<String>,
    pub rename_note: Option<String>,
    pub resumed: bool,
    pub verification: Option<String>,
    pub id: TaskId,
    pub url: String,
    pub filename: String,
    pub total_bytes: Option<u64>,
    pub downloaded: u64,
    pub speed: f64,
    pub peak_speed: f64,
    pub status: TaskStatus,
    pub is_auto_name: bool,
    pub max_connections: Option<usize>,
    pub insecure: bool,
    pub max_download_rate: u64,
    pub proxy_url: Option<String>,
    pub mirrors: Vec<String>,
    pub bw_schedule: Option<String>,
    pub headers: Vec<(String, String)>,
    pub max_filesize: u64,
    pub checksum: Option<String>,
    pub low_speed_limit: u64,
    pub low_speed_time: u64,
    pub save_interval_secs: u64,
    pub on_download_complete: Option<String>,
    pub on_download_error: Option<String>,
    pub end_game: bool,
    pub throttle_reprobe: bool,
    pub auto_file_renaming: bool,
    pub allow_overwrite: bool,
    pub worker_gen: u64,
    pub connections: Vec<ConnInfo>,
    pub completed_blocks: u32,
    pub total_blocks: u32,
    pub category: String,
    /// Request options previously hardcoded in `spawn_worker`.
    pub opts: RequestOptions,
}

/// Serializable snapshot of a single active connection for the TUI's
/// per-connection table (mirrors `core::segment::manager::ConnectionInfo`
/// without the non-serializable `Instant` fields).
#[derive(Debug, Clone, Serialize)]
pub struct ConnInfo {
    pub id: usize,
    pub segment_id: Option<usize>,
    pub speed_bytes_per_sec: f64,
    pub bytes_downloaded: u64,
    pub addr: String,
    pub started_secs_ago: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TaskStatus {
    Pending,
    Downloading,
    Paused,
    Completed,
    Stopped,
    Failed(String),
}

#[derive(Clone)]
pub struct TaskManager {
    tasks: Arc<Mutex<HashMap<TaskId, TaskInfo>>>,
    cancel_txs: Arc<Mutex<HashMap<TaskId, broadcast::Sender<()>>>>,
    download_tasks: Arc<Mutex<HashMap<TaskId, Arc<DownloadTask>>>>,
    worker_handles: Arc<Mutex<HashMap<TaskId, tokio::task::JoinHandle<()>>>>,
    bus: EventBus,
    session_path: PathBuf,
    concurrency: Arc<Limit>,
    pending_confirmations: Arc<Mutex<HashMap<u64, serde_json::Value>>>,
    auto_max_connections: Option<usize>,
    auto_small_threshold: Option<u64>,
    discard_probe_when_limited: Option<bool>,
}

/// Auto-tuning knobs, read from the same config file the CLI uses. Defaults
/// are the compiled-in values, so an absent file changes nothing.
fn read_auto_tuning() -> (Option<usize>, Option<u64>, Option<bool>) {
    let path = zing_core::util::config_path();
    let Ok(content) = std::fs::read_to_string(&path) else {
        return (None, None, None);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else {
        return (None, None, None);
    };
    let auto = v.get("auto");
    let num = |k: &str| auto.and_then(|a| a.get(k)).and_then(|x| x.as_u64());
    (
        num("max_connections").map(|n| n as usize),
        num("single_connection_below_mib"),
        auto.and_then(|a| a.get("discard_probe_when_rate_limited"))
            .and_then(|x| x.as_bool()),
    )
}

impl std::fmt::Debug for TaskManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskManager").finish_non_exhaustive()
    }
}

impl TaskManager {
    pub fn new() -> Self {
        let session_path = zing_core::util::session_path();
        let (auto_max_connections, auto_small_threshold, discard_probe_when_limited) =
            read_auto_tuning();
        Self {
            tasks: Arc::new(Mutex::new(HashMap::new())),
            cancel_txs: Arc::new(Mutex::new(HashMap::new())),
            download_tasks: Arc::new(Mutex::new(HashMap::new())),
            worker_handles: Arc::new(Mutex::new(HashMap::new())),
            bus: EventBus::new(),
            session_path,
            concurrency: Limit::new(0),
            pending_confirmations: Arc::new(Mutex::new(HashMap::new())),
            auto_max_connections,
            auto_small_threshold,
            discard_probe_when_limited,
        }
    }

    pub fn with_max_concurrent(max_concurrent: usize) -> Self {
        let mgr = Self::new();
        mgr.concurrency.set(max_concurrent);
        mgr
    }

    pub fn max_concurrent(&self) -> usize {
        self.concurrency.current()
    }

    pub async fn set_max_concurrent(&self, max_concurrent: usize) {
        self.concurrency.set(max_concurrent);
    }

    pub fn event_bus(&self) -> &EventBus {
        &self.bus
    }

    pub async fn save_session(&self) {
        let tasks = self.tasks.lock().await;
        let entries: Vec<SessionEntry> = tasks
            .values()
            .filter(|t| {
                matches!(
                    t.status,
                    TaskStatus::Pending | TaskStatus::Paused | TaskStatus::Downloading
                )
            })
            .map(|t| SessionEntry {
                id: t.id,
                url: t.url.clone(),
                filename: t.filename.clone(),
                is_auto_name: t.is_auto_name,
                max_connections: t.max_connections,
                insecure: t.insecure,
                max_download_rate: t.max_download_rate,
                proxy_url: t.proxy_url.clone(),
                mirrors: t.mirrors.clone(),
                bw_schedule: t.bw_schedule.clone(),
                headers: t.headers.clone(),
                max_filesize: t.max_filesize,
                checksum: t.checksum.clone(),
                low_speed_limit: t.low_speed_limit,
                low_speed_time: t.low_speed_time,
                save_interval_secs: t.save_interval_secs,
                on_download_complete: t.on_download_complete.clone(),
                on_download_error: t.on_download_error.clone(),
                end_game: t.end_game,
                throttle_reprobe: t.throttle_reprobe,
                auto_file_renaming: t.auto_file_renaming,
                allow_overwrite: t.allow_overwrite,
                paused: matches!(t.status, TaskStatus::Paused),
                category: t.category.clone(),
                user_agent: t.opts.user_agent.clone(),
                retry_count: Some(t.opts.retry_count),
                retry_wait_ms: Some(t.opts.retry_wait_ms),
                connect_timeout_secs: Some(t.opts.connect_timeout_secs),
                max_time_secs: Some(t.opts.max_time_secs),
                use_cd: Some(t.opts.use_cd),
                cert_path: t.opts.cert_path.clone(),
                cert_key_path: t.opts.cert_key_path.clone(),
                load_cookies: t.opts.load_cookies.clone(),
                save_cookies: t.opts.save_cookies.clone(),
                digest: t.opts.digest,
                digest_user: t.opts.digest_user.clone(),
                method: Some(t.opts.spec.method.as_str().to_string()),
                body: t
                    .opts
                    .spec
                    .body
                    .as_ref()
                    .map(|b| String::from_utf8_lossy(b.bytes()).to_string()),
                body_content_type: t.opts.spec.content_type.clone(),
            })
            .collect();
        if let Ok(json) = serde_json::to_string_pretty(&entries) {
            let result = async {
                if let Some(parent) = self.session_path.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                // Sessions can contain bearer tokens and proxy passwords.
                // Create new files privately and tighten existing files before
                // writing any session contents.
                let mut options = tokio::fs::OpenOptions::new();
                options.write(true).create(true).truncate(true);
                #[cfg(unix)]
                options.mode(0o600);
                let mut file = options.open(&self.session_path).await?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    file.set_permissions(std::fs::Permissions::from_mode(0o600))
                        .await?;
                }
                file.write_all(json.as_bytes()).await?;
                file.flush().await
            }
            .await;
            if let Err(error) = result {
                tracing::error!(path = %self.session_path.display(), %error, "Failed to save session");
            }
        }
    }

    pub async fn load_session(&self) -> Vec<SessionEntry> {
        let content = match tokio::fs::read_to_string(&self.session_path).await {
            Ok(c) => c,
            Err(_) => return vec![],
        };
        serde_json::from_str(&content).unwrap_or_default()
    }

    async fn insert_info(&self, info: TaskInfo) {
        let id = info.id;
        {
            let mut tasks = self.tasks.lock().await;
            tasks.insert(id, info);
        }
        self.save_session().await;
    }

    fn seed_next_id(min: u64) {
        let mut cur = NEXT_ID.load(Ordering::Relaxed);
        while cur < min {
            match NEXT_ID.compare_exchange(cur, min, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add_task(
        &self,
        url: &str,
        filename: &str,
        is_auto_name: bool,
        max_connections: Option<usize>,
        insecure: bool,
        max_download_rate: u64,
        proxy_url: Option<String>,
        mirrors: Vec<String>,
        bw_schedule: Option<String>,
        headers: Vec<(String, String)>,
        max_filesize: u64,
        checksum: Option<String>,
        low_speed_limit: u64,
        low_speed_time: u64,
        save_interval_secs: u64,
        on_download_complete: Option<String>,
        on_download_error: Option<String>,
        end_game: bool,
        throttle_reprobe: bool,
        auto_file_renaming: bool,
        allow_overwrite: bool,
        paused: bool,
        category: &str,
        opts: &RequestOptions,
    ) -> TaskId {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let opts = opts.clone();

        let info = TaskInfo {
            phase: None,
            connection_note: None,
            rename_note: None,
            resumed: false,
            verification: None,
            id,
            url: url.to_string(),
            filename: filename.to_string(),
            total_bytes: None,
            downloaded: 0,
            speed: 0.0,
            peak_speed: 0.0,
            status: if paused {
                TaskStatus::Paused
            } else {
                TaskStatus::Pending
            },
            is_auto_name,
            max_connections,
            insecure,
            max_download_rate,
            proxy_url: proxy_url.clone(),
            mirrors: mirrors.clone(),
            bw_schedule: bw_schedule.clone(),
            headers: headers.clone(),
            max_filesize,
            checksum: checksum.clone(),
            low_speed_limit,
            low_speed_time,
            save_interval_secs,
            on_download_complete: on_download_complete.clone(),
            on_download_error: on_download_error.clone(),
            end_game,
            throttle_reprobe,
            auto_file_renaming,
            allow_overwrite,
            worker_gen: 0,
            connections: Vec::new(),
            completed_blocks: 0,
            total_blocks: 0,
            category: category.to_string(),
            opts,
        };

        self.insert_info(info).await;
        self.bus.emit(EngineEvent::TaskCreated {
            id,
            url: url.to_string(),
        });
        self.spawn_worker(id).await;
        id
    }

    /// Restore a task from a persisted session entry, keeping its original id.
    /// Paused tasks are restored in the `Paused` state and are NOT started.
    pub async fn restore_task(&self, entry: SessionEntry) -> TaskId {
        let id = if entry.id > 0 {
            Self::seed_next_id(entry.id + 1);
            entry.id
        } else {
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        };

        let status = if entry.paused {
            TaskStatus::Paused
        } else {
            TaskStatus::Pending
        };

        let info = TaskInfo {
            phase: None,
            connection_note: None,
            rename_note: None,
            resumed: false,
            verification: None,
            id,
            url: entry.url.clone(),
            filename: entry.filename.clone(),
            total_bytes: None,
            downloaded: 0,
            speed: 0.0,
            peak_speed: 0.0,
            status,
            is_auto_name: entry.is_auto_name,
            max_connections: entry.max_connections,
            insecure: entry.insecure,
            max_download_rate: entry.max_download_rate,
            proxy_url: entry.proxy_url.clone(),
            mirrors: entry.mirrors.clone(),
            bw_schedule: entry.bw_schedule.clone(),
            headers: entry.headers.clone(),
            max_filesize: entry.max_filesize,
            checksum: entry.checksum.clone(),
            low_speed_limit: entry.low_speed_limit,
            low_speed_time: entry.low_speed_time,
            save_interval_secs: entry.save_interval_secs,
            on_download_complete: entry.on_download_complete.clone(),
            on_download_error: entry.on_download_error.clone(),
            end_game: entry.end_game,
            throttle_reprobe: entry.throttle_reprobe,
            auto_file_renaming: entry.auto_file_renaming,
            allow_overwrite: entry.allow_overwrite,
            worker_gen: 0,
            connections: Vec::new(),
            completed_blocks: 0,
            total_blocks: 0,
            category: entry.category.clone(),
            opts: opts_from_entry(&entry),
        };

        self.insert_info(info).await;
        self.bus
            .emit(EngineEvent::TaskCreated { id, url: entry.url });
        if !entry.paused {
            self.spawn_worker(id).await;
        }
        id
    }

    /// Spawn the download worker for `id`. The task id is allocated exactly once
    /// (in `add_task`/`restore_task`); this only (re)drives the worker for it.
    /// New tasks stay `Pending` until a `max_concurrent_downloads` permit is free.
    async fn spawn_worker(&self, id: TaskId) {
        let (info, gen) = {
            let mut tasks = self.tasks.lock().await;
            match tasks.get_mut(&id) {
                Some(t) => {
                    t.worker_gen += 1;
                    (t.clone(), t.worker_gen)
                }
                None => return,
            }
        };

        let concurrency = self.concurrency.clone();
        let tasks_arc2 = Arc::clone(&self.tasks);
        let dl_tasks_arc = Arc::clone(&self.download_tasks);
        let bus = self.bus.clone();
        let mut event_rx = self.bus.subscribe();
        let cancel_txs = Arc::clone(&self.cancel_txs);
        let (cancel_tx, shutdown_rx) = broadcast::channel(16);
        {
            let mut cancel_map = cancel_txs.lock().await;
            cancel_map.insert(id, cancel_tx.clone());
        }
        let mgr = self.clone();

        let url = info.url.clone();
        let filename = info.filename.clone();
        let is_auto_name = info.is_auto_name;
        let max_connections = info.max_connections;
        let insecure = info.insecure;
        let max_download_rate = info.max_download_rate;
        let proxy_url = info.proxy_url.clone();
        let mirrors = info.mirrors.clone();
        let bw_schedule = info.bw_schedule.clone();
        let headers = info.headers.clone();
        let max_filesize = info.max_filesize;
        let checksum2 = info.checksum.clone();
        let low_speed_limit = info.low_speed_limit;
        let low_speed_time = info.low_speed_time;
        let save_interval_secs = info.save_interval_secs;
        let end_game = info.end_game;
        let throttle_reprobe = info.throttle_reprobe;
        let auto_file_renaming = info.auto_file_renaming;
        let allow_overwrite = info.allow_overwrite;
        let hook_complete = info.on_download_complete.clone();
        let hook_error = info.on_download_error.clone();
        let opts = info.opts.clone();
        let auto_max_connections = self.auto_max_connections;
        let auto_small_threshold = self.auto_small_threshold;
        let discard_probe_when_limited = self.discard_probe_when_limited;

        let handles_arc = Arc::clone(&self.worker_handles);

        let evt_listener = tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match event_rx.recv().await {
                    Ok(EngineEvent::TaskCompleted { id: tid, .. }) if tid == id => break,
                    Ok(EngineEvent::TaskFailed { id: tid, .. }) if tid == id => break,
                    Err(RecvError::Closed) => break,
                    _ => {}
                }
            }
        });

        let worker_handle = tokio::spawn(async move {
            // Wait for a concurrency slot (tasks queue here as `Pending`). The
            // permit must be held for the whole worker lifetime, so it is bound
            // in the outer scope rather than inside an `if let` block.
            let _permit = concurrency.acquire().await;

            let should_run = {
                let mut tasks = tasks_arc2.lock().await;
                if let Some(t) = tasks.get_mut(&id) {
                    if t.worker_gen == gen && t.status == TaskStatus::Pending {
                        t.status = TaskStatus::Downloading;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };

            if !should_run {
                evt_listener.abort();
                mgr.save_session().await;
                return;
            }

            let cookie_jar = match opts.load_cookies.as_deref() {
                Some(path) => {
                    match zing_core::cookie_store::ZingCookieStore::from_netscape_file(path) {
                        Ok(store) => Some(Arc::new(store)),
                        Err(e) => {
                            tracing::warn!("Failed to load cookies from '{path}': {e}");
                            None
                        }
                    }
                }
                None => None,
            };

            let task = Arc::new(DownloadTask::new(
                id,
                &url,
                &filename,
                is_auto_name,
                false,
                max_connections,
                bus.clone(),
                insecure,
                max_download_rate,
                proxy_url.clone(),
                mirrors.clone(),
                bw_schedule.clone(),
                headers.clone(),
                max_filesize,
                opts.retry_count,
                opts.retry_wait_ms,
                opts.connect_timeout_secs,
                opts.max_time_secs,
                opts.user_agent.clone(),
                opts.use_cd,
                cookie_jar,
                opts.save_cookies.clone(),
                low_speed_limit,
                low_speed_time,
                save_interval_secs,
                None, // chunk_hashes — not supported in daemon mode
                opts.cert_path.clone(),
                opts.cert_key_path.clone(),
                opts.digest,
                end_game,
                throttle_reprobe,
                opts.spec.clone(),
            ));
            if opts.digest {
                if let Some(creds) = opts
                    .digest_user
                    .as_deref()
                    .or(opts.user_agent.as_deref())
                    .and_then(|c| c.split_once(':'))
                {
                    task.set_auth_credentials(creds.0, creds.1).await;
                }
            }
            task.set_conflict_policy(if allow_overwrite {
                ConflictPolicy::Overwrite
            } else if auto_file_renaming {
                ConflictPolicy::AutoRename
            } else {
                ConflictPolicy::Overwrite
            });
            task.set_auto_tuning(
                auto_max_connections,
                auto_small_threshold,
                discard_probe_when_limited,
            );

            // Store the DownloadTask so pause_task can call task.pause()
            // instead of sending a shutdown signal.
            {
                let mut dl_tasks = dl_tasks_arc.lock().await;
                dl_tasks.insert(id, task.clone());
            }

            // Poll `task.snapshot()` on a fixed interval so the daemon can relay
            // live per-connection data (addresses, speeds, block map) to the
            // TUI without wiring every core progress event into `TaskInfo`.
            let snapshot_task = task.clone();
            let poll_tasks = Arc::clone(&tasks_arc2);
            let snapshot_poller = tokio::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_millis(250));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    interval.tick().await;
                    let snap = snapshot_task.snapshot().await;
                    let mut tasks = poll_tasks.lock().await;
                    if let Some(t) = tasks.get_mut(&id) {
                        if t.worker_gen == gen {
                            update_snapshot(t, &snap);
                        }
                    }
                }
            });

            let result = task.run_with_shutdown(shutdown_rx).await;
            snapshot_poller.abort();
            let _ = snapshot_poller.await;
            // Fast downloads may finish before the next periodic snapshot.
            let final_snapshot = task.snapshot().await;

            let was_success = {
                let mut tasks = tasks_arc2.lock().await;
                let is_current = tasks.get(&id).map(|t| t.worker_gen == gen).unwrap_or(false);
                if !is_current {
                    false
                } else {
                    if let Some(t) = tasks.get_mut(&id) {
                        update_snapshot(t, &final_snapshot);
                    }
                    match &result {
                        Ok(()) => {
                            if let Some(t) = tasks.get_mut(&id) {
                                if t.status != TaskStatus::Paused {
                                    // Verify checksum if provided
                                    if let Some(ref chk) = checksum2 {
                                        let path = std::path::Path::new(&t.filename);
                                        match zing_core::checksum::verify_file(path, chk) {
                                            Ok(true) => {
                                                t.verification = Some("Verified".into());
                                                tracing::info!("Checksum: OK ({chk})");
                                            }
                                            Ok(false) => {
                                                t.verification = Some("Mismatch".into());
                                                let err =
                                                    format!("Checksum mismatch: expected {chk}");
                                                t.status = TaskStatus::Failed(err.clone());
                                                bus.emit(EngineEvent::TaskFailed {
                                                    id,
                                                    error: err,
                                                });
                                            }
                                            Err(e) => {
                                                t.verification = Some("Not verified".into());
                                                tracing::warn!(
                                                    "Checksum verification skipped: {e}"
                                                );
                                            }
                                        }
                                    }
                                    if matches!(t.status, TaskStatus::Failed(_)) {
                                        false
                                    } else {
                                        t.downloaded = t.total_bytes.unwrap_or(t.downloaded);
                                        t.status = TaskStatus::Completed;
                                        bus.emit(EngineEvent::TaskCompleted {
                                            id,
                                            total_bytes: t.downloaded,
                                            duration: std::time::Duration::ZERO,
                                            filename: t.filename.clone(),
                                        });
                                        true
                                    }
                                } else {
                                    true
                                }
                            } else {
                                true
                            }
                        }
                        Err(e) => {
                            if let Some(t) = tasks.get_mut(&id) {
                                if t.status != TaskStatus::Paused {
                                    t.status = TaskStatus::Failed(format!("{e}"));
                                }
                            }
                            tracing::error!("Task {id} failed: {e}");
                            bus.emit(EngineEvent::TaskFailed {
                                id,
                                error: format!("{e}"),
                            });
                            false
                        }
                    }
                }
            };

            // Execute hooks
            {
                let tasks = tasks_arc2.lock().await;
                let filename = tasks.get(&id).map(|t| t.filename.clone());
                drop(tasks);
                if let Some(ref fname) = filename {
                    if was_success {
                        if let Some(ref cmd) = hook_complete {
                            run_hook(cmd, fname);
                        }
                    } else if let Some(ref cmd) = hook_error {
                        run_hook(cmd, fname);
                    }
                }
            }

            // Only remove our own cancel channel; a resumed worker uses a new one.
            let is_current = {
                let tasks = tasks_arc2.lock().await;
                tasks.get(&id).map(|t| t.worker_gen == gen).unwrap_or(false)
            };
            if is_current {
                let mut cancel_map = cancel_txs.lock().await;
                cancel_map.remove(&id);
                // If the task was paused, keep the DownloadTask reference so
                // resume_task can call task.resume() instead of spawn_worker.
                let is_paused = {
                    let tasks = tasks_arc2.lock().await;
                    tasks
                        .get(&id)
                        .map(|t| t.status == TaskStatus::Paused)
                        .unwrap_or(false)
                };
                if !is_paused {
                    let mut dl_tasks = dl_tasks_arc.lock().await;
                    dl_tasks.remove(&id);
                }
            }

            evt_listener.abort();
            mgr.save_session().await;
            // Remove our handle so resume_task knows we exited
            let mut handles = handles_arc.lock().await;
            handles.remove(&id);
        });

        // Store the worker handle so resume_task can check if it's alive
        {
            let mut handles = self.worker_handles.lock().await;
            handles.insert(id, worker_handle);
        }
    }

    pub async fn pause_task(&self, id: TaskId) -> Result<(), String> {
        {
            let dl_tasks = self.download_tasks.lock().await;
            if let Some(task) = dl_tasks.get(&id) {
                task.pause();
                task.save_control_file().await;
            }
        }

        {
            let mut tasks = self.tasks.lock().await;
            match tasks.get_mut(&id) {
                Some(t) => {
                    if t.status == TaskStatus::Paused {
                        return Ok(());
                    }
                    t.status = TaskStatus::Paused;
                    self.bus.emit(EngineEvent::Paused {
                        id,
                        bytes_downloaded: t.downloaded,
                        total_bytes: t.total_bytes.unwrap_or(0),
                    });
                }
                None => return Err(format!("Task {id} not found")),
            }
        }
        self.save_session().await;
        Ok(())
    }

    pub async fn stop_task(&self, id: TaskId) -> Result<(), String> {
        self.stop_task_with_files(id, true).await
    }

    /// Stop the transfer while retaining its partial file and resume state.
    pub async fn halt_task(&self, id: TaskId) -> Result<(), String> {
        self.stop_task_with_files(id, false).await
    }

    async fn stop_task_with_files(&self, id: TaskId, delete_files: bool) -> Result<(), String> {
        // Signal the core task to stop (sets done=true, connections exit)
        {
            let dl_tasks = self.download_tasks.lock().await;
            if let Some(task) = dl_tasks.get(&id) {
                task.stop();
            }
        }

        // Legacy stop deletes files; the TUI's halt operation retains them
        // while allowing the worker to finish flushing partial data.
        if delete_files {
            let tasks = self.tasks.lock().await;
            if let Some(t) = tasks.get(&id) {
                let control_path = ControlFile::control_path(std::path::Path::new(&t.filename));
                let _ = tokio::fs::remove_file(&control_path).await;
                let _ = tokio::fs::remove_file(&t.filename).await;
            }
        }

        // Mark as Stopped
        {
            let mut tasks = self.tasks.lock().await;
            match tasks.get_mut(&id) {
                Some(t) => {
                    if t.status == TaskStatus::Stopped {
                        return Ok(());
                    }
                    t.status = TaskStatus::Stopped;
                    self.bus.emit(EngineEvent::TaskFailed {
                        id,
                        error: "Stopped".into(),
                    });
                }
                None => return Err(format!("Task {id} not found")),
            }
        }
        self.save_session().await;
        Ok(())
    }

    pub async fn remove_task(&self, id: TaskId) -> Result<(), String> {
        self.remove_task_record(id, true).await
    }

    /// Stop and forget a task without deleting downloaded data or resume state.
    pub async fn forget_task(&self, id: TaskId) -> Result<(), String> {
        self.remove_task_record(id, false).await
    }

    async fn remove_task_record(&self, id: TaskId, delete_files: bool) -> Result<(), String> {
        // Signal the core task to stop (sets done=true, connections exit)
        {
            let dl_tasks = self.download_tasks.lock().await;
            if let Some(task) = dl_tasks.get(&id) {
                task.stop();
            }
        }

        // Forgetting a record must not remove downloaded or resumable data.
        if delete_files {
            let tasks = self.tasks.lock().await;
            if let Some(t) = tasks.get(&id) {
                let control_path = ControlFile::control_path(std::path::Path::new(&t.filename));
                let _ = tokio::fs::remove_file(&control_path).await;
                let _ = tokio::fs::remove_file(&t.filename).await;
            }
        }

        // Remove from all maps
        {
            let mut cancel_map = self.cancel_txs.lock().await;
            cancel_map.remove(&id);
        }
        {
            let mut dl_tasks = self.download_tasks.lock().await;
            dl_tasks.remove(&id);
        }
        {
            let mut tasks = self.tasks.lock().await;
            tasks.remove(&id);
        }
        // Dropping a JoinHandle detaches it; the stopped worker still flushes.
        self.worker_handles.lock().await.remove(&id);
        self.save_session().await;
        Ok(())
    }

    pub async fn resume_task(&self, id: TaskId) -> Result<(), String> {
        // Check if the worker is still alive (handles differ from DownloadTask
        // existence: streaming-mode workers exit on pause but keep the DownloadTask).
        let worker_alive = {
            let handles = self.worker_handles.lock().await;
            handles.get(&id).map(|h| !h.is_finished()).unwrap_or(false)
        };

        {
            let mut tasks = self.tasks.lock().await;
            let task = tasks
                .get_mut(&id)
                .ok_or_else(|| format!("Task {id} not found"))?;
            if task.status != TaskStatus::Paused {
                return Err(format!(
                    "Task {id} is not paused (status: {:?})",
                    task.status
                ));
            }
            task.status = TaskStatus::Pending;
        }
        self.save_session().await;

        if worker_alive {
            // Worker is still running (segmented mode) — just signal resume
            {
                let mut tasks = self.tasks.lock().await;
                if let Some(t) = tasks.get_mut(&id) {
                    t.status = TaskStatus::Downloading;
                }
            }
            let dl_tasks = self.download_tasks.lock().await;
            if let Some(task) = dl_tasks.get(&id) {
                task.resume();
            }
        } else {
            // Worker exited (streaming mode) — re-create it from saved state
            self.spawn_worker(id).await;
        }
        Ok(())
    }

    pub async fn list_tasks(&self) -> Vec<TaskInfo> {
        let tasks = self.tasks.lock().await;
        let mut result: Vec<_> = tasks.values().cloned().collect();
        result.sort_by_key(|t| t.id);
        result
    }

    pub async fn get_task(&self, id: TaskId) -> Option<TaskInfo> {
        let tasks = self.tasks.lock().await;
        tasks.get(&id).cloned()
    }

    // ── Pending confirmations (non-silent downloads from extension) ──

    pub async fn add_pending_confirmation(&self, params: serde_json::Value) -> u64 {
        let id = NEXT_PENDING_ID.fetch_add(1, Ordering::Relaxed);
        let mut pending = self.pending_confirmations.lock().await;
        pending.insert(id, params);
        self.bus
            .emit(EngineEvent::PendingDownload { pending_id: id });
        id
    }

    pub async fn take_pending_confirmation(&self, id: u64) -> Option<serde_json::Value> {
        let mut pending = self.pending_confirmations.lock().await;
        pending.remove(&id)
    }

    pub async fn deny_pending_confirmation(&self, id: u64) -> bool {
        let mut pending = self.pending_confirmations.lock().await;
        pending.remove(&id).is_some()
    }

    pub async fn list_pending_confirmations(&self) -> Vec<(u64, serde_json::Value)> {
        let pending = self.pending_confirmations.lock().await;
        pending.iter().map(|(k, v)| (*k, v.clone())).collect()
    }
}

impl Default for TaskManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_add_and_list_task() {
        let mgr = TaskManager::new();
        let id = mgr
            .add_task(
                "http://example.com/file",
                "/tmp/test",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        let tasks = mgr.list_tasks().await;
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, id);
        assert_eq!(tasks[0].url, "http://example.com/file");
        assert_eq!(tasks[0].status, TaskStatus::Pending);
    }

    #[tokio::test]
    async fn test_pause_task() {
        use tokio::io::AsyncReadExt;

        // Start a local TCP listener that holds connections open without responding
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{}/file", addr);

        // Accept connections and hold them open indefinitely
        tokio::spawn(async move {
            loop {
                if let Ok((mut stream, _)) = listener.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        // Read whatever the client sends, then hold
                        let _ = stream.read(&mut buf).await;
                        // Hold connection open by waiting forever
                        loop {
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                    });
                }
            }
        });

        let mgr = TaskManager::new();
        let id = mgr
            .add_task(
                &url,
                "/tmp/test",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        // Let the task start and establish TCP connection
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        // Task should be alive — pause it
        mgr.pause_task(id).await.unwrap();

        let task = mgr.get_task(id).await.unwrap();
        assert_eq!(task.status, TaskStatus::Paused);
    }

    #[tokio::test]
    async fn test_pause_nonexistent_task() {
        let mgr = TaskManager::new();
        let result = mgr.pause_task(999).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_remove_task() {
        let mgr = TaskManager::new();
        let id = mgr
            .add_task(
                "http://example.com/file",
                "/tmp/test",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        mgr.remove_task(id).await.unwrap();

        let task = mgr.get_task(id).await;
        assert!(task.is_none(), "task should be removed");
    }

    #[tokio::test]
    async fn test_add_multiple_tasks() {
        let mgr = TaskManager::new();
        let id1 = mgr
            .add_task(
                "http://a.com/f1",
                "/tmp/f1",
                false,
                Some(2),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;
        let id2 = mgr
            .add_task(
                "http://b.com/f2",
                "/tmp/f2",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        let tasks = mgr.list_tasks().await;
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].id, id1);
        assert_eq!(tasks[1].id, id2);
    }

    #[tokio::test]
    async fn test_task_ids_increment() {
        let mgr = TaskManager::new();
        let id1 = mgr
            .add_task(
                "http://a.com/f1",
                "/tmp/f1",
                false,
                Some(2),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;
        let id2 = mgr
            .add_task(
                "http://b.com/f2",
                "/tmp/f2",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;
        assert!(id2 > id1, "task IDs should increment");
    }

    #[tokio::test]
    async fn test_remove_nonexistent_task() {
        let mgr = TaskManager::new();
        let result = mgr.remove_task(999).await;
        assert!(result.is_ok(), "removing nonexistent task should be ok");
    }

    #[tokio::test]
    async fn test_get_task() {
        let mgr = TaskManager::new();
        let id = mgr
            .add_task(
                "http://example.com/file",
                "/tmp/test",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        let task = mgr.get_task(id).await.unwrap();
        assert_eq!(task.id, id);
        assert_eq!(task.url, "http://example.com/file");
        assert_eq!(task.filename, "/tmp/test");

        let missing = mgr.get_task(999).await;
        assert!(missing.is_none());
    }

    #[tokio::test]
    async fn test_resume_keeps_same_id() {
        use tokio::io::AsyncReadExt;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{}/file", addr);

        tokio::spawn(async move {
            loop {
                if let Ok((mut stream, _)) = listener.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let _ = stream.read(&mut buf).await;
                        loop {
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                    });
                }
            }
        });

        let mgr = TaskManager::new();
        let id = mgr
            .add_task(
                &url,
                "/tmp/test",
                false,
                Some(4),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        mgr.pause_task(id).await.unwrap();
        assert_eq!(mgr.get_task(id).await.unwrap().status, TaskStatus::Paused);

        mgr.resume_task(id).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(
            mgr.get_task(id).await.unwrap().status,
            TaskStatus::Downloading
        );
    }

    #[tokio::test]
    async fn test_max_concurrent_queues_pending() {
        use tokio::io::AsyncReadExt;

        // Holding server: connections are accepted and held open, so the first
        // task stays Downloading and never releases its concurrency permit.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{}/file", addr);
        tokio::spawn(async move {
            loop {
                if let Ok((mut stream, _)) = listener.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let _ = stream.read(&mut buf).await;
                        loop {
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                    });
                }
            }
        });

        let mgr = TaskManager::with_max_concurrent(1);
        let id1 = mgr
            .add_task(
                &url,
                "/tmp/f1",
                false,
                Some(2),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;
        let id2 = mgr
            .add_task(
                &url,
                "/tmp/f2",
                false,
                Some(2),
                false,
                0,
                None,
                vec![],
                None,
                vec![],
                0,
                None,
                0,
                30,
                5,
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                "",
                &Default::default(),
            )
            .await;

        // Let the first worker acquire the permit and start downloading.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        let t1 = mgr.get_task(id1).await.unwrap();
        let t2 = mgr.get_task(id2).await.unwrap();
        assert_eq!(t1.status, TaskStatus::Downloading);
        assert_eq!(t2.status, TaskStatus::Pending);
    }

    /// Sessions must be saved on a fresh installation, with private permissions
    /// on Unix because they can contain bearer tokens and proxy passwords.
    #[tokio::test]
    async fn test_session_file_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut mgr = TaskManager::new();
        mgr.session_path = dir.path().join("new-config-dir").join("session.json");
        mgr.save_session().await;

        let content = tokio::fs::read_to_string(&mgr.session_path)
            .await
            .expect("session file should exist even when its directory is new");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&content).unwrap(),
            serde_json::json!([])
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = tokio::fs::metadata(&mgr.session_path).await.unwrap();
            let mode = meta.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "session.json must be 0600, found {:o}", mode);
        }
    }
    #[tokio::test]
    async fn tui_actions_retain_files_and_explicit_deletion_keeps_its_behavior() {
        for operation in ["forget", "remove", "halt", "stop"] {
            let keep_files = matches!(operation, "forget" | "halt");
            let dir = tempfile::tempdir().unwrap();
            let output = dir.path().join("download.bin");
            let control = ControlFile::control_path(&output);
            std::fs::write(&output, b"partial download").unwrap();
            std::fs::write(&control, b"resume state").unwrap();
            let mut mgr = TaskManager::new();
            mgr.session_path = dir.path().join("session.json");
            let id = mgr
                .add_task(
                    "https://example.com/file",
                    output.to_str().unwrap(),
                    false,
                    Some(1),
                    false,
                    0,
                    None,
                    vec![],
                    None,
                    vec![],
                    0,
                    None,
                    0,
                    30,
                    5,
                    None,
                    None,
                    true,
                    true,
                    false,
                    false,
                    false,
                    "",
                    &Default::default(),
                )
                .await;
            match operation {
                "forget" => mgr.forget_task(id).await.unwrap(),
                "remove" => mgr.remove_task(id).await.unwrap(),
                "halt" => mgr.halt_task(id).await.unwrap(),
                "stop" => mgr.stop_task(id).await.unwrap(),
                _ => unreachable!(),
            }
            if matches!(operation, "halt" | "stop") {
                assert_eq!(mgr.get_task(id).await.unwrap().status, TaskStatus::Stopped);
            } else {
                assert!(mgr.get_task(id).await.is_none());
            }
            if keep_files {
                assert_eq!(std::fs::read(&output).unwrap(), b"partial download");
                assert_eq!(std::fs::read(&control).unwrap(), b"resume state");
            } else {
                assert!(!output.exists());
                assert!(!control.exists());
            }
        }
    }
}
