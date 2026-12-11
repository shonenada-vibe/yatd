use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use chrono::{Local, NaiveDate, Utc};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use yatd_core::{
    config_dir, data_dir, detect_repo, match_project_for_repo, resolve_agent_sync_scope,
    resolve_auth, resolve_machine_name, AgentSession, AgentSyncScope, ConnectionMode, Horizon,
    LocalConfig, LocalStore, NotionSource, Planner, Priority, Project, ProjectKind, QuickAdd,
    ResolvedAuth, StoreSnapshot, SyncEngine, TaskChange, TaskDate, TaskStatus, TodoTask,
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

    /// Show suspected duplicates among open and today's completed tasks (read-only)
    #[arg(long)]
    pub duplicates: bool,

    /// Show only tasks associated with this agent name
    #[arg(long)]
    pub agent: Option<String>,

    /// Show only tasks associated with this machine name
    #[arg(long)]
    pub machine: Option<String>,

    /// Sync with Notion before listing
    #[arg(long)]
    pub sync: bool,

    /// Machine-readable JSON output for agents
    #[arg(long)]
    pub json: bool,

    /// Bypass daemon and read local cache directly
    #[arg(long)]
    pub no_daemon: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct AgentLinkFlags {
    /// Agent name (e.g., antigravity-cli, codex, claude, grok)
    #[arg(long)]
    pub agent: Option<String>,

    /// Conversation or thread ID
    #[arg(long, visible_alias = "thread")]
    pub session: Option<String>,

    /// Machine name override (defaults to YATD_MACHINE, config, or OS hostname)
    #[arg(long)]
    pub machine: Option<String>,

    /// Model name/identifier (e.g., gemini-2.5-pro, gpt-5)
    #[arg(long)]
    pub model: Option<String>,
}

impl AgentLinkFlags {
    pub fn resolve_session(
        &self,
        cfg: &LocalConfig,
        require_explicit: bool,
    ) -> Result<Option<AgentSession>> {
        let non_empty = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };
        let env_non_empty = |key: &str| std::env::var(key).ok().and_then(|s| non_empty(Some(&s)));

        let inferred_from_env = || -> Option<(&'static str, String)> {
            if let Some(id) = env_non_empty("CODEX_THREAD_ID") {
                return Some(("codex", id));
            }
            if let Some(id) = env_non_empty("CLAUDE_SESSION_ID") {
                return Some(("claude", id));
            }
            if let Some(id) = env_non_empty("GROK_SESSION_ID") {
                return Some(("grok", id));
            }
            None
        };

        let explicit_agent = non_empty(self.agent.as_deref());
        let explicit_session = non_empty(self.session.as_deref());
        let explicit_flag_given = explicit_agent.is_some() || explicit_session.is_some();

        let env_pair = inferred_from_env();
        let agent = explicit_agent
            .or_else(|| env_non_empty("YATD_AGENT"))
            .or_else(|| env_pair.as_ref().map(|(a, _)| (*a).to_string()));
        let session = explicit_session
            .or_else(|| env_non_empty("YATD_SESSION_ID"))
            .or_else(|| env_pair.map(|(_, id)| id));

        if (require_explicit || explicit_flag_given) && (agent.is_none() || session.is_none()) {
            return Err(anyhow!(
                "Both --agent and --session (or --thread) are required to link an agent session"
            ));
        }

        let (Some(agent), Some(session)) = (agent, session) else {
            return Ok(None);
        };

        let machine = non_empty(self.machine.as_deref()).or_else(|| resolve_machine_name(cfg));
        let model = non_empty(self.model.as_deref()).or_else(|| env_non_empty("YATD_MODEL"));
        Ok(AgentSession::normalized(
            &agent,
            &session,
            machine.as_deref(),
            model.as_deref(),
        ))
    }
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

    #[command(flatten)]
    pub link: AgentLinkFlags,

    /// Fail instead of falling back to Global when the directory has no bound project library
    #[arg(long)]
    pub require_project: bool,

    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,

    /// Emit JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct SliceArgs {
    /// Parent task ID (short ID or UUID prefix)
    pub parent_id: String,
    /// Title of the subtask (supports @10:00, ^14:30, !h, ?review)
    pub title: Vec<String>,
    /// Initial status: open, ready, started, blocked, review, done
    #[arg(short, long)]
    pub status: Option<String>,
    /// Optional notes / confirmation details
    #[arg(short, long)]
    pub note: Option<String>,
    #[command(flatten)]
    pub link: AgentLinkFlags,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct StartArgs {
    pub id: String,
    #[command(flatten)]
    pub link: AgentLinkFlags,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct AttachArgs {
    /// Task ID (short ID, hex prefix, or full UUID)
    pub id: String,
    #[command(flatten)]
    pub link: AgentLinkFlags,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct DetachArgs {
    /// Task ID (short ID, hex prefix, or full UUID)
    pub id: String,
    /// Detach entries matching this conversation or thread ID
    #[arg(long, visible_alias = "thread")]
    pub session: Option<String>,
    /// Detach entries matching this agent name
    #[arg(long)]
    pub agent: Option<String>,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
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
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct TaskIdArgs {
    pub id: String,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct NoteArgs {
    pub id: String,
    pub note: Vec<String>,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ShowArgs {
    /// Task ID (short ID, hex prefix, or full UUID)
    pub id: String,
    /// Sync with Notion before reading
    #[arg(long)]
    pub sync: bool,
    /// Machine-readable JSON output
    #[arg(long)]
    pub json: bool,
    /// Bypass daemon and read local cache directly
    #[arg(long)]
    pub no_daemon: bool,
}

#[derive(Args, Debug)]
pub struct EditArgs {
    /// Task ID (short ID, hex prefix, or full UUID)
    pub id: String,
    /// New task title
    #[arg(long)]
    pub title: Option<String>,
    /// New status: open, ready, started, blocked, review, done
    #[arg(long)]
    pub status: Option<String>,
    /// New priority: high, medium, low, or none
    #[arg(long)]
    pub priority: Option<String>,
    /// Horizon: daily or long-term
    #[arg(long)]
    pub horizon: Option<String>,
    /// Due date (YYYY-MM-DD) or "none" to clear
    #[arg(long)]
    pub due: Option<String>,
    /// Set notes text
    #[arg(long)]
    pub note: Option<String>,
    /// Clear notes text
    #[arg(long)]
    pub clear_note: bool,
    /// Parent Long-term task ID or "none" to clear
    #[arg(long)]
    pub parent: Option<String>,
    /// Flush change to Notion before exiting (also enabled by YATD_WAIT=1)
    #[arg(short, long)]
    pub wait: bool,
    /// Emit JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ResumeArgs {
    /// Task ID (short ID, hex prefix, or full UUID)
    pub id: String,
    /// Filter to a specific agent name if multiple sessions are linked
    #[arg(long)]
    pub agent: Option<String>,
    /// Filter to a specific session/thread/conversation ID (exact or prefix)
    #[arg(long, visible_alias = "thread")]
    pub session: Option<String>,
    /// Pick the 1-based session index directly when multiple sessions are linked
    #[arg(long)]
    pub index: Option<usize>,
    /// Sync with Notion before looking up the task
    #[arg(long)]
    pub sync: bool,
    /// Bypass daemon and read local cache directly
    #[arg(long)]
    pub no_daemon: bool,
    /// Print the resolved agent resume command without executing it
    #[arg(long, visible_alias = "dry-run")]
    pub print: bool,
    /// Extra trailing arguments passed through to the agent CLI (after `--`)
    #[arg(last = true)]
    pub extra_args: Vec<String>,
}

impl ResumeArgs {
    pub fn from_task_id(id: String) -> Self {
        Self {
            id,
            agent: None,
            session: None,
            index: None,
            sync: false,
            no_daemon: false,
            print: false,
            extra_args: Vec::new(),
        }
    }
}

#[derive(Args, Debug)]
pub struct ContextArgs {
    /// Sync with Notion before checking project bindings
    #[arg(long)]
    pub sync: bool,
    /// Machine-readable JSON output for agents
    #[arg(long)]
    pub json: bool,
    /// Bypass daemon and read local cache directly
    #[arg(long)]
    pub no_daemon: bool,
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Show current local configuration (tokens are masked)
    Show {
        #[arg(long)]
        json: bool,
    },
    /// Update local daemon/planner configuration
    Set {
        /// Background sync poll interval in seconds (minimum 5)
        #[arg(long)]
        poll_seconds: Option<u64>,
        /// Logical day start hour (0-23)
        #[arg(long)]
        day_start_hour: Option<i32>,
        /// Override local machine name (use "auto" to reset to OS hostname)
        #[arg(long)]
        machine: Option<String>,
        /// Control when agents auto-sync tasks: "bound-project" or "all"
        #[arg(long)]
        agent_sync: Option<String>,
    },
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
    agent_sessions: &'a [AgentSession],
    child_done: usize,
    child_total: usize,
}

pub async fn get_snapshot(no_daemon: bool) -> Result<StoreSnapshot> {
    get_snapshot_with_sync(no_daemon, false).await
}

pub async fn get_snapshot_with_sync(no_daemon: bool, sync_first: bool) -> Result<StoreSnapshot> {
    if sync_first {
        if no_daemon {
            return Err(anyhow!("--sync and --no-daemon cannot be combined"));
        }
        let client = DaemonClient::default_dir();
        client.ensure_running().await?;
        return match client.request(&RpcRequest::Sync { force_full: false }).await? {
            RpcMessage::Ok { snapshot: Some(s), .. } => Ok(s),
            RpcMessage::Err { error } => Err(anyhow!(error)),
            _ => Err(anyhow!("Daemon did not return a synced snapshot")),
        };
    }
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
    Ok(LocalStore::load_readonly(&data_dir())?.snapshot)
}

async fn maybe_flush_after_write(client: &DaemonClient, wait: bool) -> Result<()> {
    let env_wait = std::env::var("YATD_WAIT").ok().as_deref() == Some("1");
    if !(wait || env_wait) {
        return Ok(());
    }
    match client.request(&RpcRequest::Flush).await? {
        RpcMessage::Ok { .. } => Ok(()),
        RpcMessage::Err { error } => Err(anyhow!(error)),
        _ => Ok(()),
    }
}

pub async fn cmd_ls(args: LsArgs) -> Result<()> {
    let snapshot = get_snapshot_with_sync(args.no_daemon, args.sync).await?;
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

    let all_tasks: Vec<TodoTask> = if args.done || args.duplicates {
        snapshot
            .open
            .iter()
            .chain(snapshot.done_today.iter())
            .cloned()
            .collect()
    } else {
        snapshot.open.clone()
    };

    let all_display_ids: HashMap<String, String> = all_tasks
        .iter()
        .map(|t| (t.id.clone(), t.display_id()))
        .collect();
    let progress = planner.child_progress(&all_tasks);
    let scoped: Vec<TodoTask> = all_tasks
        .into_iter()
        .filter(|t| {
            if args.all || scope_ids.is_empty() {
                return true;
            }
            match t.project_id.as_deref() {
                Some(pid) if !pid.is_empty() => scope_ids.contains(pid),
                _ => true,
            }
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
                if !(t.status.needs_attention() || overdue) {
                    return false;
                }
            }
            if let Some(ref ag) = args.agent {
                if !t
                    .agent_sessions
                    .iter()
                    .any(|s| s.agent.eq_ignore_ascii_case(ag.trim()))
                {
                    return false;
                }
            }
            if let Some(ref m) = args.machine {
                if !t.agent_sessions.iter().any(|s| {
                    s.machine
                        .as_deref()
                        .is_some_and(|sm| sm.eq_ignore_ascii_case(m.trim()))
                }) {
                    return false;
                }
            }
            true
        })
        .collect();

    let mut ordered: Vec<&TodoTask> = Vec::new();
    if args.duplicates {
        ordered.extend(scoped.iter().filter(|task| scoped.iter().any(|other| {
            task.id != other.id && task.same_creation_scope(other)
        })));
        ordered.sort_by(|a, b| a.project_id.cmp(&b.project_id)
            .then(a.title.cmp(&b.title)).then(a.created_time.cmp(&b.created_time)));
    } else {
        if !args.long_term {
            ordered.extend(planner.ranked_daily(&scoped, now));
        }
        if !args.daily {
            ordered.extend(planner.ranked_long_term(&scoped));
        }
        if args.done {
            ordered.extend(scoped.iter().filter(|t| t.done));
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
                    agent_sessions: &t.agent_sessions,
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

    let ordered_ids: HashSet<&str> = ordered.iter().map(|t| t.id.as_str()).collect();
    let mut children_by_parent: HashMap<&str, Vec<&TodoTask>> = HashMap::new();
    for t in &ordered {
        if let Some(ref pid) = t.parent_id {
            if pid != &t.id && ordered_ids.contains(pid.as_str()) {
                children_by_parent.entry(pid.as_str()).or_default().push(*t);
            }
        }
    }

    let print_row = |t: &TodoTask, indent: &str, parent_tag: &str| {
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
        let agent_tag = format_agent_summary(t);
        let mark = if t.done { "✓" } else { "○" };
        println!(
            "{indent}{mark} {:<8} [{hz}] {:<7} {pri} {:<12} {}{prog}{parent_tag}{agent_tag}",
            t.display_id(),
            t.status.as_str(),
            proj,
            t.title
        );
    };

    let mut printed: HashSet<&str> = HashSet::new();
    for t in &ordered {
        let has_visible_parent = t
            .parent_id
            .as_deref()
            .is_some_and(|pid| pid != t.id && ordered_ids.contains(pid));
        if has_visible_parent || !printed.insert(t.id.as_str()) {
            continue;
        }
        let parent_tag = t
            .parent_id
            .as_deref()
            .and_then(|pid| all_display_ids.get(pid))
            .map(|sid| format!(" [↳ {sid}]"))
            .unwrap_or_default();
        print_row(t, "", &parent_tag);
        if let Some(children) = children_by_parent.get(t.id.as_str()) {
            for child in children {
                if printed.insert(child.id.as_str()) {
                    print_row(child, "  └─ ", "");
                }
            }
        }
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
        let store = LocalStore::from_snapshot(snapshot.clone());
        let resolved_pid = store
            .find_task_by_ref(pid)
            .map(|t| t.id)
            .unwrap_or_else(|| pid.clone());
        draft.parent_id = Some(resolved_pid);
    }
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let session = args.link.resolve_session(&cfg, false)?;
    let has_agent_session = session.is_some();
    if let Some(sess) = session {
        draft.upsert_agent_session(sess);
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

    let agent_sync_scope = resolve_agent_sync_scope(&cfg);
    if should_block_unbound_add(
        agent_sync_scope,
        args.require_project,
        draft.project_id.is_some(),
        has_agent_session,
    ) {
        return Err(anyhow!(
            "No YATD project library is associated with the current directory (agentSyncScope=bound-project). Skip automatic task creation, bind this repo with `yatd projects bind-repo`, or pass -g / -P / -p <project> explicitly."
        ));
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
            maybe_flush_after_write(&client, args.wait).await?;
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
        return Err(anyhow!("Provide a title for the subtask"));
    }
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let session = args.link.resolve_session(&cfg, false)?;
    let status = match args.status {
        Some(ref raw) => Some(TaskStatus::from_str_opt(raw).ok_or_else(|| {
            anyhow!(
                "Invalid status `{raw}` (expected open|ready|started|blocked|review|done)"
            )
        })?),
        None => None,
    };
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::SliceTask {
            parent_id: args.parent_id,
            title,
            status,
            notes: args.note,
            session,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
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

    let store = LocalStore::from_snapshot(snapshot);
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
            maybe_flush_after_write(&client, args.wait).await?;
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
    let store = LocalStore::from_snapshot(snapshot);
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
            maybe_flush_after_write(&client, args.wait).await?;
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
            maybe_flush_after_write(&client, args.wait).await?;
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
            maybe_flush_after_write(&client, args.wait).await?;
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

pub async fn cmd_start(args: StartArgs) -> Result<()> {
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let session = args.link.resolve_session(&cfg, false)?;
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::StartTask {
            task_id: args.id,
            session,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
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

pub async fn cmd_attach(args: AttachArgs) -> Result<()> {
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let session = args
        .link
        .resolve_session(&cfg, true)?
        .ok_or_else(|| anyhow!("Both --agent and --session (or --thread) are required"))?;
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::AttachAgent {
            task_id: args.id,
            session,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!(
                    "Attached session to [{}] {} ({} linked)",
                    t.display_id(),
                    t.title,
                    t.agent_sessions.len()
                );
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_detach(args: DetachArgs) -> Result<()> {
    let has_sid = args.session.as_deref().is_some_and(|s| !s.trim().is_empty());
    let has_ag = args.agent.as_deref().is_some_and(|s| !s.trim().is_empty());
    if !has_sid && !has_ag {
        return Err(anyhow!("Specify --session (or --thread) and/or --agent"));
    }
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::DetachAgent {
            task_id: args.id,
            session_id: args.session,
            agent: args.agent,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!(
                    "Detached matching session(s) from [{}] ({} remaining)",
                    t.display_id(),
                    t.agent_sessions.len()
                );
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_rm(args: TaskIdArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::TrashTask { task_id: args.id })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Trashed [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_carry_over(args: TaskIdArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    match client
        .request(&RpcRequest::CarryOver { task_id: args.id })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Carried over [{}] {}", t.display_id(), t.title);
            }
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

pub async fn cmd_show(args: ShowArgs) -> Result<()> {
    let snapshot = get_snapshot_with_sync(args.no_daemon, args.sync).await?;
    let store = LocalStore::from_snapshot(snapshot.clone());
    let task = store
        .find_task_by_ref(&args.id)
        .ok_or_else(|| anyhow!("Task not found: {}", args.id))?;

    let project = task
        .project_id
        .as_deref()
        .and_then(|pid| snapshot.settings.projects.iter().find(|p| p.data_source_id == pid))
        .cloned();
    let parent = task
        .parent_id
        .as_deref()
        .and_then(|pid| store.find_task_by_ref(pid));
    let children: Vec<TodoTask> = snapshot
        .open
        .iter()
        .chain(snapshot.done_today.iter())
        .filter(|t| t.parent_id.as_deref() == Some(task.id.as_str()))
        .cloned()
        .collect();

    if args.json {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ShowJson {
            task: TodoTask,
            project: Option<Project>,
            parent: Option<TodoTask>,
            children: Vec<TodoTask>,
        }
        let out = ShowJson {
            task,
            project,
            parent,
            children,
        };
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!("[{}] {}", task.display_id(), task.title);
    println!("ID:       {}", task.id);
    println!(
        "Project:  {}",
        project.as_ref().map(|p| p.name.as_str()).unwrap_or("Tasks")
    );
    println!("Horizon:  {}", task.horizon.as_str());
    println!("Status:   {}", task.status.as_str());
    println!("Done:     {}", task.done);
    if let Some(pri) = task.priority {
        println!("Priority: {}", pri.as_str());
    }
    if let Some(ref d) = task.date {
        println!(
            "Date:     {}",
            yatd_core::coding::format_date_string(d.start, d.has_time)
        );
    }
    if let Some(ps) = task.planned_start {
        println!("Planned:  {}", format_time_short(ps));
    }
    if let Some(sa) = task.started_at {
        println!("Started:  {}", sa.with_timezone(&Local).format("%Y-%m-%d %H:%M"));
    }
    if let Some(fa) = task.finished_at {
        println!("Finished: {}", fa.with_timezone(&Local).format("%Y-%m-%d %H:%M"));
    }
    if let Some(ref p) = parent {
        println!("Parent:   [{}] {}", p.display_id(), p.title);
    }
    if !children.is_empty() {
        let done_c = children.iter().filter(|c| c.done).count();
        println!("Slices:   {done_c}/{}", children.len());
        for c in &children {
            let mark = if c.done { "✓" } else { "○" };
            println!("  {mark} [{}] {} ({})", c.display_id(), c.title, c.status.as_str());
        }
    }
    if !task.agent_sessions.is_empty() {
        println!("Agents:   {}", task.agent_sessions.len());
        for s in &task.agent_sessions {
            let mut details = vec![format!("agent={}", s.agent), format!("session={}", s.session_id)];
            if let Some(ref model) = s.model {
                details.push(format!("model={model}"));
            }
            if let Some(ref machine) = s.machine {
                details.push(format!("machine={machine}"));
            }
            println!("  • {}", details.join("  "));
        }
    }
    if let Some(ref notes) = task.notes {
        println!("Notes:    {notes}");
    }
    if let Some(ref url) = task.url {
        println!("URL:      {url}");
    }
    Ok(())
}

pub async fn cmd_edit(args: EditArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;
    let snapshot = match client.request(&RpcRequest::Snapshot).await? {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => s,
        _ => return Err(anyhow!("Could not read snapshot from daemon")),
    };
    let store = LocalStore::from_snapshot(snapshot);
    let task = store
        .find_task_by_ref(&args.id)
        .ok_or_else(|| anyhow!("Task not found: {}", args.id))?;

    let mut changes = Vec::new();

    if let Some(ref title) = args.title {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Title cannot be empty"));
        }
        changes.push(TaskChange::Title(trimmed.to_string()));
    }
    if let Some(ref st_str) = args.status {
        let st = TaskStatus::from_str_opt(st_str).ok_or_else(|| {
            anyhow!("Invalid status `{st_str}` (expected open|ready|started|blocked|review|done)")
        })?;
        changes.extend(task.status_changes(st, Utc::now()));
    }
    if let Some(ref pri_str) = args.priority {
        if pri_str.trim().eq_ignore_ascii_case("none") {
            changes.push(TaskChange::Priority(None));
        } else {
            let pri = Priority::from_str_loose(pri_str).ok_or_else(|| {
                anyhow!("Invalid priority `{pri_str}` (expected high|medium|low|none)")
            })?;
            changes.push(TaskChange::Priority(Some(pri)));
        }
    }
    if let Some(ref hz_str) = args.horizon {
        let hz = Horizon::from_str_opt(hz_str)
            .ok_or_else(|| anyhow!("Invalid horizon `{hz_str}` (expected daily|long-term)"))?;
        changes.push(TaskChange::Horizon(hz));
        if hz == Horizon::LongTerm && args.due.is_none() {
            changes.push(TaskChange::Date(None));
        }
    }
    if let Some(ref due_str) = args.due {
        if due_str.trim().eq_ignore_ascii_case("none") {
            changes.push(TaskChange::Date(None));
        } else {
            let day = NaiveDate::parse_from_str(due_str.trim(), "%Y-%m-%d")
                .map_err(|_| anyhow!("Invalid --due date `{due_str}` (expected YYYY-MM-DD or none)"))?;
            changes.push(TaskChange::Date(Some(TaskDate::all_day_local(day))));
        }
    }
    if args.clear_note {
        changes.push(TaskChange::Notes(None));
    } else if let Some(ref note) = args.note {
        let val = if note.trim().is_empty() {
            None
        } else {
            Some(note.clone())
        };
        changes.push(TaskChange::Notes(val));
    }
    if let Some(ref parent_str) = args.parent {
        if parent_str.trim().eq_ignore_ascii_case("none") {
            changes.push(TaskChange::ParentId(None));
        } else {
            let resolved = store
                .find_task_by_ref(parent_str)
                .map(|t| t.id)
                .unwrap_or_else(|| parent_str.clone());
            changes.push(TaskChange::ParentId(Some(resolved)));
        }
    }

    if changes.is_empty() {
        return Err(anyhow!("No fields specified to edit (see `yatd edit --help`)"));
    }

    match client
        .request(&RpcRequest::UpdateTask {
            task_id: task.id,
            changes,
        })
        .await?
    {
        RpcMessage::Ok { task: Some(t), .. } => {
            maybe_flush_after_write(&client, args.wait).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("Updated [{}] {}", t.display_id(), t.title);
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
            let pk = match kind.as_deref() {
                Some("global") => ProjectKind::Global,
                Some("personal") => ProjectKind::Personal,
                _ => ProjectKind::Project,
            };
            let client = DaemonClient::default_dir();
            if client.request(&RpcRequest::Ping).await.is_ok() {
                match client
                    .request(&RpcRequest::CreateProject {
                        name: name.clone(),
                        kind: Some(pk),
                    })
                    .await?
                {
                    RpcMessage::Ok {
                        snapshot: Some(snap),
                        ..
                    } => {
                        let created_id = snap
                            .settings
                            .projects
                            .iter()
                            .rev()
                            .find(|p| p.name.eq_ignore_ascii_case(&name))
                            .map(|p| p.data_source_id.as_str())
                            .unwrap_or("-");
                        println!("Created project `{name}` ({created_id})");
                        return Ok(());
                    }
                    RpcMessage::Err { error } => return Err(anyhow!(error)),
                    _ => {}
                }
            }
            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let _store_lock = crate::ipc::lock_offline_store(&data_dir())?;
            let mut store = LocalStore::load(&data_dir())?;
            let engine = SyncEngine::new(Arc::clone(&transport));
            engine.ensure_initialized(&mut store).await?;
            let root = engine.resolve_root_page_id(&mut store).await?;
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

            let client = DaemonClient::default_dir();
            if client.request(&RpcRequest::Ping).await.is_ok() {
                match client
                    .request(&RpcRequest::BindRepo {
                        project: project.clone(),
                        remote: remote.clone(),
                        repo_name: repo.repo_name.clone(),
                    })
                    .await?
                {
                    RpcMessage::Ok {
                        message: Some(bound_name),
                        ..
                    } => {
                        println!("Bound `{remote}` -> `{bound_name}`");
                        return Ok(());
                    }
                    RpcMessage::Err { error } => return Err(anyhow!(error)),
                    _ => {}
                }
            }

            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let _store_lock = crate::ipc::lock_offline_store(&data_dir())?;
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
            let client = DaemonClient::default_dir();
            if client.request(&RpcRequest::Ping).await.is_ok() {
                match client.request(&RpcRequest::InitLists).await? {
                    RpcMessage::Ok { .. } => {
                        println!("Initialized Global and Personal lists.");
                        return Ok(());
                    }
                    RpcMessage::Err { error } => return Err(anyhow!(error)),
                    _ => {}
                }
            }
            let cfg = LocalConfig::load(&config_dir())?;
            let transport = build_transport(&cfg)
                .ok_or_else(|| anyhow!("No Notion credentials configured."))?;
            let _store_lock = crate::ipc::lock_offline_store(&data_dir())?;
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

pub async fn cmd_config(cmd: ConfigCommand) -> Result<()> {
    let dir = config_dir();
    match cmd {
        ConfigCommand::Show { json } => {
            let cfg = LocalConfig::load(&dir)?;
            let auth_mode = match resolve_auth(&cfg) {
                Some(ResolvedAuth::Token(_)) => "token",
                Some(ResolvedAuth::NtnCli(_)) => "ntn",
                None => "none",
            };
            let resolved_machine = resolve_machine_name(&cfg);
            let agent_sync_scope = resolve_agent_sync_scope(&cfg);
            if json {
                let payload = serde_json::json!({
                    "configDir": dir.display().to_string(),
                    "connection": cfg.connection,
                    "authMode": auth_mode,
                    "maskedToken": cfg.masked_token(),
                    "pollSeconds": cfg.poll_seconds,
                    "dayStartHour": cfg.day_start_hour,
                    "machineName": cfg.machine_name,
                    "resolvedMachine": resolved_machine,
                    "agentSyncScope": agent_sync_scope,
                    "configuredAgentSyncScope": cfg.agent_sync_scope,
                    "rootPageId": cfg.root_page_id,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!("Config dir:     {}", dir.display());
                println!("Auth mode:      {auth_mode}");
                if let Some(masked) = cfg.masked_token() {
                    println!("Saved token:    {masked}");
                }
                println!("Poll seconds:   {}s", cfg.poll_seconds);
                println!("Day start hour: {:02}:00", cfg.day_start_hour);
                let machine_display = match (&cfg.machine_name, &resolved_machine) {
                    (Some(ov), _) => format!("{ov} (override)"),
                    (None, Some(auto)) => format!("{auto} (hostname)"),
                    (None, None) => "-".into(),
                };
                println!("Machine:        {machine_display}");
                println!("Agent sync:     {}", agent_sync_scope.as_str());
                if let Some(ref root) = cfg.root_page_id {
                    println!("Root page ID:   {root}");
                }
            }
        }
        ConfigCommand::Set {
            poll_seconds,
            day_start_hour,
            machine,
            agent_sync,
        } => {
            if poll_seconds.is_none()
                && day_start_hour.is_none()
                && machine.is_none()
                && agent_sync.is_none()
            {
                return Err(anyhow!(
                    "Specify --poll-seconds, --day-start-hour, --machine, and/or --agent-sync"
                ));
            }
            if let Some(dsh) = day_start_hour {
                if !(0..=23).contains(&dsh) {
                    return Err(anyhow!("--day-start-hour must be between 0 and 23"));
                }
            }
            let parsed_agent_sync = match agent_sync {
                Some(ref raw) => Some(AgentSyncScope::from_str_opt(raw).ok_or_else(|| {
                    anyhow!("Invalid --agent-sync `{raw}` (expected bound-project or all)")
                })?),
                None => None,
            };
            let client = DaemonClient::default_dir();
            if client.request(&RpcRequest::Ping).await.is_ok() {
                match client
                    .request(&RpcRequest::SetConfig {
                        poll_seconds,
                        day_start_hour,
                        machine_name: machine.clone(),
                        agent_sync_scope: parsed_agent_sync,
                    })
                    .await?
                {
                    RpcMessage::Ok { .. } => {
                        let cfg = LocalConfig::load(&dir)?;
                        println!(
                            "Updated config (poll_seconds={}s, day_start_hour={:02}:00, machine={}, agent_sync={})",
                            cfg.poll_seconds,
                            cfg.day_start_hour,
                            resolve_machine_name(&cfg).as_deref().unwrap_or("-"),
                            resolve_agent_sync_scope(&cfg).as_str(),
                        );
                        return Ok(());
                    }
                    RpcMessage::Err { error } => return Err(anyhow!(error)),
                    _ => {}
                }
            }
            let mut cfg = LocalConfig::load(&dir)?;
            if let Some(ps) = poll_seconds {
                cfg.poll_seconds = ps.max(5);
            }
            if let Some(dsh) = day_start_hour {
                cfg.day_start_hour = dsh;
            }
            if let Some(ref m) = machine {
                let trimmed = m.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                    cfg.machine_name = None;
                } else {
                    cfg.machine_name = Some(trimmed.to_string());
                }
            }
            if let Some(scope) = parsed_agent_sync {
                cfg.agent_sync_scope = scope;
            }
            cfg.save(&dir)?;
            println!(
                "Updated config (poll_seconds={}s, day_start_hour={:02}:00, machine={}, agent_sync={})",
                cfg.poll_seconds,
                cfg.day_start_hour,
                resolve_machine_name(&cfg).as_deref().unwrap_or("-"),
                resolve_agent_sync_scope(&cfg).as_str(),
            );
        }
    }
    Ok(())
}

pub fn should_block_unbound_add(
    scope: AgentSyncScope,
    require_project: bool,
    has_resolved_target: bool,
    has_agent_session: bool,
) -> bool {
    if has_resolved_target {
        return false;
    }
    require_project || (scope == AgentSyncScope::BoundProject && has_agent_session)
}

pub async fn cmd_context(args: ContextArgs) -> Result<()> {
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let agent_sync_scope = resolve_agent_sync_scope(&cfg);
    let snapshot = get_snapshot_with_sync(args.no_daemon, args.sync).await?;

    let cwd = std::env::current_dir()?;
    let repo = detect_repo(&cwd);
    let matched_project = repo
        .as_ref()
        .and_then(|r| match_project_for_repo(r, &snapshot.settings.projects))
        .cloned();

    let has_project_library = matched_project.is_some();
    let should_auto_sync = match agent_sync_scope {
        AgentSyncScope::All => true,
        AgentSyncScope::BoundProject => has_project_library,
    };

    let reason = if let Some(ref proj) = matched_project {
        format!("Current directory is bound to YATD project `{}`.", proj.name)
    } else if agent_sync_scope == AgentSyncScope::BoundProject {
        if repo.is_some() {
            "Git repository is not bound to any YATD project library and agentSyncScope=bound-project.".into()
        } else {
            "Current directory is outside any bound git repository and agentSyncScope=bound-project.".into()
        }
    } else {
        "No bound project library found; agentSyncScope=all allows fallback to Global.".into()
    };

    if args.json {
        let payload = serde_json::json!({
            "cwd": cwd.display().to_string(),
            "repo": repo.as_ref().map(|r| serde_json::json!({
                "root": r.root.display().to_string(),
                "name": r.repo_name,
                "remote": r.remote_slug,
            })),
            "project": matched_project.as_ref().map(|p| serde_json::json!({
                "dataSourceID": p.data_source_id,
                "name": p.name,
                "shortKey": p.short_key,
            })),
            "hasProjectLibrary": has_project_library,
            "agentSyncScope": agent_sync_scope,
            "shouldAutoSync": should_auto_sync,
            "reason": reason,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("CWD:                {}", cwd.display());
        if let Some(ref r) = repo {
            println!(
                "Repo:               {} ({})",
                r.repo_name,
                r.remote_slug.as_deref().unwrap_or("no origin remote")
            );
        } else {
            println!("Repo:               none");
        }
        println!(
            "Bound project:      {}",
            matched_project
                .as_ref()
                .map(|p| format!("{} ({})", p.name, p.data_source_id))
                .unwrap_or_else(|| "none".into())
        );
        println!("Agent sync scope:   {}", agent_sync_scope.as_str());
        println!("Should auto-sync:   {should_auto_sync}");
        println!("Note:               {reason}");
    }
    Ok(())
}

fn format_agent_summary(task: &TodoTask) -> String {
    if task.agent_sessions.is_empty() {
        return String::new();
    }
    let agents = task.unique_agents();
    let machines = task.unique_machines();
    let agent_part = if agents.len() > 2 {
        format!("{},+{}", agents[0], agents.len() - 1)
    } else {
        agents.join(",")
    };
    if machines.is_empty() {
        format!(" [{agent_part}]")
    } else {
        let machine_part = if machines.len() > 1 {
            format!("{}+{}", machines[0], machines.len() - 1)
        } else {
            machines[0].clone()
        };
        format!(" [{agent_part}@{machine_part}]")
    }
}

pub fn format_time_short(dt: chrono::DateTime<Utc>) -> String {
    dt.with_timezone(&Local).format("%H:%M").to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl ResumeCommand {
    pub fn display_line(&self) -> String {
        let mut parts = Vec::with_capacity(1 + self.args.len());
        parts.push(shell_quote(&self.program));
        for a in &self.args {
            parts.push(shell_quote(a));
        }
        parts.join(" ")
    }
}

fn shell_quote(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\' | '$' | '`'))
    {
        format!("'{}'", arg.replace('\'', "'\\''"))
    } else {
        arg.to_string()
    }
}

fn canonical_agent_family(agent: &str) -> &'static str {
    match agent.trim().to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" => "codex",
        "agy" | "agy-cli" | "antigravity" | "antigravity-cli" | "antigravity-ide" => "agy",
        "grok" | "grok-cli" | "grok-build" => "grok",
        "claude" | "claude-code" | "claude-cli" => "claude",
        _ => "",
    }
}

pub fn build_resume_command(session: &AgentSession, extra_args: &[String]) -> Result<ResumeCommand> {
    let sid = session.session_id.trim();
    if sid.is_empty() {
        return Err(anyhow!(
            "Linked agent `{}` entry has an empty sessionId",
            session.agent
        ));
    }
    let family = canonical_agent_family(&session.agent);
    let (program, mut args) = match family {
        "codex" => ("codex", vec!["resume".to_string(), sid.to_string()]),
        "agy" => ("agy", vec!["--resume".to_string(), sid.to_string()]),
        "grok" => ("grok", vec!["--resume".to_string(), sid.to_string()]),
        "claude" => ("claude", vec!["--resume".to_string(), sid.to_string()]),
        _ => {
            return Err(anyhow!(
                "Unsupported agent `{}` for `yatd resume` (session `{sid}`). Supported agents: codex, agy / antigravity, grok, claude.",
                session.agent
            ));
        }
    };
    args.extend(extra_args.iter().cloned());
    Ok(ResumeCommand {
        program: program.to_string(),
        args,
    })
}

pub fn filter_resume_sessions<'a>(
    sessions: &'a [AgentSession],
    agent: Option<&str>,
    session: Option<&str>,
) -> Vec<&'a AgentSession> {
    let agent_filter = agent.map(str::trim).filter(|s| !s.is_empty());
    let session_filter = session.map(str::trim).filter(|s| !s.is_empty());

    sessions
        .iter()
        .filter(|s| {
            let agent_ok = agent_filter.is_none_or(|af| {
                if s.agent.eq_ignore_ascii_case(af) {
                    return true;
                }
                let wanted_family = canonical_agent_family(af);
                !wanted_family.is_empty() && wanted_family == canonical_agent_family(&s.agent)
            });
            let session_ok = session_filter.is_none_or(|sf| {
                let sl = s.session_id.to_ascii_lowercase();
                let fl = sf.to_ascii_lowercase();
                sl == fl || sl.starts_with(&fl)
            });
            agent_ok && session_ok
        })
        .collect()
}

pub fn default_session_index(sessions: &[&AgentSession], current_machine: Option<&str>) -> usize {
    if let Some(cur) = current_machine.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(pos) = sessions.iter().rposition(|s| {
            s.machine
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(cur))
        }) {
            return pos;
        }
    }
    sessions.len().saturating_sub(1)
}

fn resolve_agent_executable(program: &str) -> PathBuf {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    let mut fallbacks = Vec::new();
    if let Some(home) = dirs::home_dir() {
        fallbacks.push(home.join(".local/bin").join(program));
        fallbacks.push(home.join(".grok/bin").join(program));
    }
    fallbacks.push(PathBuf::from("/opt/homebrew/bin").join(program));
    fallbacks.push(PathBuf::from("/usr/local/bin").join(program));

    if let Some(found) = fallbacks.into_iter().find(|p| p.is_file()) {
        return found;
    }

    PathBuf::from(program)
}

fn format_session_choice(idx: usize, s: &AgentSession, current_machine: Option<&str>, is_default: bool) -> String {
    let mut parts = vec![s.agent.clone()];
    if let Some(ref model) = s.model {
        parts.push(model.clone());
    }
    if let Some(ref machine) = s.machine {
        let on_here = current_machine.is_some_and(|cm| machine.eq_ignore_ascii_case(cm));
        if on_here {
            parts.push(format!("{machine} (this machine)"));
        } else {
            parts.push(machine.clone());
        }
    }
    let marker = if is_default { " [default]" } else { "" };
    format!("  [{}] {}  ({}){marker}", idx + 1, parts.join(" · "), s.session_id)
}

pub async fn cmd_resume(args: ResumeArgs) -> Result<()> {
    let cfg = LocalConfig::load(&config_dir()).unwrap_or_default();
    let current_machine = resolve_machine_name(&cfg);

    let snapshot = get_snapshot_with_sync(args.no_daemon, args.sync).await?;
    let mut task = LocalStore::from_snapshot(snapshot).find_task_by_ref(&args.id);
    if task.is_none() && !args.sync && !args.no_daemon {
        if let Ok(fresh) = get_snapshot_with_sync(false, true).await {
            task = LocalStore::from_snapshot(fresh).find_task_by_ref(&args.id);
        }
    }
    let task = task.ok_or_else(|| anyhow!("Task not found: {}", args.id))?;

    if task.agent_sessions.is_empty() {
        return Err(anyhow!(
            "No agent session linked to [{}] {}. Attach one first with `yatd attach {} --agent <codex|antigravity-cli|grok|claude> --session <id> --wait --json`.",
            task.display_id(),
            task.title,
            task.display_id(),
        ));
    }

    let filtered = filter_resume_sessions(
        &task.agent_sessions,
        args.agent.as_deref(),
        args.session.as_deref(),
    );
    if filtered.is_empty() {
        let available = task
            .agent_sessions
            .iter()
            .enumerate()
            .map(|(i, s)| format_session_choice(i, s, current_machine.as_deref(), false))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(anyhow!(
            "No linked session on [{}] {} matched your filter.\nAvailable sessions:\n{available}",
            task.display_id(),
            task.title
        ));
    }

    let chosen: &AgentSession = if let Some(idx) = args.index {
        if idx == 0 || idx > filtered.len() {
            return Err(anyhow!(
                "--index {idx} is out of range (1..={} matching session(s) on [{}])",
                filtered.len(),
                task.display_id()
            ));
        }
        filtered[idx - 1]
    } else if filtered.len() == 1 {
        filtered[0]
    } else {
        let default_idx = default_session_index(&filtered, current_machine.as_deref());
        let same_machine_indices: Vec<usize> = current_machine
            .as_deref()
            .map(|cm| {
                filtered
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.machine.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(cm)))
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default();

        if std::io::stdin().is_terminal() && !args.print {
            eprintln!("Multiple agent sessions linked to [{}] {}:", task.display_id(), task.title);
            for (i, s) in filtered.iter().enumerate() {
                eprintln!(
                    "{}",
                    format_session_choice(i, s, current_machine.as_deref(), i == default_idx)
                );
            }
            eprint!("Select session [1-{}] (default {}): ", filtered.len(), default_idx + 1);
            let _ = std::io::stderr().flush();
            let mut input = String::new();
            std::io::stdin().read_line(&mut input)?;
            let trimmed = input.trim();
            if trimmed.is_empty() {
                filtered[default_idx]
            } else {
                let parsed: usize = trimmed.parse().map_err(|_| {
                    anyhow!("Invalid selection `{trimmed}` (expected number 1..={})", filtered.len())
                })?;
                if parsed == 0 || parsed > filtered.len() {
                    return Err(anyhow!(
                        "Selection {parsed} is out of range (1..={})",
                        filtered.len()
                    ));
                }
                filtered[parsed - 1]
            }
        } else if same_machine_indices.len() == 1 {
            filtered[same_machine_indices[0]]
        } else {
            let listing = filtered
                .iter()
                .enumerate()
                .map(|(i, s)| format_session_choice(i, s, current_machine.as_deref(), i == default_idx))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(anyhow!(
                "Multiple agent sessions linked to [{}] {}. Pass --index <1-{}>, --agent <name>, or --session <id>:\n{listing}",
                task.display_id(),
                task.title,
                filtered.len(),
            ));
        }
    };

    let cmd_spec = build_resume_command(chosen, &args.extra_args)?;

    if let (Some(sess_machine), Some(cur_machine)) = (chosen.machine.as_deref(), current_machine.as_deref()) {
        if !sess_machine.eq_ignore_ascii_case(cur_machine) {
            eprintln!(
                "Note: session `{}` was recorded on `{}` (current machine: `{}`).",
                chosen.session_id, sess_machine, cur_machine
            );
        }
    }

    if args.print {
        println!("{}", cmd_spec.display_line());
        return Ok(());
    }

    let exe = resolve_agent_executable(&cmd_spec.program);
    eprintln!(
        "Resuming [{}] {} ({} · {}): {}",
        task.display_id(),
        task.title,
        chosen.agent,
        chosen.session_id,
        cmd_spec.display_line()
    );

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = ProcessCommand::new(&exe).args(&cmd_spec.args).exec();
        Err(anyhow!(
            "Failed to launch `{}` ({}): {err}",
            exe.display(),
            cmd_spec.program
        ))
    }

    #[cfg(not(unix))]
    {
        let status = ProcessCommand::new(&exe)
            .args(&cmd_spec.args)
            .status()
            .map_err(|err| anyhow!("Failed to launch `{}` ({}): {err}", exe.display(), cmd_spec.program))?;
        if !status.success() {
            std::process::exit(status.code().unwrap_or(1));
        }
        Ok(())
    }
}
