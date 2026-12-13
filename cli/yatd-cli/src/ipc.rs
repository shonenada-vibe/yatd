use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, Mutex};
use yatd_core::{
    resolve_agent_sync_scope, resolve_auth, resolve_machine_name, runtime_dir, AgentSession,
    AgentSyncScope, ConnectionMode, FlushReport, LocalConfig, LocalStore, NotionHttp,
    NotionSource, NotionTransport, NtnCli, Planner, ProjectKind, QueuedMutation, QuickAdd,
    ResolvedAuth, StoreSnapshot, SyncEngine, TaskChange, TaskDate, TaskStatus, TodoTask,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum RpcRequest {
    Ping,
    Snapshot,
    Subscribe,
    Sync {
        #[serde(default)]
        force_full: bool,
    },
    Flush,
    QuickAdd {
        text: String,
        #[serde(default)]
        default_project_id: Option<String>,
    },
    CreateTask {
        task: TodoTask,
    },
    UpdateTask {
        task_id: String,
        changes: Vec<TaskChange>,
    },
    CompleteTask {
        task_id: String,
    },
    ReopenTask {
        task_id: String,
    },
    StartTask {
        task_id: String,
        #[serde(default)]
        session: Option<AgentSession>,
    },
    SliceTask {
        parent_id: String,
        title: String,
        #[serde(default)]
        status: Option<TaskStatus>,
        #[serde(default)]
        notes: Option<String>,
        #[serde(default)]
        session: Option<AgentSession>,
    },
    AttachAgent {
        task_id: String,
        session: AgentSession,
    },
    DetachAgent {
        task_id: String,
        #[serde(default)]
        session_id: Option<String>,
        #[serde(default)]
        agent: Option<String>,
    },
    CarryOver {
        task_id: String,
    },
    TrashTask {
        task_id: String,
    },
    MoveTask {
        task_id: String,
        target_project_id: String,
    },
    RestoreTask {
        task: TodoTask,
    },
    AuthStatus,
    SetToken {
        token: String,
    },
    InitLists,
    CreateProject {
        name: String,
        #[serde(default)]
        kind: Option<ProjectKind>,
    },
    BindRepo {
        #[serde(default)]
        project: Option<String>,
        remote: String,
        repo_name: String,
    },
    GetConfig,
    SetConfig {
        #[serde(default)]
        poll_seconds: Option<u64>,
        #[serde(default)]
        day_start_hour: Option<i32>,
        #[serde(default)]
        machine_name: Option<String>,
        #[serde(default)]
        agent_sync_scope: Option<AgentSyncScope>,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RpcMessage {
    Ok {
        snapshot: Option<StoreSnapshot>,
        task: Option<TodoTask>,
        message: Option<String>,
    },
    Err {
        error: String,
    },
    Event {
        snapshot: StoreSnapshot,
    },
}

pub fn build_transport_from_auth(auth: &ResolvedAuth) -> Arc<dyn NotionTransport> {
    match auth {
        ResolvedAuth::Token(tok) => Arc::new(NotionHttp::new(tok.clone())),
        ResolvedAuth::NtnCli(exe) => Arc::new(NtnCli::new(exe.clone())),
    }
}

pub fn build_transport(cfg: &LocalConfig) -> Option<Arc<dyn NotionTransport>> {
    resolve_auth(cfg).map(|a| build_transport_from_auth(&a))
}

#[cfg(unix)]
pub fn socket_path(rt_dir: &Path) -> PathBuf {
    rt_dir.join("ipc.sock")
}

#[cfg(windows)]
pub fn addr_file_path(rt_dir: &Path) -> PathBuf {
    rt_dir.join("daemon.addr")
}

struct DaemonState {
    store: LocalStore,
    sync_engine: Option<Arc<SyncEngine>>,
    auth_fingerprint: Option<ResolvedAuth>,
    sync_enabled: bool,
    custom_transport: bool,
    id_remap: HashMap<String, String>,
    in_flight_creates: HashSet<String>,
}

impl DaemonState {
    fn resolve_id(&self, id: &str) -> String {
        self.id_remap
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn mark_inflight_creates(&mut self) {
        self.in_flight_creates.clear();
        for q in &self.store.queue {
            if let QueuedMutation::Create { local_id, .. } = q {
                self.in_flight_creates.insert(local_id.clone());
            }
        }
    }

    fn apply_flush_report(
        &mut self,
        synced_snapshot: StoreSnapshot,
        report: &FlushReport,
        replace_full_snapshot: bool,
    ) {
        for (local_id, real_id) in &report.id_remap {
            self.id_remap.insert(local_id.clone(), real_id.clone());
        }
        self.in_flight_creates.clear();
        self.store
            .reconcile_after_network(synced_snapshot, report, replace_full_snapshot);
    }
}

fn ensure_sync_engine(guard: &mut DaemonState, cfg_dir: &Path) -> Option<Arc<SyncEngine>> {
    if !guard.sync_enabled {
        return None;
    }
    if guard.custom_transport {
        return guard.sync_engine.clone();
    }
    let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
    let current_auth = resolve_auth(&cfg);
    if current_auth != guard.auth_fingerprint || guard.sync_engine.is_none() {
        guard.sync_engine = current_auth
            .as_ref()
            .map(|auth| Arc::new(SyncEngine::new(build_transport_from_auth(auth))));
        guard.auth_fingerprint = current_auth;
    }
    guard.sync_engine.clone()
}

pub struct DaemonHub {
    state: Arc<Mutex<DaemonState>>,
    sync_lock: Arc<Mutex<()>>,
    tx: broadcast::Sender<StoreSnapshot>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    cfg_dir: PathBuf,
}

impl DaemonHub {
    pub fn new(cfg_dir: PathBuf, dt_dir: PathBuf, sync_enabled: bool) -> Result<Self> {
        let store = LocalStore::load(&dt_dir)?;
        let state = Arc::new(Mutex::new(DaemonState {
            store,
            sync_engine: None,
            auth_fingerprint: None,
            sync_enabled,
            custom_transport: false,
            id_remap: HashMap::new(),
            in_flight_creates: HashSet::new(),
        }));
        let sync_lock = Arc::new(Mutex::new(()));
        let (tx, _rx) = broadcast::channel::<StoreSnapshot>(64);
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        Ok(Self {
            state,
            sync_lock,
            tx,
            shutdown_tx,
            cfg_dir,
        })
    }

    #[cfg(test)]
    pub fn new_with_transport(
        cfg_dir: PathBuf,
        dt_dir: PathBuf,
        transport: Arc<dyn NotionTransport>,
    ) -> Result<Self> {
        let store = LocalStore::load(&dt_dir)?;
        let state = Arc::new(Mutex::new(DaemonState {
            store,
            sync_engine: Some(Arc::new(SyncEngine::new(transport))),
            auth_fingerprint: None,
            sync_enabled: true,
            custom_transport: true,
            id_remap: HashMap::new(),
            in_flight_creates: HashSet::new(),
        }));
        let sync_lock = Arc::new(Mutex::new(()));
        let (tx, _rx) = broadcast::channel::<StoreSnapshot>(64);
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        Ok(Self {
            state,
            sync_lock,
            tx,
            shutdown_tx,
            cfg_dir,
        })
    }

    pub fn spawn_client<R, W>(&self, reader: R, writer: W) -> tokio::task::JoinHandle<Result<()>>
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
        W: tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let state = Arc::clone(&self.state);
        let sync_lock = Arc::clone(&self.sync_lock);
        let tx = self.tx.clone();
        let stx = self.shutdown_tx.clone();
        let cdir = self.cfg_dir.clone();
        tokio::spawn(async move {
            handle_connection(reader, writer, state, sync_lock, tx, stx, cdir).await
        })
    }
}

/// Keep the file descriptor open for the entire daemon lifetime. The OS releases
/// the lock after a crash; never unlink the lock file (another process may hold it).
pub(crate) fn try_daemon_lock(path: &Path) -> Result<Option<std::fs::File>> {
    use std::fs::{OpenOptions, TryLockError};
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path).with_context(|| format!("Opening daemon lock {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err).with_context(|| format!("Locking {}", path.display())),
    }
}

/// Offline TUI/project operations must not race a daemon's in-memory queue.
pub(crate) fn lock_offline_store(data_dir: &Path) -> Result<std::fs::File> {
    std::fs::create_dir_all(data_dir)?;
    try_daemon_lock(&data_dir.join("store.lock"))?
        .ok_or_else(|| anyhow!("YATD daemon owns the local store; connect to it instead of writing offline"))
}

pub async fn run_daemon(rt_dir: PathBuf, cfg_dir: PathBuf, dt_dir: PathBuf) -> Result<()> {
    run_daemon_with_sync(rt_dir, cfg_dir, dt_dir, true).await
}

pub async fn run_daemon_with_sync(
    rt_dir: PathBuf,
    cfg_dir: PathBuf,
    dt_dir: PathBuf,
    sync_enabled: bool,
) -> Result<()> {
    std::fs::create_dir_all(&rt_dir)?;
    let Some(_runtime_lock) = try_daemon_lock(&rt_dir.join("daemon.lock"))? else {
        return Ok(()); // another caller already started the daemon
    };
    // Also guard the data directory if callers use different runtime directory overrides.
    std::fs::create_dir_all(&dt_dir)?;
    let Some(_data_lock) = try_daemon_lock(&dt_dir.join("store.lock"))? else {
        anyhow::bail!("Another YATD daemon is using {}", dt_dir.display());
    };

    // Legacy versions did not acquire a lock. Do not unlink a live daemon's endpoint.
    #[cfg(unix)]
    if socket_path(&rt_dir).exists() {
        match tokio::net::UnixStream::connect(socket_path(&rt_dir)).await {
            Ok(_) => return Ok(()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound) => {},
            Err(e) => return Err(e).context("Checking existing daemon socket"),
        }
    }
    #[cfg(windows)]
    if let Ok(addr) = std::fs::read_to_string(addr_file_path(&rt_dir)) {
        if tokio::net::TcpStream::connect(addr.trim()).await.is_ok() { return Ok(()); }
    }
    let hub = DaemonHub::new(cfg_dir.clone(), dt_dir, sync_enabled)?;
    let initial_snapshot = {
        let guard = hub.state.lock().await;
        guard.store.snapshot.clone()
    };
    let mut shutdown_rx = hub.shutdown_tx.subscribe();

    // Bind IPC socket immediately so clients/panes never wait on keychain or network init.
    #[cfg(unix)]
    let listener = {
        use tokio::net::UnixListener;
        let sock = socket_path(&rt_dir);
        if sock.exists() {
            let _ = std::fs::remove_file(&sock);
        }
        UnixListener::bind(&sock)
            .with_context(|| format!("Binding daemon socket {}", sock.display()))?
    };

    #[cfg(windows)]
    let listener = {
        use tokio::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        std::fs::write(addr_file_path(&rt_dir), addr.to_string())?;
        listener
    };

    // Background Notion sync loop (single poller shared by all Herdr panes and CLI callers).
    if sync_enabled {
        let state = Arc::clone(&hub.state);
        let sync_lock = Arc::clone(&hub.sync_lock);
        let tx = hub.tx.clone();
        let cfg_dir = cfg_dir.clone();
        let mut srx = hub.shutdown_tx.subscribe();

        tokio::spawn(async move {
            perform_daemon_sync(&state, &sync_lock, &tx, &cfg_dir, false).await;

            let mut tick_idx: u64 = 0;
            loop {
                tick_idx = tick_idx.wrapping_add(1);
                let poll_secs = LocalConfig::load(&cfg_dir)
                    .unwrap_or_default()
                    .poll_seconds
                    .max(5);
                let jitter = (tick_idx % 5) as i64 - 2;
                let sleep_secs = (poll_secs as i64 + jitter).max(5) as u64;
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(sleep_secs)) => {
                        perform_daemon_sync(&state, &sync_lock, &tx, &cfg_dir, false).await;
                    }
                    _ = srx.changed() => {
                        if *srx.borrow() {
                            break;
                        }
                    }
                }
            }
        });
    }

    let _ = hub.tx.send(initial_snapshot);

    #[cfg(unix)]
    {
        loop {
            tokio::select! {
                res = listener.accept() => {
                    match res {
                        Ok((stream, _)) => {
                            let (r, w) = stream.into_split();
                            hub.spawn_client(r, w);
                        }
                        Err(_) => break,
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
        let _ = std::fs::remove_file(socket_path(&rt_dir));
    }

    #[cfg(windows)]
    {
        loop {
            tokio::select! {
                res = listener.accept() => {
                    match res {
                        Ok((stream, _)) => {
                            let (r, w) = stream.into_split();
                            hub.spawn_client(r, w);
                        }
                        Err(_) => break,
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
        let _ = std::fs::remove_file(addr_file_path(&rt_dir));
    }

    Ok(())
}

async fn perform_daemon_sync(
    state: &Arc<Mutex<DaemonState>>,
    sync_lock: &Arc<Mutex<()>>,
    tx: &broadcast::Sender<StoreSnapshot>,
    cfg_dir: &Path,
    force_full: bool,
) -> Option<String> {
    let _sync_guard = sync_lock.lock().await;

    let (engine, mut store_copy) = {
        let mut guard = state.lock().await;
        if !guard.sync_enabled {
            return None;
        }
        // Do not POST an operation that could not be persisted for crash recovery.
        if let Err(e) = guard.store.save() { return Some(e.to_string()); }
        let engine = ensure_sync_engine(&mut guard, cfg_dir);
        guard.mark_inflight_creates();
        let copy = guard.store.network_copy();
        (engine, copy)
    };

    let Some(engine) = engine else {
        let mut guard = state.lock().await;
        guard.in_flight_creates.clear();
        return Some("Notion credentials not configured.".to_string());
    };

    let mut report = FlushReport::default();
    let result = engine
        .sync_recording(&mut store_copy, force_full, &mut report)
        .await;
    let mut guard = state.lock().await;
    let err_msg = match result {
        Ok(()) => {
            guard.apply_flush_report(store_copy.snapshot, &report, true);
            let _ = guard.store.save();
            None
        }
        Err(e) => {
            let msg = e.to_string();
            if !report.flushed_op_ids.is_empty() {
                guard.apply_flush_report(store_copy.snapshot, &report, false);
            } else {
                guard.in_flight_creates.clear();
            }
            guard.store.snapshot.last_error = Some(msg.clone());
            let _ = guard.store.save();
            Some(msg)
        }
    };
    let _ = tx.send(guard.store.snapshot.clone());
    err_msg
}

async fn perform_daemon_flush(
    state: &Arc<Mutex<DaemonState>>,
    sync_lock: &Arc<Mutex<()>>,
    tx: &broadcast::Sender<StoreSnapshot>,
    cfg_dir: &Path,
) -> Option<String> {
    let _sync_guard = sync_lock.lock().await;

    loop {
        let (engine, mut store_copy) = {
            let mut guard = state.lock().await;
            if !guard.sync_enabled || guard.store.queue.is_empty() {
                return None;
            }
            if let Err(e) = guard.store.save() { return Some(e.to_string()); }
            let engine = ensure_sync_engine(&mut guard, cfg_dir);
            guard.mark_inflight_creates();
            let copy = guard.store.network_copy();
            (engine, copy)
        };

        let Some(engine) = engine else {
            let mut guard = state.lock().await;
            guard.in_flight_creates.clear();
            return Some("Notion credentials not configured.".to_string());
        };

        let mut report = FlushReport::default();
        let result = engine
            .flush_queue_recording(&mut store_copy, &mut report)
            .await;
        let mut guard = state.lock().await;
        let more_queued = match result {
            Ok(()) => {
                guard.apply_flush_report(store_copy.snapshot, &report, false);
                guard.store.snapshot.last_error = None;
                let _ = guard.store.save();
                !guard.store.queue.is_empty()
            }
            Err(e) => {
                let msg = e.to_string();
                if !report.flushed_op_ids.is_empty() {
                    guard.apply_flush_report(store_copy.snapshot, &report, false);
                } else {
                    guard.in_flight_creates.clear();
                }
                guard.store.snapshot.last_error = Some(msg.clone());
                let _ = guard.store.save();
                let _ = tx.send(guard.store.snapshot.clone());
                return Some(msg);
            }
        };
        let _ = tx.send(guard.store.snapshot.clone());
        if !more_queued {
            return None;
        }
    }
}

fn config_json_payload(cfg: &LocalConfig, snap: &StoreSnapshot) -> String {
    let auth_mode = match resolve_auth(cfg) {
        Some(ResolvedAuth::Token(_)) => "token",
        Some(ResolvedAuth::NtnCli(_)) => "ntn",
        None => "none",
    };
    serde_json::json!({
        "connection": cfg.connection,
        "authMode": auth_mode,
        "maskedToken": cfg.masked_token(),
        "pollSeconds": cfg.poll_seconds,
        "dayStartHour": cfg.day_start_hour,
        "machineName": cfg.machine_name,
        "resolvedMachine": resolve_machine_name(cfg),
        "agentSyncScope": resolve_agent_sync_scope(cfg),
        "configuredAgentSyncScope": cfg.agent_sync_scope,
        "rootPageId": cfg.root_page_id.as_ref().or(snap.root_page_id.as_ref()),
    })
    .to_string()
}

fn normalize_session_for_cfg(session: AgentSession, cfg: &LocalConfig) -> Option<AgentSession> {
    let default_machine = resolve_machine_name(cfg);
    let machine = session
        .machine
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or(default_machine);
    AgentSession::normalized(
        &session.agent,
        &session.session_id,
        machine.as_deref(),
        session.model.as_deref(),
    )
}

async fn handle_connection<R, W>(
    reader: R,
    mut writer: W,
    state: Arc<Mutex<DaemonState>>,
    sync_lock: Arc<Mutex<()>>,
    tx: broadcast::Sender<StoreSnapshot>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    cfg_dir: PathBuf,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let req: RpcRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                send_msg(&mut writer, &RpcMessage::Err { error: e.to_string() }).await?;
                continue;
            }
        };

        if matches!(req, RpcRequest::Subscribe) {
            let snap = {
                let guard = state.lock().await;
                guard.store.snapshot.clone()
            };
            send_msg(&mut writer, &RpcMessage::Event { snapshot: snap }).await?;
            let mut rx = tx.subscribe();
            while let Ok(snap) = rx.recv().await {
                if send_msg(&mut writer, &RpcMessage::Event { snapshot: snap })
                    .await
                    .is_err()
                {
                    break;
                }
            }
            return Ok(());
        }

        let resp = dispatch_request(req, &state, &sync_lock, &tx, &shutdown_tx, &cfg_dir).await;
        send_msg(&mut writer, &resp).await?;
    }
    Ok(())
}

async fn dispatch_request(
    req: RpcRequest,
    state: &Arc<Mutex<DaemonState>>,
    sync_lock: &Arc<Mutex<()>>,
    tx: &broadcast::Sender<StoreSnapshot>,
    shutdown_tx: &tokio::sync::watch::Sender<bool>,
    cfg_dir: &Path,
) -> RpcMessage {
    match req {
        RpcRequest::Ping => RpcMessage::Ok {
            snapshot: None,
            task: None,
            message: Some("pong".into()),
        },
        RpcRequest::Snapshot => {
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: None,
            }
        }
        RpcRequest::Sync { force_full } => {
            if let Some(err) = perform_daemon_sync(state, sync_lock, tx, cfg_dir, force_full).await
            {
                return RpcMessage::Err { error: err };
            }
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: None,
            }
        }
        RpcRequest::Flush => {
            if let Some(err) = perform_daemon_flush(state, sync_lock, tx, cfg_dir).await {
                return RpcMessage::Err { error: err };
            }
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: None,
            }
        }
        RpcRequest::QuickAdd {
            text,
            default_project_id,
        } => {
            let created = {
                let mut guard = state.lock().await;
                let day_start = guard.store.snapshot.settings.day_start_hour.unwrap_or(4);
                let today = Planner::new(day_start).today_date(Utc::now());
                let Some(mut draft) =
                    QuickAdd::parse(&text, today, &guard.store.snapshot.settings.projects)
                else {
                    return RpcMessage::Err {
                        error: "Task title cannot be empty".into(),
                    };
                };
                if draft.project_id.is_none() {
                    draft.project_id = default_project_id
                        .filter(|id| !id.is_empty())
                        .or_else(|| {
                            guard
                                .store
                                .snapshot
                                .settings
                                .projects
                                .iter()
                                .find(|p| p.kind == ProjectKind::Global)
                                .or_else(|| guard.store.snapshot.settings.projects.first())
                                .map(|p| p.data_source_id.clone())
                        });
                }
                let created = guard.store.enqueue_create(draft);
                let _ = tx.send(guard.store.snapshot.clone());
                created
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: Some(created),
                message: None,
            }
        }
        RpcRequest::CreateTask { task } => {
            let created = {
                let mut guard = state.lock().await;
                let created = guard.store.enqueue_create(task);
                let _ = tx.send(guard.store.snapshot.clone());
                created
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: Some(created),
                message: None,
            }
        }
        RpcRequest::UpdateTask { task_id, changes } => {
            let updated = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let inflight = guard.in_flight_creates.clone();
                let updated = guard
                    .store
                    .enqueue_update_with_inflight(&resolved_id, changes, &inflight);
                let _ = tx.send(guard.store.snapshot.clone());
                updated
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            match updated {
                Some(t) => RpcMessage::Ok {
                    snapshot: Some(guard.store.snapshot.clone()),
                    task: Some(t),
                    message: None,
                },
                None => RpcMessage::Err {
                    error: format!("Task not found: {task_id}"),
                },
            }
        }
        RpcRequest::CompleteTask { task_id } => {
            let now = Utc::now();
            let updated = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let target = guard.store.find_task_by_ref(&resolved_id);
                let Some(task) = target else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let changes = task.complete_changes(now);
                let inflight = guard.in_flight_creates.clone();
                let updated = guard
                    .store
                    .enqueue_update_with_inflight(&task.id, changes, &inflight);
                let day_start = guard.store.snapshot.settings.day_start_hour.unwrap_or(4);
                let planner = Planner::new(day_start);
                if let Some(next) = planner.next_instance(&task, now) {
                    let existing: Vec<TodoTask> = guard
                        .store
                        .snapshot
                        .open
                        .iter()
                        .filter(|t| t.title == next.title)
                        .cloned()
                        .collect();
                    if !planner.already_scheduled(&next, &existing) {
                        guard.store.enqueue_create(next);
                    }
                }
                let _ = tx.send(guard.store.snapshot.clone());
                updated
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::ReopenTask { task_id } => {
            let updated = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let changes = task.reopen_changes();
                let inflight = guard.in_flight_creates.clone();
                let updated = guard
                    .store
                    .enqueue_update_with_inflight(&task.id, changes, &inflight);
                let _ = tx.send(guard.store.snapshot.clone());
                updated
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::StartTask { task_id, session } => {
            let now = Utc::now();
            let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            let normalized_session = session.and_then(|s| normalize_session_for_cfg(s, &cfg));
            let updated = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let mut changes = task.start_changes(now);
                if let Some(sess) = normalized_session {
                    let mut merged = task.clone();
                    if merged.upsert_agent_session(sess) {
                        changes.push(TaskChange::AgentSessions(merged.agent_sessions));
                    }
                }
                let updated = if changes.is_empty() {
                    Some(task)
                } else {
                    let inflight = guard.in_flight_creates.clone();
                    guard
                        .store
                        .enqueue_update_with_inflight(&task.id, changes, &inflight)
                };
                let _ = tx.send(guard.store.snapshot.clone());
                updated
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::SliceTask {
            parent_id,
            title,
            status,
            notes,
            session,
        } => {
            let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            let normalized_session = session.and_then(|s| normalize_session_for_cfg(s, &cfg));
            let created = {
                let mut guard = state.lock().await;
                let resolved_pid = guard.resolve_id(&parent_id);
                let Some(parent) = guard.store.find_task_by_ref(&resolved_pid) else {
                    return RpcMessage::Err {
                        error: format!("Parent task not found: {parent_id}"),
                    };
                };
                let day_start = guard.store.snapshot.settings.day_start_hour.unwrap_or(4);
                let today = Planner::new(day_start).today_date(Utc::now());
                let mut draft = QuickAdd::parse(&title, today, &guard.store.snapshot.settings.projects)
                    .unwrap_or_else(|| SyncEngine::build_slice_draft(&parent, title.trim(), today));
                if draft.project_id.is_none() {
                    draft.project_id = parent.project_id.clone();
                }
                if draft.priority.is_none() {
                    draft.priority = parent.priority;
                }
                draft.parent_id = Some(parent.id.clone());
                if let Some(st) = status {
                    draft.status = st;
                    draft.done = st == TaskStatus::Done;
                }
                if let Some(note_text) = notes.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    draft.notes = Some(note_text.to_string());
                }
                if let Some(sess) = normalized_session {
                    draft.upsert_agent_session(sess);
                }
                let created = guard.store.enqueue_create(draft);
                let _ = tx.send(guard.store.snapshot.clone());
                created
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: Some(created),
                message: None,
            }
        }
        RpcRequest::AttachAgent { task_id, session } => {
            let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            let Some(normalized) = normalize_session_for_cfg(session, &cfg) else {
                return RpcMessage::Err {
                    error: "Both agent and sessionId are required".into(),
                };
            };
            let (updated, enqueued) = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(mut task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                if task.upsert_agent_session(normalized) {
                    let changes = vec![TaskChange::AgentSessions(task.agent_sessions.clone())];
                    let inflight = guard.in_flight_creates.clone();
                    let next = guard
                        .store
                        .enqueue_update_with_inflight(&task.id, changes, &inflight);
                    let _ = tx.send(guard.store.snapshot.clone());
                    (next, true)
                } else {
                    (Some(task), false)
                }
            };
            if enqueued {
                trigger_background_flush(state, sync_lock, tx, cfg_dir);
            }
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::DetachAgent {
            task_id,
            session_id,
            agent,
        } => {
            let has_sid = session_id.as_deref().is_some_and(|s| !s.trim().is_empty());
            let has_ag = agent.as_deref().is_some_and(|s| !s.trim().is_empty());
            if !has_sid && !has_ag {
                return RpcMessage::Err {
                    error: "Specify sessionId and/or agent to detach".into(),
                };
            }
            let (updated, enqueued) = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(mut task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                if task.remove_agent_sessions(session_id.as_deref(), agent.as_deref()) {
                    let changes = vec![TaskChange::AgentSessions(task.agent_sessions.clone())];
                    let inflight = guard.in_flight_creates.clone();
                    let next = guard
                        .store
                        .enqueue_update_with_inflight(&task.id, changes, &inflight);
                    let _ = tx.send(guard.store.snapshot.clone());
                    (next, true)
                } else {
                    (Some(task), false)
                }
            };
            if enqueued {
                trigger_background_flush(state, sync_lock, tx, cfg_dir);
            }
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::CarryOver { task_id } => {
            let updated = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let day_start = guard.store.snapshot.settings.day_start_hour.unwrap_or(4);
                let today = Planner::new(day_start).today_date(Utc::now());
                let changes = vec![
                    TaskChange::Date(Some(TaskDate::all_day_local(today))),
                    TaskChange::Status(if task.started_at.is_some() {
                        TaskStatus::Started
                    } else {
                        TaskStatus::Ready
                    }),
                ];
                let inflight = guard.in_flight_creates.clone();
                let updated = guard
                    .store
                    .enqueue_update_with_inflight(&task.id, changes, &inflight);
                let _ = tx.send(guard.store.snapshot.clone());
                updated
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: updated,
                message: None,
            }
        }
        RpcRequest::TrashTask { task_id } => {
            let removed = {
                let mut guard = state.lock().await;
                let resolved_id = guard.resolve_id(&task_id);
                let Some(task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let inflight = guard.in_flight_creates.clone();
                let removed = guard
                    .store
                    .enqueue_trash_with_inflight(&task.id, &inflight);
                let _ = tx.send(guard.store.snapshot.clone());
                removed
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: removed,
                message: None,
            }
        }
        RpcRequest::MoveTask {
            task_id,
            target_project_id,
        } => {
            let moved = {
                let mut guard = state.lock().await;
                if !guard
                    .store
                    .snapshot
                    .settings
                    .projects
                    .iter()
                    .any(|p| p.data_source_id == target_project_id)
                {
                    return RpcMessage::Err {
                        error: format!("Target project not found: {target_project_id}"),
                    };
                }
                let resolved_id = guard.resolve_id(&task_id);
                let Some(task) = guard.store.find_task_by_ref(&resolved_id) else {
                    return RpcMessage::Err {
                        error: format!("Task not found: {task_id}"),
                    };
                };
                let inflight = guard.in_flight_creates.clone();
                let moved = guard.store.enqueue_move_task_with_inflight(
                    &task.id,
                    &target_project_id,
                    &inflight,
                );
                let _ = tx.send(guard.store.snapshot.clone());
                moved
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: moved,
                message: None,
            }
        }
        RpcRequest::RestoreTask { mut task } => {
            let restored = {
                let mut guard = state.lock().await;
                task.id = guard.resolve_id(&task.id);
                if let Some(pid) = task.parent_id.as_ref() {
                    let resolved_pid = guard.resolve_id(pid);
                    task.parent_id = Some(resolved_pid);
                }
                let inflight = guard.in_flight_creates.clone();
                let restored = guard.store.enqueue_restore_with_inflight(task, &inflight);
                let _ = tx.send(guard.store.snapshot.clone());
                restored
            };
            trigger_background_flush(state, sync_lock, tx, cfg_dir);
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: Some(restored),
                message: None,
            }
        }
        RpcRequest::AuthStatus => {
            let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            let status = match resolve_auth(&cfg) {
                Some(ResolvedAuth::Token(_)) => "token",
                Some(ResolvedAuth::NtnCli(_)) => "ntn",
                None => "none",
            };
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: Some(status.into()),
            }
        }
        RpcRequest::SetToken { token } => {
            let trimmed = token.trim().to_string();
            if trimmed.is_empty() {
                return RpcMessage::Err {
                    error: "Integration token cannot be empty".into(),
                };
            }
            let mut cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            cfg.connection = ConnectionMode::Token;
            cfg.token = Some(trimmed);
            if let Err(e) = cfg.save(cfg_dir) {
                return RpcMessage::Err {
                    error: format!("Failed saving config: {e}"),
                };
            }
            {
                let mut guard = state.lock().await;
                guard.auth_fingerprint = None;
                guard.sync_engine = None;
            }
            if let Some(err) = perform_daemon_sync(state, sync_lock, tx, cfg_dir, false).await {
                return RpcMessage::Err { error: err };
            }
            let guard = state.lock().await;
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: Some("token".into()),
            }
        }
        RpcRequest::InitLists => {
            let _sync_guard = sync_lock.lock().await;
            let (engine, mut copy) = {
                let mut guard = state.lock().await;
                let engine = ensure_sync_engine(&mut guard, cfg_dir);
                guard.mark_inflight_creates();
                let copy = guard.store.network_copy();
                (engine, copy)
            };
            let Some(engine) = engine else {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: "Notion credentials not configured.".into(),
                };
            };
            if let Err(e) = engine.ensure_initialized(&mut copy).await {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            if let Err(e) = engine.ensure_default_lists(&mut copy).await {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let mut report = FlushReport::default();
            if let Err(e) = engine.sync_recording(&mut copy, false, &mut report).await {
                let mut guard = state.lock().await;
                if !report.flushed_op_ids.is_empty() {
                    guard.apply_flush_report(copy.snapshot, &report, false);
                } else {
                    guard.in_flight_creates.clear();
                }
                let _ = guard.store.save();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let mut guard = state.lock().await;
            guard.apply_flush_report(copy.snapshot, &report, true);
            let _ = guard.store.save();
            let snap = guard.store.snapshot.clone();
            let _ = tx.send(snap.clone());
            RpcMessage::Ok {
                snapshot: Some(snap),
                task: None,
                message: None,
            }
        }
        RpcRequest::CreateProject { name, kind } => {
            let trimmed = name.trim().to_string();
            if trimmed.is_empty() {
                return RpcMessage::Err {
                    error: "Project name cannot be empty".into(),
                };
            }
            let _sync_guard = sync_lock.lock().await;
            let (engine, mut copy) = {
                let mut guard = state.lock().await;
                let engine = ensure_sync_engine(&mut guard, cfg_dir);
                guard.mark_inflight_creates();
                let copy = guard.store.network_copy();
                (engine, copy)
            };
            let Some(engine) = engine else {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: "Notion credentials not configured.".into(),
                };
            };
            if let Err(e) = engine.ensure_initialized(&mut copy).await {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let root = match engine.resolve_root_page_id(&mut copy).await {
                Ok(id) => id,
                Err(e) => {
                    let mut guard = state.lock().await;
                    guard.in_flight_creates.clear();
                    return RpcMessage::Err {
                        error: e.to_string(),
                    };
                }
            };
            let proj = match NotionSource::create_project(
                &trimmed,
                kind.unwrap_or(ProjectKind::Project),
                &root,
                engine.transport.as_ref(),
            )
            .await
            {
                Ok(p) => p,
                Err(e) => {
                    let mut guard = state.lock().await;
                    guard.in_flight_creates.clear();
                    return RpcMessage::Err {
                        error: e.to_string(),
                    };
                }
            };
            copy.snapshot.settings.projects.push(proj);
            copy.snapshot.settings.updated_at = Some(Utc::now());
            let mut report = FlushReport::default();
            if let Err(e) = engine.sync_recording(&mut copy, false, &mut report).await {
                let mut guard = state.lock().await;
                if !report.flushed_op_ids.is_empty() {
                    guard.apply_flush_report(copy.snapshot, &report, false);
                } else {
                    guard.in_flight_creates.clear();
                }
                let _ = guard.store.save();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let mut guard = state.lock().await;
            guard.apply_flush_report(copy.snapshot, &report, true);
            let _ = guard.store.save();
            let snap = guard.store.snapshot.clone();
            let _ = tx.send(snap.clone());
            RpcMessage::Ok {
                snapshot: Some(snap),
                task: None,
                message: None,
            }
        }
        RpcRequest::BindRepo {
            project,
            remote,
            repo_name,
        } => {
            let _sync_guard = sync_lock.lock().await;
            let (engine, mut copy) = {
                let mut guard = state.lock().await;
                let engine = ensure_sync_engine(&mut guard, cfg_dir);
                guard.mark_inflight_creates();
                let copy = guard.store.network_copy();
                (engine, copy)
            };
            let Some(engine) = engine else {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: "Notion credentials not configured.".into(),
                };
            };
            if let Err(e) = engine.ensure_initialized(&mut copy).await {
                let mut guard = state.lock().await;
                guard.in_flight_creates.clear();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let target_name = project.unwrap_or(repo_name);
            let bound_name = if let Some(existing) = copy
                .snapshot
                .settings
                .projects
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(&target_name) || p.data_source_id == target_name)
            {
                if !existing.git_remotes.contains(&remote) {
                    existing.git_remotes.push(remote);
                }
                existing.name.clone()
            } else {
                let root = match engine.resolve_root_page_id(&mut copy).await {
                    Ok(id) => id,
                    Err(e) => {
                        let mut guard = state.lock().await;
                        guard.in_flight_creates.clear();
                        return RpcMessage::Err {
                            error: e.to_string(),
                        };
                    }
                };
                let mut proj = match NotionSource::create_project(
                    &target_name,
                    ProjectKind::Project,
                    &root,
                    engine.transport.as_ref(),
                )
                .await
                {
                    Ok(p) => p,
                    Err(e) => {
                        let mut guard = state.lock().await;
                        guard.in_flight_creates.clear();
                        return RpcMessage::Err {
                            error: e.to_string(),
                        };
                    }
                };
                proj.git_remotes.push(remote);
                let name = proj.name.clone();
                copy.snapshot.settings.projects.push(proj);
                name
            };
            copy.snapshot.settings.updated_at = Some(Utc::now());
            let mut report = FlushReport::default();
            if let Err(e) = engine.sync_recording(&mut copy, false, &mut report).await {
                let mut guard = state.lock().await;
                if !report.flushed_op_ids.is_empty() {
                    guard.apply_flush_report(copy.snapshot, &report, false);
                } else {
                    guard.in_flight_creates.clear();
                }
                let _ = guard.store.save();
                return RpcMessage::Err {
                    error: e.to_string(),
                };
            }
            let mut guard = state.lock().await;
            guard.apply_flush_report(copy.snapshot, &report, true);
            let _ = guard.store.save();
            let snap = guard.store.snapshot.clone();
            let _ = tx.send(snap.clone());
            RpcMessage::Ok {
                snapshot: Some(snap),
                task: None,
                message: Some(bound_name),
            }
        }
        RpcRequest::GetConfig => {
            let cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            let guard = state.lock().await;
            let payload = config_json_payload(&cfg, &guard.store.snapshot);
            RpcMessage::Ok {
                snapshot: Some(guard.store.snapshot.clone()),
                task: None,
                message: Some(payload),
            }
        }
        RpcRequest::SetConfig {
            poll_seconds,
            day_start_hour,
            machine_name,
            agent_sync_scope,
        } => {
            if let Some(dsh) = day_start_hour {
                if !(0..=23).contains(&dsh) {
                    return RpcMessage::Err {
                        error: format!("day_start_hour must be between 0 and 23 (got {dsh})"),
                    };
                }
            }
            let mut cfg = LocalConfig::load(cfg_dir).unwrap_or_default();
            if let Some(ps) = poll_seconds {
                cfg.poll_seconds = ps.max(5);
            }
            if let Some(dsh) = day_start_hour {
                cfg.day_start_hour = dsh;
            }
            if let Some(ref m) = machine_name {
                let trimmed = m.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                    cfg.machine_name = None;
                } else {
                    cfg.machine_name = Some(trimmed.to_string());
                }
            }
            if let Some(scope) = agent_sync_scope {
                cfg.agent_sync_scope = scope;
            }
            if let Err(e) = cfg.save(cfg_dir) {
                return RpcMessage::Err {
                    error: format!("Failed saving config: {e}"),
                };
            }
            let mut guard = state.lock().await;
            if let Some(dsh) = day_start_hour {
                guard.store.snapshot.settings.day_start_hour = Some(dsh);
                guard.store.snapshot.settings.updated_at = Some(Utc::now());
                let _ = guard.store.save();
            }
            let snap = guard.store.snapshot.clone();
            let _ = tx.send(snap.clone());
            let payload = config_json_payload(&cfg, &snap);
            RpcMessage::Ok {
                snapshot: Some(snap),
                task: None,
                message: Some(payload),
            }
        }
        RpcRequest::Shutdown => {
            let _ = shutdown_tx.send(true);
            RpcMessage::Ok {
                snapshot: None,
                task: None,
                message: Some("shutting down".into()),
            }
        }
        RpcRequest::Subscribe => RpcMessage::Err {
            error: "Subscribe already handled".into(),
        },
    }
}

fn trigger_background_flush(
    state: &Arc<Mutex<DaemonState>>,
    sync_lock: &Arc<Mutex<()>>,
    tx: &broadcast::Sender<StoreSnapshot>,
    cfg_dir: &Path,
) {
    let state = Arc::clone(state);
    let sync_lock = Arc::clone(sync_lock);
    let tx = tx.clone();
    let cfg_dir = cfg_dir.to_path_buf();
    tokio::spawn(async move {
        let _ = perform_daemon_flush(&state, &sync_lock, &tx, &cfg_dir).await;
    });
}

async fn send_msg<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, msg: &RpcMessage) -> Result<()> {
    let mut json = serde_json::to_string(msg)?;
    json.push('\n');
    writer.write_all(json.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

pub fn is_permission_denied(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| io_err.kind() == std::io::ErrorKind::PermissionDenied)
    })
}

pub struct DaemonClient {
    rt_dir: PathBuf,
}

impl DaemonClient {
    pub fn default_dir() -> Self {
        Self {
            rt_dir: runtime_dir(),
        }
    }

    pub fn endpoint_display(&self) -> PathBuf {
        #[cfg(unix)]
        {
            socket_path(&self.rt_dir)
        }
        #[cfg(windows)]
        {
            addr_file_path(&self.rt_dir)
        }
    }

    pub async fn request(&self, req: &RpcRequest) -> Result<RpcMessage> {
        #[cfg(unix)]
        {
            use tokio::net::UnixStream;
            let sock = socket_path(&self.rt_dir);
            let stream = UnixStream::connect(&sock)
                .await
                .with_context(|| format!("Connecting to {}", sock.display()))?;
            let (r, mut w) = stream.into_split();
            let mut line = serde_json::to_string(req)?;
            line.push('\n');
            w.write_all(line.as_bytes()).await?;
            w.flush().await?;
            let mut lines = BufReader::new(r).lines();
            let resp_line = lines
                .next_line()
                .await?
                .ok_or_else(|| anyhow!("Daemon closed connection"))?;
            Ok(serde_json::from_str(&resp_line)?)
        }

        #[cfg(windows)]
        {
            use tokio::net::TcpStream;
            let addr = std::fs::read_to_string(addr_file_path(&self.rt_dir))?;
            let stream = TcpStream::connect(addr.trim()).await?;
            let (r, mut w) = stream.into_split();
            let mut line = serde_json::to_string(req)?;
            line.push('\n');
            w.write_all(line.as_bytes()).await?;
            w.flush().await?;
            let mut lines = BufReader::new(r).lines();
            let resp_line = lines
                .next_line()
                .await?
                .ok_or_else(|| anyhow!("Daemon closed connection"))?;
            Ok(serde_json::from_str(&resp_line)?)
        }
    }

    pub async fn subscribe(&self) -> Result<tokio::sync::mpsc::UnboundedReceiver<StoreSnapshot>> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

        #[cfg(unix)]
        {
            use tokio::net::UnixStream;
            let sock = socket_path(&self.rt_dir);
            let stream = UnixStream::connect(&sock)
                .await
                .with_context(|| format!("Subscribing to {}", sock.display()))?;
            let (r, mut w) = stream.into_split();
            let mut line = serde_json::to_string(&RpcRequest::Subscribe)?;
            line.push('\n');
            w.write_all(line.as_bytes()).await?;
            w.flush().await?;

            tokio::spawn(async move {
                let _keep_writer = w;
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if let Ok(RpcMessage::Event { snapshot }) = serde_json::from_str(&l) {
                        if tx.send(snapshot).is_err() {
                            break;
                        }
                    }
                }
            });
        }

        #[cfg(windows)]
        {
            use tokio::net::TcpStream;
            let addr = std::fs::read_to_string(addr_file_path(&self.rt_dir))?;
            let stream = TcpStream::connect(addr.trim()).await?;
            let (r, mut w) = stream.into_split();
            let mut line = serde_json::to_string(&RpcRequest::Subscribe)?;
            line.push('\n');
            w.write_all(line.as_bytes()).await?;
            w.flush().await?;

            tokio::spawn(async move {
                let _keep_writer = w;
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if let Ok(RpcMessage::Event { snapshot }) = serde_json::from_str(&l) {
                        if tx.send(snapshot).is_err() {
                            break;
                        }
                    }
                }
            });
        }

        Ok(rx)
    }

    /// Ensures the local daemon is running (spawning `yatd daemon` detached if needed).
    pub async fn ensure_running(&self) -> Result<()> {
        match self.request(&RpcRequest::Ping).await {
            Ok(_) => return Ok(()),
            Err(err) if is_permission_denied(&err) => {
                return Err(anyhow!(
                    "Permission denied connecting to yatd daemon at {} (if running inside a sandboxed agent, run yatd outside the sandbox)",
                    self.endpoint_display().display()
                ));
            }
            Err(_) => {}
        }
        let exe = std::env::current_exe().context("Locating current yatd binary")?;
        Command::new(exe)
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Spawning yatd daemon")?;

        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if self.request(&RpcRequest::Ping).await.is_ok() {
                return Ok(());
            }
        }
        Err(anyhow!("Timed out waiting for yatd daemon to start"))
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn only_one_daemon_can_hold_lock_and_lock_recovers_on_exit() {
        let dir = std::env::temp_dir().join(format!("yatd-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("daemon.lock");
        let first = try_daemon_lock(&path).unwrap().unwrap();
        assert!(try_daemon_lock(&path).unwrap().is_none());
        drop(first);
        let second = try_daemon_lock(&path).unwrap().unwrap();
        drop(second);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
