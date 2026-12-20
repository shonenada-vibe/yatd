use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::coding::NotionError;
use crate::models::{
    Project, ProjectKind, Schema, SharedSettings, TaskChange, TaskDate, TaskStatus, TodoTask,
};
use crate::notion::{NotionSettingsDocument, NotionSource, NotionTransport};
use crate::planner::Planner;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoreSnapshot {
    pub settings: SharedSettings,
    pub open: Vec<TodoTask>,
    pub done_today: Vec<TodoTask>,
    pub last_sync: Option<DateTime<Utc>>,
    pub last_full_reconcile: Option<DateTime<Utc>>,
    #[serde(default)]
    pub sync_cursors: HashMap<String, DateTime<Utc>>,
    #[serde(default)]
    pub schema_versions: HashMap<String, u32>,
    #[serde(default)]
    pub root_page_id: Option<String>,
    #[serde(default)]
    pub settings_block_id: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub pending_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum QueuedMutation {
    Create {
        op_id: String,
        local_id: String,
        project_id: String,
        task: TodoTask,
    },
    Update {
        op_id: String,
        task_id: String,
        project_id: String,
        changes: Vec<TaskChange>,
    },
    Trash {
        op_id: String,
        task_id: String,
        project_id: String,
    },
    Restore {
        op_id: String,
        task_id: String,
        project_id: String,
        task: TodoTask,
    },
}

impl QueuedMutation {
    pub fn op_id(&self) -> &str {
        match self {
            QueuedMutation::Create { op_id, .. }
            | QueuedMutation::Update { op_id, .. }
            | QueuedMutation::Trash { op_id, .. }
            | QueuedMutation::Restore { op_id, .. } => op_id,
        }
    }

    pub fn remap_local_id(&mut self, id_remap: &HashMap<String, String>) {
        match self {
            QueuedMutation::Create { task, .. } => {
                if let Some(pid) = task.parent_id.as_ref() {
                    if let Some(real_pid) = id_remap.get(pid) {
                        task.parent_id = Some(real_pid.clone());
                    }
                }
            }
            QueuedMutation::Update { task_id, .. } | QueuedMutation::Trash { task_id, .. } => {
                if let Some(real_id) = id_remap.get(task_id) {
                    *task_id = real_id.clone();
                }
            }
            QueuedMutation::Restore { task_id, task, .. } => {
                if let Some(real_id) = id_remap.get(task_id) {
                    *task_id = real_id.clone();
                    task.id = real_id.clone();
                }
                if let Some(pid) = task.parent_id.as_ref() {
                    if let Some(real_pid) = id_remap.get(pid) {
                        task.parent_id = Some(real_pid.clone());
                    }
                }
            }
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct FlushReport {
    pub flushed_op_ids: HashSet<String>,
    pub id_remap: HashMap<String, String>,
}

pub struct LocalStore {
    pub data_dir: PathBuf,
    pub snapshot: StoreSnapshot,
    pub queue: Vec<QueuedMutation>,
    persist: bool,
}

fn permission_denied_dir_error(data_dir: &Path) -> anyhow::Error {
    anyhow::anyhow!(
        "Permission denied accessing YATD data directory {} (if running inside a sandboxed agent, run yatd outside the sandbox)",
        data_dir.display()
    )
}

fn ensure_data_dir(data_dir: &Path) -> Result<()> {
    match fs::metadata(data_dir) {
        Ok(meta) => {
            if meta.is_dir() {
                Ok(())
            } else {
                anyhow::bail!("{} exists and is not a directory", data_dir.display());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match fs::create_dir_all(data_dir) {
            Ok(()) => Ok(()),
            Err(create_err)
                if matches!(
                    create_err.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
                ) =>
            {
                Err(permission_denied_dir_error(data_dir))
            }
            Err(create_err) => Err(create_err).with_context(|| {
                format!("Creating YATD data directory {}", data_dir.display())
            }),
        },
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(permission_denied_dir_error(data_dir))
        }
        Err(e) => Err(e).with_context(|| {
            format!("Accessing YATD data directory {}", data_dir.display())
        }),
    }
}

impl LocalStore {
    pub fn load(data_dir: &Path) -> Result<Self> {
        ensure_data_dir(data_dir)?;
        Self::read_from_dir(data_dir)
    }

    pub fn load_readonly(data_dir: &Path) -> Result<Self> {
        match fs::metadata(data_dir) {
            Ok(meta) => {
                if !meta.is_dir() {
                    anyhow::bail!("{} exists and is not a directory", data_dir.display());
                }
                let mut store = Self::read_from_dir(data_dir)?;
                store.persist = false;
                Ok(store)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self {
                data_dir: data_dir.to_path_buf(),
                snapshot: StoreSnapshot::default(),
                queue: Vec::new(),
                persist: false,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Err(permission_denied_dir_error(data_dir))
            }
            Err(e) => Err(e).with_context(|| {
                format!("Accessing YATD data directory {}", data_dir.display())
            }),
        }
    }

    fn read_from_dir(data_dir: &Path) -> Result<Self> {
        let cache_path = data_dir.join("cache.json");
        let queue_path = data_dir.join("queue.json");

        let snapshot: StoreSnapshot = if cache_path.exists() {
            let raw = fs::read_to_string(&cache_path)
                .with_context(|| format!("Reading {}", cache_path.display()))?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            StoreSnapshot::default()
        };

        let mut queue: Vec<QueuedMutation> = if queue_path.exists() {
            let raw = fs::read_to_string(&queue_path)
                .with_context(|| format!("Reading {}", queue_path.display()))?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut store = Self {
            data_dir: data_dir.to_path_buf(),
            snapshot,
            queue: Vec::new(),
            persist: true,
        };
        store.queue = queue.drain(..).collect();
        store.snapshot.pending_count = store.queue.len();
        Ok(store)
    }

    /// Read-only view of a snapshot, with no disk writes.
    pub fn from_snapshot(snapshot: StoreSnapshot) -> Self {
        Self {
            data_dir: PathBuf::new(),
            snapshot,
            queue: Vec::new(),
            persist: false,
        }
    }

    /// The live daemon is the sole writer. Network work must not overwrite the
    /// queue on disk with a stale copy while another RPC queues a mutation.
    pub fn network_copy(&self) -> Self {
        Self {
            data_dir: self.data_dir.clone(),
            snapshot: self.snapshot.clone(),
            queue: self.queue.clone(),
            persist: false,
        }
    }

    pub fn save(&self) -> Result<()> {
        if !self.persist {
            return Ok(());
        }
        fs::create_dir_all(&self.data_dir)?;
        let mut snap = self.snapshot.clone();
        snap.pending_count = self.queue.len();
        write_atomic(&self.data_dir.join("cache.json"), &serde_json::to_vec_pretty(&snap)?)?;
        write_atomic(&self.data_dir.join("queue.json"), &serde_json::to_vec_pretty(&self.queue)?)?;
        Ok(())
    }

    /// Returns snapshot tasks with any still-queued local updates overlaid so the UI never flickers.
    pub fn effective_tasks(&self) -> (Vec<TodoTask>, Vec<TodoTask>) {
        let mut open = self.snapshot.open.clone();
        let mut done = self.snapshot.done_today.clone();
        for item in &self.queue {
            if let QueuedMutation::Update {
                task_id, changes, ..
            } = item
            {
                let mut combined: Vec<TodoTask> = open.drain(..).chain(done.drain(..)).collect();
                for t in &mut combined {
                    if t.id == *task_id {
                        *t = t.applying(changes);
                    }
                }
                for t in combined {
                    if t.done {
                        done.push(t);
                    } else {
                        open.push(t);
                    }
                }
            }
        }
        (open, done)
    }

    pub fn enqueue_create(&mut self, mut task: TodoTask) -> TodoTask {
        let local_id = format!("local-{}", Uuid::new_v4());
        let project_id = task
            .project_id
            .clone()
            .or_else(|| self.snapshot.settings.projects.first().map(|p| p.data_source_id.clone()))
            .unwrap_or_default();
        task.project_id = Some(project_id.clone());
        task.title = task.title.trim().to_string();
        if let Some(existing) = self.snapshot.open.iter()
            .filter(|t| t.matches_open_draft(&task))
            .min_by_key(|t| (t.created_time, t.id.clone())) {
            let existing = existing.clone();
            if !task.agent_sessions.is_empty() {
                let mut merged = existing.clone();
                let mut changed = false;
                for s in task.agent_sessions {
                    if merged.upsert_agent_session(s) {
                        changed = true;
                    }
                }
                if changed {
                    if let Some(updated) = self.enqueue_update(
                        &existing.id,
                        vec![TaskChange::AgentSessions(merged.agent_sessions)],
                    ) {
                        return updated;
                    }
                }
            }
            return existing;
        }
        task.id = local_id.clone();
        task.created_time = Utc::now();

        self.snapshot.open.push(task.clone());
        self.queue.push(QueuedMutation::Create {
            op_id: Uuid::new_v4().to_string(),
            local_id,
            project_id,
            task: task.clone(),
        });
        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        task
    }

    pub fn enqueue_update(&mut self, task_id: &str, changes: Vec<TaskChange>) -> Option<TodoTask> {
        self.enqueue_update_with_inflight(task_id, changes, &HashSet::new())
    }

    /// Returns all unfinished descendant tasks of `root_id` in BFS order, guarding against cycles.
    pub fn open_descendants(&self, root_id: &str) -> Vec<TodoTask> {
        let all_tasks: Vec<TodoTask> = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .cloned()
            .collect();

        let mut children_by_parent: HashMap<String, Vec<TodoTask>> = HashMap::new();
        for t in &all_tasks {
            if let Some(ref pid) = t.parent_id {
                if pid != &t.id {
                    children_by_parent
                        .entry(pid.clone())
                        .or_default()
                        .push(t.clone());
                }
            }
        }

        let mut descendants = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        visited.insert(root_id.to_string());
        queue.push_back(root_id.to_string());

        while let Some(parent_id) = queue.pop_front() {
            if let Some(children) = children_by_parent.get(&parent_id) {
                for child in children {
                    if visited.insert(child.id.clone()) {
                        queue.push_back(child.id.clone());
                        if !child.done || child.status != TaskStatus::Done {
                            descendants.push(child.clone());
                        }
                    }
                }
            }
        }

        descendants
    }

    fn enqueue_single_update_with_inflight(
        &mut self,
        task_id: &str,
        changes: Vec<TaskChange>,
        in_flight_creates: &HashSet<String>,
        persist: bool,
    ) -> Option<(TodoTask, TodoTask)> {
        if changes.is_empty() {
            return None;
        }
        let current = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .find(|t| t.id == task_id)?
            .clone();

        let updated = current.applying(&changes);
        let project_id = updated.project_id.clone().unwrap_or_default();

        self.snapshot.open.retain(|t| t.id != task_id);
        self.snapshot.done_today.retain(|t| t.id != task_id);
        if updated.done {
            self.snapshot.done_today.push(updated.clone());
        } else {
            self.snapshot.open.push(updated.clone());
        }

        let mut merged_in_place = false;
        if task_id.starts_with("local-") && !in_flight_creates.contains(task_id) {
            // Update draft in place inside queued Create mutation if not yet sent to Notion.
            for q in &mut self.queue {
                if let QueuedMutation::Create { local_id, task, .. } = q {
                    if local_id == task_id {
                        *task = updated.clone();
                        merged_in_place = true;
                    }
                }
            }
        }
        if !merged_in_place {
            self.queue.push(QueuedMutation::Update {
                op_id: Uuid::new_v4().to_string(),
                task_id: task_id.to_string(),
                project_id,
                changes,
            });
        }
        self.snapshot.pending_count = self.queue.len();
        if persist {
            let _ = self.save();
        }
        Some((current, updated))
    }

    fn maybe_schedule_next_instance(&mut self, task: &TodoTask, now: DateTime<Utc>) {
        let day_start = self.snapshot.settings.day_start_hour.unwrap_or(4);
        let planner = Planner::new(day_start);
        if let Some(next) = planner.next_instance(task, now) {
            let existing: Vec<TodoTask> = self
                .snapshot
                .open
                .iter()
                .filter(|t| t.title == next.title)
                .cloned()
                .collect();
            if !planner.already_scheduled(&next, &existing) {
                self.enqueue_create(next);
            }
        }
    }

    /// Marks all unfinished descendants of `parent_id` as Done.
    pub fn complete_open_descendants_with_inflight(
        &mut self,
        parent_id: &str,
        now: DateTime<Utc>,
        in_flight_creates: &HashSet<String>,
    ) -> Vec<TodoTask> {
        let descendants = self.open_descendants(parent_id);
        if descendants.is_empty() {
            return Vec::new();
        }
        let mut completed = Vec::with_capacity(descendants.len());
        for desc in descendants {
            let changes = desc.complete_changes(now);
            if let Some((_, updated)) =
                self.enqueue_single_update_with_inflight(&desc.id, changes, in_flight_creates, false)
            {
                self.maybe_schedule_next_instance(&desc, now);
                completed.push(updated);
            }
        }
        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        completed
    }

    pub fn enqueue_complete_task(&mut self, task_id: &str, now: DateTime<Utc>) -> Option<TodoTask> {
        self.enqueue_complete_task_with_inflight(task_id, now, &HashSet::new())
    }

    /// Marks `task_id` as Done, schedules the next recurring occurrence if applicable,
    /// and cascades completion to all unfinished descendant subtasks.
    pub fn enqueue_complete_task_with_inflight(
        &mut self,
        task_id: &str,
        now: DateTime<Utc>,
        in_flight_creates: &HashSet<String>,
    ) -> Option<TodoTask> {
        let task = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .find(|t| t.id == task_id)?
            .clone();
        let changes = task.complete_changes(now);
        let (_, updated) =
            self.enqueue_single_update_with_inflight(&task.id, changes, in_flight_creates, false)?;
        self.maybe_schedule_next_instance(&task, now);
        self.complete_open_descendants_with_inflight(&task.id, now, in_flight_creates);
        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        Some(updated)
    }

    pub fn enqueue_update_with_inflight(
        &mut self,
        task_id: &str,
        changes: Vec<TaskChange>,
        in_flight_creates: &HashSet<String>,
    ) -> Option<TodoTask> {
        let (current, updated) =
            self.enqueue_single_update_with_inflight(task_id, changes, in_flight_creates, false)?;
        let transitioned_to_done =
            (!current.done && updated.done) || (current.status != TaskStatus::Done && updated.status == TaskStatus::Done);
        if transitioned_to_done {
            let finish_time = updated.finished_at.unwrap_or_else(Utc::now);
            self.complete_open_descendants_with_inflight(&updated.id, finish_time, in_flight_creates);
        }
        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        Some(updated)
    }

    pub fn enqueue_trash(&mut self, task_id: &str) -> Option<TodoTask> {
        self.enqueue_trash_with_inflight(task_id, &HashSet::new())
    }

    pub fn enqueue_trash_with_inflight(
        &mut self,
        task_id: &str,
        in_flight_creates: &HashSet<String>,
    ) -> Option<TodoTask> {
        let removed = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .find(|t| t.id == task_id)?
            .clone();

        self.snapshot.open.retain(|t| t.id != task_id);
        self.snapshot.done_today.retain(|t| t.id != task_id);

        if task_id.starts_with("local-") && !in_flight_creates.contains(task_id) {
            self.queue.retain(|q| !matches!(q, QueuedMutation::Create { local_id, .. } if local_id == task_id));
        } else {
            self.queue.push(QueuedMutation::Trash {
                op_id: Uuid::new_v4().to_string(),
                task_id: task_id.to_string(),
                project_id: removed.project_id.clone().unwrap_or_default(),
            });
        }
        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        Some(removed)
    }

    pub fn enqueue_move_task(&mut self, task_id: &str, target_project_id: &str) -> Option<TodoTask> {
        self.enqueue_move_task_with_inflight(task_id, target_project_id, &HashSet::new())
    }

    /// Moves a task (and any descendants in `open`/`done_today`) to `target_project_id`:
    /// creates new copies in the target project in parent-before-child BFS order so `FlushReport`
    /// remaps parent IDs before children flush, then trashes the original tasks.
    pub fn enqueue_move_task_with_inflight(
        &mut self,
        task_id: &str,
        target_project_id: &str,
        in_flight_creates: &HashSet<String>,
    ) -> Option<TodoTask> {
        let all_tasks: Vec<TodoTask> = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .cloned()
            .collect();

        let root = all_tasks.iter().find(|t| t.id == task_id)?.clone();
        if root.project_id.as_deref() == Some(target_project_id) {
            return Some(root);
        }

        let mut children_by_parent: HashMap<String, Vec<TodoTask>> = HashMap::new();
        for t in &all_tasks {
            if let Some(ref pid) = t.parent_id {
                if pid != &t.id {
                    children_by_parent.entry(pid.clone()).or_default().push(t.clone());
                }
            }
        }

        // BFS parent-before-child so parent Create mutations precede child Creates in FIFO queue.
        let mut subtree: Vec<TodoTask> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: std::collections::VecDeque<TodoTask> = std::collections::VecDeque::new();
        visited.insert(root.id.clone());
        queue.push_back(root.clone());

        while let Some(node) = queue.pop_front() {
            let children = children_by_parent.get(&node.id).cloned().unwrap_or_default();
            subtree.push(node);
            for child in children {
                if visited.insert(child.id.clone()) {
                    queue.push_back(child);
                }
            }
        }

        let mut old_to_new: HashMap<String, String> = HashMap::new();
        let mut moved_root: Option<TodoTask> = None;

        for node in &subtree {
            let new_local_id = format!("local-{}", Uuid::new_v4());
            let new_parent_id = if node.id == root.id {
                None
            } else {
                node.parent_id
                    .as_ref()
                    .and_then(|pid| old_to_new.get(pid).cloned())
            };

            let mut moved = node.clone();
            moved.id = new_local_id.clone();
            moved.project_id = Some(target_project_id.to_string());
            moved.parent_id = new_parent_id;
            moved.short_id = None;
            moved.url = None;

            old_to_new.insert(node.id.clone(), new_local_id.clone());

            if moved.done {
                self.snapshot.done_today.push(moved.clone());
            } else {
                self.snapshot.open.push(moved.clone());
            }

            if moved_root.is_none() {
                moved_root = Some(moved.clone());
            }

            self.queue.push(QueuedMutation::Create {
                op_id: Uuid::new_v4().to_string(),
                local_id: new_local_id,
                project_id: target_project_id.to_string(),
                task: moved,
            });
        }

        for node in &subtree {
            self.enqueue_trash_with_inflight(&node.id, in_flight_creates);
        }

        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        moved_root
    }

    pub fn enqueue_restore(&mut self, task: TodoTask) -> TodoTask {
        self.enqueue_restore_with_inflight(task, &HashSet::new())
    }

    pub fn enqueue_restore_with_inflight(
        &mut self,
        task: TodoTask,
        in_flight_creates: &HashSet<String>,
    ) -> TodoTask {
        let project_id = task
            .project_id
            .clone()
            .or_else(|| self.snapshot.settings.projects.first().map(|p| p.data_source_id.clone()))
            .unwrap_or_default();

        let mut restored = task;
        restored.project_id = Some(project_id.clone());

        self.snapshot.open.retain(|t| t.id != restored.id);
        self.snapshot.done_today.retain(|t| t.id != restored.id);
        if restored.done {
            self.snapshot.done_today.push(restored.clone());
        } else {
            self.snapshot.open.push(restored.clone());
        }

        let mut cancelled_pending_trash = false;
        if let Some(pos) = self.queue.iter().rposition(|q| {
            matches!(q, QueuedMutation::Trash { task_id, .. } if task_id == &restored.id)
        }) {
            self.queue.remove(pos);
            cancelled_pending_trash = true;
        }

        if !cancelled_pending_trash {
            if restored.id.starts_with("local-") && !in_flight_creates.contains(&restored.id) {
                self.queue.push(QueuedMutation::Create {
                    op_id: Uuid::new_v4().to_string(),
                    local_id: restored.id.clone(),
                    project_id,
                    task: restored.clone(),
                });
            } else {
                self.queue.push(QueuedMutation::Restore {
                    op_id: Uuid::new_v4().to_string(),
                    task_id: restored.id.clone(),
                    project_id,
                    task: restored.clone(),
                });
            }
        }

        self.snapshot.pending_count = self.queue.len();
        let _ = self.save();
        restored
    }

    /// Reconciles live daemon state after a network flush/sync completes, dropping flushed
    /// operations, remapping `local-*` IDs on any operations queued concurrently, and
    /// re-applying those still-queued operations onto the snapshot.
    pub fn reconcile_after_network(
        &mut self,
        synced_snapshot: StoreSnapshot,
        report: &FlushReport,
        replace_full_snapshot: bool,
    ) {
        self.queue.retain(|q| !report.flushed_op_ids.contains(q.op_id()));
        for item in &mut self.queue {
            item.remap_local_id(&report.id_remap);
        }

        if replace_full_snapshot {
            self.snapshot = synced_snapshot;
        } else {
            self.snapshot.open = synced_snapshot.open;
            self.snapshot.done_today = synced_snapshot.done_today;
            self.snapshot.schema_versions.extend(synced_snapshot.schema_versions);
            self.snapshot.last_error = None;
        }

        for item in self.queue.clone() {
            match item {
                QueuedMutation::Create { task, .. }
                | QueuedMutation::Restore { task, .. } => {
                    if !self.snapshot.open.iter().any(|t| t.id == task.id)
                        && !self.snapshot.done_today.iter().any(|t| t.id == task.id)
                    {
                        if task.done {
                            self.snapshot.done_today.push(task);
                        } else {
                            self.snapshot.open.push(task);
                        }
                    }
                }
                QueuedMutation::Update {
                    task_id, changes, ..
                } => {
                    let current = self
                        .snapshot
                        .open
                        .iter()
                        .chain(self.snapshot.done_today.iter())
                        .find(|t| t.id == task_id)
                        .cloned();
                    if let Some(task) = current {
                        let updated = task.applying(&changes);
                        self.snapshot.open.retain(|t| t.id != task_id);
                        self.snapshot.done_today.retain(|t| t.id != task_id);
                        if updated.done {
                            self.snapshot.done_today.push(updated);
                        } else {
                            self.snapshot.open.push(updated);
                        }
                    }
                }
                QueuedMutation::Trash { task_id, .. } => {
                    self.snapshot.open.retain(|t| t.id != task_id);
                    self.snapshot.done_today.retain(|t| t.id != task_id);
                }
            }
        }
        self.snapshot.pending_count = self.queue.len();
    }

    pub fn find_task_by_ref(&self, reference: &str) -> Option<TodoTask> {
        let needle = reference.trim();
        let lower = needle.to_ascii_lowercase();
        let all: Vec<&TodoTask> = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .collect();

        // 1. Exact ID or short_id
        if let Some(t) = all.iter().find(|t| {
            t.id.eq_ignore_ascii_case(needle)
                || t.short_id
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case(needle))
                    .unwrap_or(false)
        }) {
            return Some((*t).clone());
        }

        // 2. Display ID or unique UUID hex prefix
        let needle_stripped = lower.strip_prefix("local-").unwrap_or(&lower);
        let clean_needle: String = needle_stripped
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        if clean_needle.len() >= 3 {
            let matches: Vec<&&TodoTask> = all
                .iter()
                .filter(|t| {
                    let raw_id = t.id.strip_prefix("local-").unwrap_or(&t.id);
                    let clean_id: String = raw_id
                        .to_ascii_lowercase()
                        .chars()
                        .filter(|c| c.is_ascii_hexdigit())
                        .collect();
                    clean_id.starts_with(&clean_needle) || t.display_id().eq_ignore_ascii_case(needle)
                })
                .collect();
            if matches.len() == 1 {
                return Some((*matches[0]).clone());
            }
        }

        None
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)?;
    Ok(())
}

pub struct SyncEngine {
    pub transport: Arc<dyn NotionTransport>,
}

impl SyncEngine {
    pub fn new(transport: Arc<dyn NotionTransport>) -> Self {
        Self { transport }
    }

    /// Discovers or bootstraps Notion projects if local settings have none yet.
    pub async fn ensure_initialized(&self, store: &mut LocalStore) -> Result<(), NotionError> {
        if !store.snapshot.settings.projects.is_empty() {
            return Ok(());
        }
        let discovered = NotionSource::discover(self.transport.as_ref()).await?;
        if discovered.is_empty() {
            let cfg = NotionSource::bootstrap(self.transport.as_ref(), None).await?;
            if let Some(ref url) = cfg.page_url {
                if let Some(root) = crate::coding::extract_id(url) {
                    store.snapshot.root_page_id = Some(root);
                }
            }
            let mut p = Project::new(cfg.data_source_id, "Tasks");
            p.page_url = cfg.page_url;
            store.snapshot.settings.projects.push(p);
        } else {
            for db in discovered {
                let mut p = Project::new(db.config.data_source_id, &db.title);
                p.page_url = db.config.page_url;
                let lower = db.title.trim().to_ascii_lowercase();
                if lower == "global" {
                    p.kind = ProjectKind::Global;
                    p.short_key = Some("g".into());
                    p.always_surface_reminders = true;
                } else if lower == "personal" {
                    p.kind = ProjectKind::Personal;
                    p.short_key = Some("p".into());
                    p.always_surface_reminders = true;
                }
                store.snapshot.settings.projects.push(p);
            }
        }
        let _ = store.save();
        Ok(())
    }

    /// Ensures `Global` and `Personal` databases exist inside the root YATD page.
    pub async fn ensure_default_lists(&self, store: &mut LocalStore) -> Result<(), NotionError> {
        let root_id = match self.resolve_root_page_id(store).await {
            Ok(id) => id,
            Err(_) => return Ok(()),
        };

        for (kind, name) in [
            (ProjectKind::Global, "Global"),
            (ProjectKind::Personal, "Personal"),
        ] {
            let exists = store.snapshot.settings.projects.iter().any(|p| p.kind == kind);
            if !exists {
                let project =
                    NotionSource::create_project(name, kind, &root_id, self.transport.as_ref()).await?;
                store.snapshot.settings.projects.push(project);
                store.snapshot.settings.updated_at = Some(Utc::now());
            }
        }
        let _ = store.save();
        Ok(())
    }

    pub async fn resolve_root_page_id(&self, store: &mut LocalStore) -> Result<String, NotionError> {
        if let Some(ref id) = store.snapshot.root_page_id {
            return Ok(id.clone());
        }
        let first = store
            .snapshot
            .settings
            .projects
            .first()
            .ok_or(NotionError::NotConfigured)?;
        let src = NotionSource::new(&first.data_source_id, Arc::clone(&self.transport));
        let meta = src.metadata().await?;
        let mut root = meta.parent_page_id.ok_or_else(|| {
            NotionError::UnexpectedResponse("First project's database isn't inside a page.".into())
        })?;
        let page = NotionSource::page_info(&root, self.transport.as_ref()).await?;
        if page.title == meta.title {
            if let Some(gp) = page.parent_page_id {
                root = gp;
            }
        }
        store.snapshot.root_page_id = Some(root.clone());
        let _ = store.save();
        Ok(root)
    }

    /// Flushes persistent offline mutations to Notion in FIFO order.
    pub async fn flush_queue(&self, store: &mut LocalStore) -> Result<(), NotionError> {
        let mut report = FlushReport::default();
        self.flush_queue_recording(store, &mut report).await
    }

    /// Flushes persistent offline mutations to Notion in FIFO order, recording every
    /// completed `op_id` and `local_id -> real_id` mapping into `report` even on partial failure.
    pub async fn flush_queue_recording(
        &self,
        store: &mut LocalStore,
        report: &mut FlushReport,
    ) -> Result<(), NotionError> {
        if !store.queue.is_empty() {
            store.save().map_err(|e| NotionError::UnexpectedResponse(format!("Could not persist task operations: {e}")))?;
        }
        while !store.queue.is_empty() {
            let item = store.queue[0].clone();
            let op_id = item.op_id().to_string();
            match item {
                QueuedMutation::Create {
                    local_id,
                    project_id,
                    mut task,
                    ..
                } => {
                    if let Some(ref pid) = task.parent_id {
                        if let Some(real_pid) = report.id_remap.get(pid) {
                            task.parent_id = Some(real_pid.clone());
                        }
                    }
                    let src = NotionSource::new(&project_id, Arc::clone(&self.transport));
                    // A queued create can precede normal schema sync (including
                    // pending creates carried over from an older installation).
                    if store.snapshot.schema_versions.get(&project_id).copied() != Some(Schema::SCHEMA_VERSION) {
                        src.ensure_schema().await?;
                        store.snapshot.schema_versions.insert(project_id.clone(), Schema::SCHEMA_VERSION);
                    }
                    let created = src.create_idempotent(&task, &op_id).await?;
                    report.id_remap.insert(local_id.clone(), created.id.clone());
                    store.snapshot.open.retain(|t| t.id != local_id && t.id != created.id);
                    store.snapshot.done_today.retain(|t| t.id != local_id && t.id != created.id);
                    if created.done {
                        store.snapshot.done_today.push(created);
                    } else {
                        store.snapshot.open.push(created);
                    }
                }
                QueuedMutation::Update {
                    task_id,
                    project_id,
                    changes,
                    ..
                } => {
                    let resolved_id = report.id_remap.get(&task_id).cloned().unwrap_or(task_id);
                    let src = NotionSource::new(&project_id, Arc::clone(&self.transport));
                    if !project_id.is_empty()
                        && store.snapshot.schema_versions.get(&project_id).copied()
                            != Some(Schema::SCHEMA_VERSION)
                    {
                        src.ensure_schema().await?;
                        store
                            .snapshot
                            .schema_versions
                            .insert(project_id.clone(), Schema::SCHEMA_VERSION);
                    }
                    src.update(&resolved_id, &changes).await?;
                    let updated = store.snapshot.open.iter().chain(store.snapshot.done_today.iter())
                        .find(|t| t.id == resolved_id).map(|t| t.applying(&changes));
                    if let Some(updated) = updated {
                        store.snapshot.open.retain(|t| t.id != resolved_id);
                        store.snapshot.done_today.retain(|t| t.id != resolved_id);
                        if updated.done {
                            store.snapshot.done_today.push(updated);
                        } else {
                            store.snapshot.open.push(updated);
                        }
                    }
                }
                QueuedMutation::Trash {
                    task_id,
                    project_id,
                    ..
                } => {
                    let resolved_id = report.id_remap.get(&task_id).cloned().unwrap_or(task_id);
                    let src = NotionSource::new(&project_id, Arc::clone(&self.transport));
                    src.trash(&resolved_id).await?;
                }
                QueuedMutation::Restore {
                    task_id,
                    project_id,
                    task,
                    ..
                } => {
                    let resolved_id = report.id_remap.get(&task_id).cloned().unwrap_or(task_id);
                    let src = NotionSource::new(&project_id, Arc::clone(&self.transport));
                    let restored = src.restore(&resolved_id).await?.unwrap_or_else(|| {
                        let mut fallback = task.clone();
                        fallback.id = resolved_id.clone();
                        fallback
                    });
                    store.snapshot.open.retain(|t| t.id != resolved_id);
                    store.snapshot.done_today.retain(|t| t.id != resolved_id);
                    if restored.done {
                        store.snapshot.done_today.push(restored);
                    } else {
                        store.snapshot.open.push(restored);
                    }
                }
            }
            report.flushed_op_ids.insert(op_id);
            store.queue.remove(0);
            for mutation in &mut store.queue {
                mutation.remap_local_id(&report.id_remap);
            }
            store.snapshot.pending_count = store.queue.len();
            let _ = store.save();
        }

        Ok(())
    }

    /// Syncs shared settings, schema migrations, and tasks across all projects (delta when recent,
    /// full reconcile every 10 minutes or on first sync).
    pub async fn sync(&self, store: &mut LocalStore, force_full: bool) -> Result<(), NotionError> {
        let mut report = FlushReport::default();
        self.sync_recording(store, force_full, &mut report).await
    }

    pub async fn sync_recording(
        &self,
        store: &mut LocalStore,
        force_full: bool,
        report: &mut FlushReport,
    ) -> Result<(), NotionError> {
        self.flush_queue_recording(store, report).await?;

        if store.snapshot.settings.projects.is_empty() {
            self.ensure_initialized(store).await?;
        }

        // Sync SharedSettings JSON block on root YATD page if root_page_id is known.
        if let Ok(root_id) = self.resolve_root_page_id(store).await {
            let doc = NotionSettingsDocument::new(root_id, Arc::clone(&self.transport));
            if let Ok(loaded) = doc.load().await {
                if let Some(cid) = loaded.code_block_id.clone() {
                    store.snapshot.settings_block_id = Some(cid);
                }
                let local = store.snapshot.settings.clone();
                if let Some(ref remote) = loaded.settings {
                    let merged = remote.merged_with_local(&local);
                    store.snapshot.settings = merged.clone();
                    if &merged != remote {
                        if let Ok(cid) = doc
                            .save(&merged, store.snapshot.settings_block_id.as_deref())
                            .await
                        {
                            store.snapshot.settings_block_id = Some(cid);
                        }
                    }
                } else if !local.projects.is_empty() {
                    if let Ok(cid) = doc
                        .save(&local, store.snapshot.settings_block_id.as_deref())
                        .await
                    {
                        store.snapshot.settings_block_id = Some(cid);
                    }
                }
            }
        }

        let day_start_hour = store.snapshot.settings.day_start_hour.unwrap_or(4);
        let planner = Planner::new(day_start_hour);
        let now = Utc::now();
        let today = planner.today_date(now);

        let needs_full = force_full
            || store
                .snapshot
                .last_full_reconcile
                .map(|t| (now - t).num_seconds() >= 600)
                .unwrap_or(true);

        let projects = store.snapshot.settings.projects.clone();
        let mut next_open: Vec<TodoTask> = if needs_full {
            Vec::new()
        } else {
            store.snapshot.open.clone()
        };
        let mut next_done: Vec<TodoTask> = if needs_full {
            Vec::new()
        } else {
            store.snapshot.done_today.clone()
        };

        for project in &projects {
            let src = NotionSource::new(&project.data_source_id, Arc::clone(&self.transport));

            if store.snapshot.schema_versions.get(&project.data_source_id).copied()
                != Some(Schema::SCHEMA_VERSION)
            {
                src.ensure_schema().await?;
                if let Ok(meta) = src.metadata().await {
                    if !meta.title.is_empty() {
                        if let Some(p) = store
                            .snapshot
                            .settings
                            .projects
                            .iter_mut()
                            .find(|p| p.data_source_id == project.data_source_id)
                        {
                            p.name = meta.title;
                        }
                    }
                }
                store
                    .snapshot
                    .schema_versions
                    .insert(project.data_source_id.clone(), Schema::SCHEMA_VERSION);
            }

            let cursor = store.snapshot.sync_cursors.get(&project.data_source_id).copied();
            if needs_full || cursor.is_none() {
                let mut open = src.fetch_open().await?;
                let done = src.fetch_done_on(today).await?;

                for (task, new_date) in planner.rollovers(&open, now) {
                    let changes = planner.rollover_changes(&task, new_date);
                    src.update(&task.id, &changes).await?;
                    if let Some(item) = open.iter_mut().find(|t| t.id == task.id) {
                        *item = item.applying(&changes);
                    }
                }
                let dup_ids: Vec<String> = planner.duplicates(&open).into_iter().map(|d| d.id.clone()).collect();
                for dup_id in dup_ids {
                    src.trash(&dup_id).await?;
                    open.retain(|t| t.id != dup_id);
                }

                next_open.extend(open);
                next_done.extend(done);
            } else if let Some(since) = cursor {
                // Delta sync: fetch pages edited since cursor minus 5s clock skew buffer.
                let safe_since = since - chrono::Duration::seconds(5);
                let delta = src.fetch_since(safe_since).await?;
                let changed_ids: HashSet<String> = delta.iter().map(|t| t.id.clone()).collect();
                next_open.retain(|t| !changed_ids.contains(&t.id));
                next_done.retain(|t| !changed_ids.contains(&t.id));
                for task in delta {
                    if task.done {
                        let is_today = task
                            .date
                            .as_ref()
                            .map(|d| d.start.with_timezone(&chrono::Local).date_naive() == today)
                            .unwrap_or(false);
                        if is_today {
                            next_done.push(task);
                        }
                    } else {
                        next_open.push(task);
                    }
                }
            }

            store
                .snapshot
                .sync_cursors
                .insert(project.data_source_id.clone(), now);
        }

        store.snapshot.open = next_open;
        store.snapshot.done_today = next_done;
        store.snapshot.last_sync = Some(now);
        if needs_full {
            store.snapshot.last_full_reconcile = Some(now);
        }
        store.snapshot.last_error = None;
        store.save().ok();
        Ok(())
    }

    /// Creates a child subtask linked to a parent task.
    pub fn build_slice_draft(parent: &TodoTask, title: &str, today: chrono::NaiveDate) -> TodoTask {
        let mut draft = TodoTask::new_draft(title);
        draft.status = TaskStatus::Open;
        draft.date = Some(TaskDate::all_day_local(today));
        draft.project_id = parent.project_id.clone();
        draft.priority = parent.priority;
        draft.parent_id = Some(parent.id.clone());
        draft
    }
}
