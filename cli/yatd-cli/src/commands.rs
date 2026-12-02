use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use chrono::{Local, NaiveDate, Utc};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use yatd_core::{
    config_dir, data_dir, detect_repo, match_project_for_repo, resolve_auth, ConnectionMode,
    Horizon, LocalConfig, LocalStore, NotionSource, Planner, Priority, Project, ProjectKind,
    QuickAdd, ResolvedAuth, StoreSnapshot, SyncEngine, TaskChange, TaskDate, TaskStatus,
    TodoTask,
};

use crate::ipc::{build_transport, DaemonClient, RpcMessage, RpcRequest};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ScopeKindArg {
    Auto,
    Project,
    Global,
    Personal,
    All,
}

#[derive(Args, Debug)]
pub struct LsArgs {
    /// Filter to a specific project (name, ID, or "." for current git repo)
    #[arg(short, long)]
    pub project: Option<String>,

    /// Show Global minor tasks
    #[arg(short, long)]
    pub global: bool,

    /// Show Personal minor tasks
    #[arg(short = 'P', long)]
    pub personal: bool,

    /// Show all projects + Global + Personal
    #[arg(short, long)]
    pub all: bool,

    /// Show only Daily (1-day) tasks
    #[arg(long)]
    pub daily: bool,

    /// Show only Long-term tasks
    #[arg(long)]
    pub long_term: bool,

    /// Show only tasks needing attention (Blocked, Review, or Overdue)
    #[arg(long)]
    pub needs_me: bool,

    /// Include tasks completed today
    #[arg(long)]
    pub done: bool,

    /// Machine-readable JSON output for agents
    #[arg(long)]
    pub json: bool,

    /// Bypass daemon and read local cache directly
    #[arg(long)]
    pub no_daemon: bool,
}

#[derive(Args, Debug)]
pub struct AddArgs {
    /// Task text (supports @HH:mm, ^HH:mm, !h/!m/!l, *daily/*weekdays, +lt, #project, #g, #p, >ID, ?status)
    pub text: Vec<String>,

    /// Project name, ID, or "." for current repo
    #[arg(short, long)]
    pub project: Option<String>,

    /// Add to Global list
    #[arg(short, long)]
    pub global: bool,

    /// Add to Personal list
    #[arg(short = 'P', long)]
    pub personal: bool,

    /// Create as a Long-term task
    #[arg(long)]
    pub long_term: bool,

    /// Due date (YYYY-MM-DD)
    #[arg(long)]
    pub due: Option<String>,

    /// Parent Long-term task ID
    #[arg(long)]
    pub parent: Option<String>,

    /// Notes / context
    #[arg(short, long)]
    pub notes: Option<String>,

    /// Emit JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct SliceArgs {
    /// Parent Long-term task ID (short ID or UUID prefix)
    pub parent_id: String,
    /// Title of today's 1-day task
    pub title: Vec<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct StatusArgs {
    /// Task ID (short ID or UUID prefix)
    pub id: String,
    /// New status: open, ready, started, blocked, review, done
    pub status: String,
    /// Optional note / block reason
    #[arg(short, long)]
    pub note: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct TaskIdArgs {
    pub id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct NoteArgs {
    pub id: String,
    pub note: Vec<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Subcommand, Debug)]
pub enum ProjectsCommand {
    /// List configured projects (and Global/Personal scopes)
    List {
        #[arg(long)]
        json: bool,
    },
    /// Create a new project page + Notion database (or initialize Global & Personal)
    Create {
        name: String,
        #[arg(long)]
        kind: Option<String>,
    },
    /// Bind the current git repository's remote to a project
    BindRepo {
        /// Project name or ID (optional; defaults to creating/matching repo name)
        project: Option<String>,
    },
    /// Ensure Global and Personal databases exist in Notion
    InitLists,
}

#[derive(Subcommand, Debug)]
pub enum AuthCommand {
    /// Save a Notion integration token into config.toml
    SetToken { token: String },
    /// Show resolved Notion credential status
    Status,
    /// Use `ntn` CLI instead of integration token
    UseNtn,
}

#[derive(Args, Debug)]
pub struct SyncArgs {
    /// Force a full reconcile across all databases
    #[arg(long)]
    pub full: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LsJsonRow<'a> {
    short_id: String,
    id: &'a str,
    title: &'a str,
    project: String,
    project_kind: ProjectKind,
    horizon: Horizon,
    status: TaskStatus,
    done: bool,
    priority: Option<Priority>,
    date: Option<String>,
    parent_id: Option<&'a str>,
    notes: Option<&'a str>,
    child_done: usize,
    child_total: usize,
}

pub async fn get_snapshot(no_daemon: bool) -> Result<StoreSnapshot> {
    if !no_daemon {
        let client = DaemonClient::default_dir();
        if client.ensure_running().await.is_ok() {
            if let Ok(RpcMessage::Ok {
                snapshot: Some(s), ..
            }) = client.request(&RpcRequest::Snapshot).await
            {
                return Ok(s);
            }
        }
    }
    Ok(LocalStore::load(&data_dir())?.snapshot)
}

pub async fn cmd_ls(args: LsArgs) -> Result<()> {
    let snapshot = get_snapshot(args.no_daemon).await?;
    let day_start = snapshot.settings.day_start_hour.unwrap_or(4);
    let planner = Planner::new(day_start);
    let now = Utc::now();

    let scope_ids = resolve_scope_project_ids(&args, &snapshot.settings.projects);
    let project_map: HashMap<&str, &Project> = snapshot
        .settings
        .projects
        .iter()
        .map(|p| (p.data_source_id.as_str(), p))
        .collect();

    let all_tasks: Vec<TodoTask> = if args.done {
        snapshot
            .open
            .iter()
            .chain(snapshot.done_today.iter())
            .cloned()
            .collect()
    } else {
        snapshot.open.clone()
    };

    let progress = planner.child_progress(&all_tasks);
    let scoped: Vec<TodoTask> = all_tasks
        .into_iter()
        .filter(|t| match &t.project_id {
            Some(pid) => scope_ids.contains(pid),
            None => true,
        })
        .filter(|t| {
            if args.daily && t.horizon != Horizon::Daily {
                return false;
            }
            if args.long_term && t.horizon != Horizon::LongTerm {
                return false;
            }
            if args.needs_me {
                let overdue = planner.bucket(t, now) == Some(yatd_core::Bucket::Overdue);
                return t.status.needs_attention() || overdue;
            }
            true
        })
        .collect();

    let mut ordered: Vec<&TodoTask> = Vec::new();
    if !args.long_term {
        ordered.extend(planner.ranked_daily(&scoped, now));
    }
    if !args.daily {
        ordered.extend(planner.ranked_long_term(&scoped));
    }
    if args.done {
        for t in &scoped {
            if t.done {
                ordered.push(t);
            }
        }
    }

    if args.json {
        let rows: Vec<LsJsonRow> = ordered
            .iter()
            .map(|t| {
                let proj = t
                    .project_id
                    .as_deref()
                    .and_then(|id| project_map.get(id).copied());
                let (cd, ct) = progress.get(&t.id).copied().unwrap_or((0, 0));
                LsJsonRow {
                    short_id: t.display_id(),
                    id: &t.id,
                    title: &t.title,
                    project: proj.map(|p| p.name.clone()).unwrap_or_else(|| "Tasks".into()),
                    project_kind: proj.map(|p| p.kind).unwrap_or(ProjectKind::Project),
                    horizon: t.horizon,
                    status: t.status,
                    done: t.done,
                    priority: t.priority,
                    date: t
                        .date
                        .as_ref()
                        .map(|d| yatd_core::coding::format_date_string(d.start, d.has_time)),
                    parent_id: t.parent_id.as_deref(),
                    notes: t.notes.as_deref(),
                    child_done: cd,
                    child_total: ct,
                }
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    if ordered.is_empty() {
        println!("No matching tasks.");
        return Ok(());
    }

    for t in ordered {
        let proj = t
            .project_id
            .as_deref()
            .and_then(|id| project_map.get(id).copied())
            .map(|p| p.name.as_str())
            .unwrap_or("Tasks");
        let hz = if t.horizon == Horizon::LongTerm {
            "LT"
        } else {
            "DAY"
        };
        let pri = match t.priority {
            Some(Priority::High) => "!h",
            Some(Priority::Medium) => "!m",
            Some(Priority::Low) => "!l",
            None => "  ",
        };
        let prog = progress
            .get(&t.id)
            .map(|(d, tot)| format!(" [{d}/{tot}]"))
            .unwrap_or_default();
        let mark = if t.done { "✓" } else { "○" };
        println!(
            "{mark} {:<8} [{hz}] {:<7} {pri} {:<12} {}{prog}",
            t.display_id(),
            t.status.as_str(),
            proj,
            t.title
        );
    }
    Ok(())
}

fn resolve_scope_project_ids(args: &LsArgs, projects: &[Project]) -> HashSet<String> {
    if args.all {
        return projects.iter().map(|p| p.data_source_id.clone()).collect();
    }
    let mut ids = HashSet::new();
    if args.global {
        for p in projects.iter().filter(|p| p.kind == ProjectKind::Global) {
            ids.insert(p.data_source_id.clone());
        }
    }
    if args.personal {
        for p in projects.iter().filter(|p| p.kind == ProjectKind::Personal) {
            ids.insert(p.data_source_id.clone());
        }
    }
    if let Some(ref target) = args.project {
        if let Some(p) = resolve_project_target(target, projects) {
            ids.insert(p.data_source_id.clone());
        }
    }
    if !ids.is_empty() {
        return ids;
    }

    // Default: auto-detect git repo; outside git, show Global + Personal (like tsk Desk)
    if let Ok(cwd) = std::env::current_dir() {
        if let Some(repo) = detect_repo(&cwd) {
            if let Some(p) = match_project_for_repo(&repo, projects) {
                ids.insert(p.data_source_id.clone());
                return ids;
            }
        }
    }

    for p in projects
        .iter()
        .filter(|p| matches!(p.kind, ProjectKind::Global | ProjectKind::Personal))
    {
        ids.insert(p.data_source_id.clone());
    }
    if ids.is_empty() {
        for p in projects {
            ids.insert(p.data_source_id.clone());
        }
    }
    ids
}

pub fn resolve_project_target<'a>(target: &str, projects: &'a [Project]) -> Option<&'a Project> {
    if target == "." {
        let cwd = std::env::current_dir().ok()?;
        let repo = detect_repo(&cwd)?;
        return match_project_for_repo(&repo, projects);
    }
    let lower = target.trim().to_ascii_lowercase();
    projects
        .iter()
        .find(|p| p.data_source_id.eq_ignore_ascii_case(&lower))
        .or_else(|| projects.iter().find(|p| p.name.eq_ignore_ascii_case(&lower)))
        .or_else(|| {
            projects.iter().find(|p| {
                p.short_key
                    .as_deref()
                    .map(|k| k.eq_ignore_ascii_case(&lower))
                    .unwrap_or(false)
            })
        })
        .or_else(|| {
            projects
                .iter()
                .find(|p| p.name.to_ascii_lowercase().starts_with(&lower))
        })
}

pub async fn cmd_add(args: AddArgs) -> Result<()> {
    let raw_text = args.text.join(" ");
    if raw_text.trim().is_empty() {
        return Err(anyhow!("Provide task text, e.g. `yatd add \"Fix auth !h\"`"));
    }

    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    let snapshot = match client.request(&RpcRequest::Snapshot).await? {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => s,
        _ => return Err(anyhow!("Could not read snapshot from daemon")),
    };

    let day_start = snapshot.settings.day_start_hour.unwrap_or(4);
    let today = Planner::new(day_start).today_date(Utc::now());
    let mut draft = QuickAdd::parse(&raw_text, today, &snapshot.settings.projects)
        .ok_or_else(|| anyhow!("Task title cannot be empty"))?;

    if args.long_term {
        draft.horizon = Horizon::LongTerm;
        if args.due.is_none() {
            draft.date = None;
        }
    }
    if let Some(ref due) = args.due {
        let day = NaiveDate::parse_from_str(due, "%Y-%m-%d")
            .map_err(|_| anyhow!("Invalid --due date `{due}` (expected YYYY-MM-DD)"))?;
        draft.date = Some(TaskDate::all_day_local(day));
    }
    if let Some(ref pid) = args.parent {
        draft.parent_id = Some(pid.clone());
    }
    if let Some(ref notes) = args.notes {
        draft.notes = Some(notes.clone());
    }

    if args.global {
        if let Some(p) = snapshot
            .settings
            .projects
            .iter()
            .find(|p| p.kind == ProjectKind::Global)
        {
            draft.project_id = Some(p.data_source_id.clone());
        }
    } else if args.personal {
        if let Some(p) = snapshot
            .settings
            .projects
            .iter()
            .find(|p| p.kind == ProjectKind::Personal)
        {
            draft.project_id = Some(p.data_source_id.clone());
        }
    } else if let Some(ref proj) = args.project {
        let p = resolve_project_target(proj, &snapshot.settings.projects)
            .ok_or_else(|| anyhow!("Unknown project `{proj}`"))?;
        draft.project_id = Some(p.data_source_id.clone());
    }

    if draft.project_id.is_none() {
        if let Ok(cwd) = std::env::current_dir() {
            if let Some(repo) = detect_repo(&cwd) {
                if let Some(p) = match_project_for_repo(&repo, &snapshot.settings.projects) {
                    draft.project_id = Some(p.data_source_id.clone());
                }
            }
        }
    }
    if draft.project_id.is_none() {
        draft.project_id = snapshot
            .settings
            .projects
            .iter()
            .find(|p| p.kind == ProjectKind::Global)
            .or_else(|| snapshot.settings.projects.first())
            .map(|p| p.data_source_id.clone());
    }

    match client.request(&RpcRequest::CreateTask { task: draft }).await? {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Added [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_slice(args: SliceArgs) -> Result<()> {
    let title = args.title.join(" ");
    if title.trim().is_empty() {
        return Err(anyhow!("Provide a title for the daily slice"));
    }
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::SliceTask {
            parent_id: args.parent_id,
            title,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Sliced [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_status(args: StatusArgs) -> Result<()> {
    let st = TaskStatus::from_str_opt(&args.status)
        .ok_or_else(|| anyhow!("Invalid status `{}` (expected open|ready|started|blocked|review|done)", args.status))?;

    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    let snapshot = match client.request(&RpcRequest::Snapshot).await? {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => s,
        _ => return Err(anyhow!("Could not read snapshot from daemon")),
    };

    let store = LocalStore {
        data_dir: data_dir(),
        snapshot,
        queue: Vec::new(),
    };
    let task = store
        .find_task_by_ref(&args.id)
        .ok_or_else(|| anyhow!("Task not found: {}", args.id))?;
    let mut changes = task.status_changes(st, Utc::now());
    if let Some(ref note) = args.note {
        changes.push(TaskChange::Notes(Some(note.clone())));
    }

    match client
        .request(&RpcRequest::UpdateTask {
            task_id: task.id,
            changes,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("[{}] {} -> {}", t.display_id(), t.title, t.status.as_str());
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_note(args: NoteArgs) -> Result<()> {
    let note_text = args.note.join(" ");
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    let snapshot = match client.request(&RpcRequest::Snapshot).await? {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => s,
        _ => return Err(anyhow!("Could not read snapshot")),
    };
    let store = LocalStore {
        data_dir: data_dir(),
        snapshot,
        queue: Vec::new(),
    };
    let task = store
        .find_task_by_ref(&args.id)
        .ok_or_else(|| anyhow!("Task not found: {}", args.id))?;
    let val = if note_text.trim().is_empty() {
        None
    } else {
        Some(note_text)
    };
    match client
        .request(&RpcRequest::UpdateTask {
            task_id: task.id,
            changes: vec![TaskChange::Notes(val)],
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Updated notes on [{}]", t.display_id());
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_complete(args: TaskIdArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::CompleteTask { task_id: args.id })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Done [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_reopen(args: TaskIdArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::ReopenTask { task_id: args.id })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Reopened [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_start(args: TaskIdArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::StartTask { task_id: args.id })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Started [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_sync(args: SyncArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::Sync {
            force_full: args.full,
        })
        .await?
    {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                println!(
                    "Synced {} open, {} done today across {} projects.",
                    s.open.len(),
                    s.done_today.len(),
                    s.settings.projects.len()
                );
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_projects(cmd: ProjectsCommand) -> Result<()> {
    match cmd {
        ProjectsCommand::List { json } => {
            let snap = get_snapshot(false).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&snap.settings.projects)?);
            } else {
                for p in &snap.settings.projects {
                    let kind = match p.kind {
                        ProjectKind::Global => "global",
                        ProjectKind::Personal => "personal",
                        ProjectKind::Project => "project",
                    };
                    println!(
                        "{:<18} {:<9} {:<8} {}",
                        p.name,
                        kind,
                        p.short_key.as_deref().unwrap_or("-"),
                        p.git_remotes.join(", ")
                    );
                }
            }
        }
        ProjectsCommand::Create { name, kind } => {
            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let mut store = LocalStore::load(&data_dir())?;
            let engine = SyncEngine::new(Arc::clone(&transport));
            engine.ensure_initialized(&mut store).await?;
            let root = engine.resolve_root_page_id(&mut store).await?;
            let pk = match kind.as_deref() {
                Some("global") => ProjectKind::Global,
                Some("personal") => ProjectKind::Personal,
                _ => ProjectKind::Project,
            };
            let proj = NotionSource::create_project(&name, pk, &root, transport.as_ref()).await?;
            store.snapshot.settings.projects.push(proj.clone());
            store.snapshot.settings.updated_at = Some(Utc::now());
            store.save()?;
            engine.sync(&mut store, false).await?;
            println!("Created project `{}` ({})", proj.name, proj.data_source_id);
        }
        ProjectsCommand::BindRepo { project } => {
            let cwd = std::env::current_dir()?;
            let repo = detect_repo(&cwd).ok_or_else(|| anyhow!("Not inside a git repository"))?;
            let remote = repo
                .remote_slug
                .clone()
                .ok_or_else(|| anyhow!("Git repo has no `origin` remote"))?;

            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let mut store = LocalStore::load(&data_dir())?;
            let engine = SyncEngine::new(Arc::clone(&transport));
            engine.ensure_initialized(&mut store).await?;

            let target_name = project.unwrap_or_else(|| repo.repo_name.clone());
            if let Some(existing) = store
                .snapshot
                .settings
                .projects
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(&target_name) || p.data_source_id == target_name)
            {
                if !existing.git_remotes.contains(&remote) {
                    existing.git_remotes.push(remote.clone());
                }
                let bound_name = existing.name.clone();
                store.snapshot.settings.updated_at = Some(Utc::now());
                store.save()?;
                engine.sync(&mut store, false).await?;
                println!("Bound `{remote}` -> `{bound_name}`");
            } else {
                let root = engine.resolve_root_page_id(&mut store).await?;
                let mut proj = NotionSource::create_project(
                    &target_name,
                    ProjectKind::Project,
                    &root,
                    transport.as_ref(),
                )
                .await?;
                proj.git_remotes.push(remote.clone());
                store.snapshot.settings.projects.push(proj.clone());
                store.snapshot.settings.updated_at = Some(Utc::now());
                store.save()?;
                engine.sync(&mut store, false).await?;
                println!("Created project `{}` and bound `{remote}`", proj.name);
            }
        }
        ProjectsCommand::InitLists => {
            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let mut store = LocalStore::load(&data_dir())?;
            let engine = SyncEngine::new(transport);
            engine.ensure_initialized(&mut store).await?;
            engine.ensure_default_lists(&mut store).await?;
            engine.sync(&mut store, false).await?;
            println!("Initialized Global and Personal lists.");
        }
    }
    Ok(())
}

pub fn cmd_auth(cmd: AuthCommand) -> Result<()> {
    let dir = config_dir();
    let mut cfg = LocalConfig::load(&dir)?;
    match cmd {
        AuthCommand::SetToken { token } => {
            cfg.connection = ConnectionMode::Token;
            cfg.token = Some(token.trim().to_string());
            cfg.save(&dir)?;
            println!("Saved integration token to {}", dir.join("config.toml").display());
        }
        AuthCommand::UseNtn => {
            cfg.connection = ConnectionMode::Ntn;
            cfg.save(&dir)?;
            println!("Configured YATD to use `ntn` CLI.");
        }
        AuthCommand::Status => match resolve_auth(&cfg) {
            Some(ResolvedAuth::Token(_)) => println!("Authenticated via Notion integration token."),
            Some(ResolvedAuth::NtnCli(p)) => println!("Authenticated via ntn CLI ({}).", p.display()),
            None => println!("Not authenticated. Run `yatd auth set-token <token>` or `ntn login`."),
        },
    }
    Ok(())
}

pub fn format_time_short(dt: chrono::DateTime<Utc>) -> String {
    dt.with_timezone(&Local).format("%H:%M").to_string()
}
