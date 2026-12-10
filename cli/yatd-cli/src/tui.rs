use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{Local, Utc};
use clap::Args;
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::ExecutableCommand;
use futures::StreamExt;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::Terminal;
use yatd_core::{
    data_dir, detect_repo, match_project_for_repo, Horizon, LocalStore, Planner, Priority, Project,
    ProjectKind, QuickAdd, StoreSnapshot, TaskChange, TaskDate, TaskStatus, TodoTask,
};

use crate::commands::resolve_project_target;
use crate::herdr::{report_pane_metadata_best_effort, HorizonArg};
use crate::ipc::{DaemonClient, RpcMessage, RpcRequest};

#[derive(Args, Debug)]
pub struct TuiArgs {
    /// Target project name, ID, or "." for current git repo
    #[arg(short, long)]
    pub project: Option<String>,

    /// Scope: ".", "global", "personal", "global,personal", "all", or project name
    #[arg(long, default_value = ".")]
    pub scope: String,

    /// Initial horizon tab: all, daily, or long-term
    #[arg(long, value_enum, default_value_t = HorizonArg::All)]
    pub horizon: HorizonArg,

    /// Compact layout for narrow Herdr split panes
    #[arg(long)]
    pub compact: bool,

    /// Show only tasks needing attention (Blocked, Review, Overdue)
    #[arg(long)]
    pub needs_me: bool,

    /// Run offline from local cache without spawning/connecting to daemon
    #[arg(long)]
    pub no_daemon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Daily = 0,
    LongTerm = 1,
    GlobalPersonal = 2,
    All = 3,
}

impl ActiveTab {
    fn titles() -> [&'static str; 4] {
        ["1 Daily", "2 Long-term", "3 Global+Personal", "4 All"]
    }

    fn from_horizon(h: HorizonArg, scope: &str) -> Self {
        let lower = scope.to_ascii_lowercase();
        if lower == "global" || lower == "personal" || lower == "global,personal" {
            return ActiveTab::GlobalPersonal;
        }
        match h {
            HorizonArg::Daily => ActiveTab::Daily,
            HorizonArg::LongTerm => ActiveTab::LongTerm,
            HorizonArg::All => {
                if lower == "all" {
                    ActiveTab::All
                } else {
                    ActiveTab::Daily
                }
            }
        }
    }

    fn next(self) -> Self {
        match self {
            ActiveTab::Daily => ActiveTab::LongTerm,
            ActiveTab::LongTerm => ActiveTab::GlobalPersonal,
            ActiveTab::GlobalPersonal => ActiveTab::All,
            ActiveTab::All => ActiveTab::Daily,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InputMode {
    Normal,
    QuickAdd,
    Slice { parent_id: String, parent_title: String },
    EditNote { task_id: String },
    EditTitle { task_id: String },
    Filter,
    ConfirmDelete { task_id: String, title: String },
    Help,
}

struct AppState {
    snapshot: StoreSnapshot,
    scope_expr: String,
    tab: ActiveTab,
    compact: bool,
    needs_me: bool,
    connected: bool,
    project_filter: Option<String>,
    filter_query: String,
    selected: usize,
    mode: InputMode,
    input_buf: String,
    status_flash: Option<String>,
    repo_project_id: Option<String>,
}

impl AppState {
    fn new(snapshot: StoreSnapshot, args: &TuiArgs, connected: bool) -> Self {
        let scope_expr = args.project.clone().unwrap_or_else(|| args.scope.clone());
        let repo_project_id = std::env::current_dir()
            .ok()
            .and_then(|cwd| detect_repo(&cwd))
            .and_then(|repo| match_project_for_repo(&repo, &snapshot.settings.projects))
            .map(|p| p.data_source_id.clone());

        Self {
            snapshot,
            scope_expr: scope_expr.clone(),
            tab: ActiveTab::from_horizon(args.horizon, &scope_expr),
            compact: args.compact,
            needs_me: args.needs_me,
            connected,
            project_filter: None,
            filter_query: String::new(),
            selected: 0,
            mode: InputMode::Normal,
            input_buf: String::new(),
            status_flash: None,
            repo_project_id,
        }
    }

    fn refresh_repo(&mut self) {
        self.repo_project_id = std::env::current_dir()
            .ok()
            .and_then(|cwd| detect_repo(&cwd))
            .and_then(|repo| match_project_for_repo(&repo, &self.snapshot.settings.projects))
            .map(|p| p.data_source_id.clone());
    }

    fn scope_project_ids(&self) -> HashSet<String> {
        if let Some(ref pf) = self.project_filter {
            let mut set = HashSet::new();
            set.insert(pf.clone());
            return set;
        }
        let projects = &self.snapshot.settings.projects;
        if self.tab == ActiveTab::GlobalPersonal {
            return projects
                .iter()
                .filter(|p| matches!(p.kind, ProjectKind::Global | ProjectKind::Personal))
                .map(|p| p.data_source_id.clone())
                .collect();
        }
        if self.tab == ActiveTab::All || self.scope_expr.eq_ignore_ascii_case("all") {
            return projects.iter().map(|p| p.data_source_id.clone()).collect();
        }

        let mut ids = HashSet::new();
        for part in self.scope_expr.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if part.eq_ignore_ascii_case("global") || part.eq_ignore_ascii_case("g") {
                for p in projects.iter().filter(|p| p.kind == ProjectKind::Global) {
                    ids.insert(p.data_source_id.clone());
                }
            } else if part.eq_ignore_ascii_case("personal") || part.eq_ignore_ascii_case("p") {
                for p in projects.iter().filter(|p| p.kind == ProjectKind::Personal) {
                    ids.insert(p.data_source_id.clone());
                }
            } else if part == "." {
                if let Some(ref rid) = self.repo_project_id {
                    ids.insert(rid.clone());
                }
            } else if let Some(p) = resolve_project_target(part, projects) {
                ids.insert(p.data_source_id.clone());
            }
        }

        if ids.is_empty() {
            for p in projects {
                ids.insert(p.data_source_id.clone());
            }
        }
        ids
    }

    fn scope_title(&self) -> String {
        if let Some(ref pf) = self.project_filter {
            if let Some(p) = self
                .snapshot
                .settings
                .projects
                .iter()
                .find(|p| &p.data_source_id == pf)
            {
                return format!("Project: {}", p.name);
            }
        }
        if self.tab == ActiveTab::GlobalPersonal {
            return "Global + Personal".into();
        }
        if self.tab == ActiveTab::All || self.scope_expr.eq_ignore_ascii_case("all") {
            return "All Projects".into();
        }
        if self.scope_expr == "." {
            if let Some(ref rid) = self.repo_project_id {
                if let Some(p) = self
                    .snapshot
                    .settings
                    .projects
                    .iter()
                    .find(|p| &p.data_source_id == rid)
                {
                    return p.name.clone();
                }
            }
            return "Desk".into();
        }
        self.scope_expr.clone()
    }

    fn cycle_project_filter(&mut self) {
        let projects = &self.snapshot.settings.projects;
        if projects.is_empty() {
            self.project_filter = None;
            return;
        }
        match &self.project_filter {
            None => {
                self.project_filter = Some(projects[0].data_source_id.clone());
            }
            Some(cur) => {
                let idx = projects.iter().position(|p| &p.data_source_id == cur);
                self.project_filter = match idx {
                    Some(i) if i + 1 < projects.len() => Some(projects[i + 1].data_source_id.clone()),
                    _ => None,
                };
            }
        }
    }

    fn matches_filter(&self, t: &TodoTask, project_map: &HashMap<&str, &Project>) -> bool {
        let q = self.filter_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        if t.title.to_ascii_lowercase().contains(&q)
            || t.display_id().to_ascii_lowercase().contains(&q)
            || t.status.as_str().to_ascii_lowercase().contains(&q)
        {
            return true;
        }
        if let Some(ref sid) = t.short_id {
            if sid.to_ascii_lowercase().contains(&q) {
                return true;
            }
        }
        if let Some(ref notes) = t.notes {
            if notes.to_ascii_lowercase().contains(&q) {
                return true;
            }
        }
        if let Some(proj) = t.project_id.as_deref().and_then(|id| project_map.get(id).copied()) {
            if proj.name.to_ascii_lowercase().contains(&q) {
                return true;
            }
        }
        false
    }

    fn visible_tasks(&self) -> (Vec<TodoTask>, HashMap<String, (usize, usize)>) {
        let day_start = self.snapshot.settings.day_start_hour.unwrap_or(4);
        let planner = Planner::new(day_start);
        let now = Utc::now();
        let ids = self.scope_project_ids();
        let project_map: HashMap<&str, &Project> = self
            .snapshot
            .settings
            .projects
            .iter()
            .map(|p| (p.data_source_id.as_str(), p))
            .collect();

        let all_combined: Vec<TodoTask> = self
            .snapshot
            .open
            .iter()
            .chain(self.snapshot.done_today.iter())
            .cloned()
            .collect();
        let progress = planner.child_progress(&all_combined);

        let matches_scope = |t: &TodoTask| -> bool {
            if self.project_filter.is_none()
                && (ids.is_empty()
                    || self.tab == ActiveTab::All
                    || self.scope_expr.eq_ignore_ascii_case("all"))
            {
                return true;
            }
            match t.project_id.as_deref() {
                Some(pid) if !pid.is_empty() => ids.contains(pid),
                _ => self.project_filter.is_none() && ids.is_empty(),
            }
        };

        let filtered_open: Vec<TodoTask> = self
            .snapshot
            .open
            .iter()
            .filter(|t| matches_scope(t))
            .filter(|t| {
                if self.needs_me {
                    let overdue = planner.bucket(t, now) == Some(yatd_core::Bucket::Overdue);
                    return t.status.needs_attention() || overdue;
                }
                true
            })
            .filter(|t| self.matches_filter(t, &project_map))
            .cloned()
            .collect();

        let mut rows: Vec<TodoTask> = match self.tab {
            ActiveTab::Daily => planner
                .ranked_daily(&filtered_open, now)
                .into_iter()
                .cloned()
                .collect(),
            ActiveTab::LongTerm => planner
                .ranked_long_term(&filtered_open)
                .into_iter()
                .cloned()
                .collect(),
            ActiveTab::GlobalPersonal | ActiveTab::All => {
                let mut combined: Vec<TodoTask> = planner
                    .ranked_daily(&filtered_open, now)
                    .into_iter()
                    .cloned()
                    .collect();
                combined.extend(
                    planner
                        .ranked_long_term(&filtered_open)
                        .into_iter()
                        .cloned(),
                );
                combined
            }
        };

        // Also show tasks completed today at the bottom of Daily/Global+Personal/All
        if self.tab != ActiveTab::LongTerm && !self.needs_me {
            let mut done_rows: Vec<TodoTask> = self
                .snapshot
                .done_today
                .iter()
                .filter(|t| matches_scope(t))
                .filter(|t| self.matches_filter(t, &project_map))
                .cloned()
                .collect();
            rows.append(&mut done_rows);
        }

        (rows, progress)
    }

    fn selected_task(&self, rows: &[TodoTask]) -> Option<TodoTask> {
        rows.get(self.selected).cloned()
    }

    fn clamp_selection(&mut self, len: usize) {
        if len == 0 {
            self.selected = 0;
        } else if self.selected >= len {
            self.selected = len - 1;
        }
    }
}

pub async fn run_tui(args: TuiArgs) -> Result<()> {
    let client = if args.no_daemon {
        None
    } else {
        Some(DaemonClient::default_dir())
    };

    let mut initial_connected = false;
    let initial_snapshot = if let Some(ref c) = client {
        if c.ensure_running().await.is_ok() {
            match c.request(&RpcRequest::Snapshot).await {
                Ok(RpcMessage::Ok {
                    snapshot: Some(s), ..
                }) => s,
                _ => LocalStore::load_readonly(&data_dir())?.snapshot,
            }
        } else {
            LocalStore::load_readonly(&data_dir())?.snapshot
        }
    } else {
        LocalStore::load_readonly(&data_dir())?.snapshot
    };

    let mut sub_rx = if let Some(ref c) = client {
        match c.subscribe().await {
            Ok(rx) => {
                initial_connected = true;
                Some(rx)
            }
            Err(_) => None,
        }
    } else {
        None
    };

    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    stdout.execute(EnterAlternateScreen)?;
    let backend = ratatui::backend::CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = AppState::new(initial_snapshot, &args, initial_connected);
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut last_reconnect_attempt = Instant::now();
    let mut last_meta: Option<(usize, usize)> = None;

    let res = loop {
        let (rows, progress) = app.visible_tasks();
        app.clamp_selection(rows.len());

        let open_count = rows.iter().filter(|t| !t.done).count();
        let attn_count = rows
            .iter()
            .filter(|t| !t.done && t.status.needs_attention())
            .count();
        if last_meta != Some((open_count, attn_count)) {
            report_pane_metadata_best_effort(&app.scope_title(), open_count, attn_count);
            last_meta = Some((open_count, attn_count));
        }

        terminal.draw(|f| draw_ui(f, &app, &rows, &progress))?;

        tokio::select! {
            maybe_event = events.next() => {
                let Some(Ok(ev)) = maybe_event else { break Ok(()); };
                if let Event::Key(key) = ev {
                    if key.kind != KeyEventKind::Press { continue; }
                    let active_client = if app.connected { client.as_ref() } else { None };
                    if handle_key(&mut app, &rows, key.code, key.modifiers, active_client.or(client.as_ref())).await? {
                        break Ok(());
                    }
                }
            }
            maybe_snap = async {
                match sub_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending::<Option<StoreSnapshot>>().await,
                }
            } => {
                match maybe_snap {
                    Some(snap) => {
                        app.snapshot = snap;
                        app.connected = true;
                        app.refresh_repo();
                    }
                    None => {
                        // Subscription closed; clear sub_rx so select! does not spin.
                        sub_rx = None;
                        app.connected = false;
                    }
                }
            }
            _ = tick.tick() => {
                if !args.no_daemon && sub_rx.is_none() && last_reconnect_attempt.elapsed() >= Duration::from_secs(4) {
                    last_reconnect_attempt = Instant::now();
                    if let Some(ref c) = client {
                        if c.ensure_running().await.is_ok() {
                            if let Ok(rx) = c.subscribe().await {
                                sub_rx = Some(rx);
                                app.connected = true;
                                if let Ok(RpcMessage::Ok { snapshot: Some(s), .. }) = c.request(&RpcRequest::Snapshot).await {
                                    app.snapshot = s;
                                    app.refresh_repo();
                                }
                            }
                        }
                    }
                }
            }
        }
    };

    disable_raw_mode()?;
    terminal.backend_mut().execute(LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

async fn handle_key(
    app: &mut AppState,
    rows: &[TodoTask],
    code: KeyCode,
    mods: KeyModifiers,
    client: Option<&DaemonClient>,
) -> Result<bool> {
    if mods.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
        return Ok(true);
    }

    match app.mode.clone() {
        InputMode::Help => {
            if matches!(code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter) {
                app.mode = InputMode::Normal;
            }
            return Ok(false);
        }
        InputMode::ConfirmDelete { task_id, .. } => {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    app.mode = InputMode::Normal;
                    send_rpc(app, RpcRequest::TrashTask { task_id }, client).await;
                    app.status_flash = Some("Deleted task".into());
                }
                _ => {
                    app.mode = InputMode::Normal;
                    app.status_flash = Some("Delete cancelled".into());
                }
            }
            return Ok(false);
        }
        InputMode::Filter => {
            match code {
                KeyCode::Esc => {
                    app.filter_query.clear();
                    app.mode = InputMode::Normal;
                }
                KeyCode::Enter => {
                    app.mode = InputMode::Normal;
                }
                KeyCode::Backspace => {
                    app.filter_query.pop();
                }
                KeyCode::Char(c) => {
                    app.filter_query.push(c);
                }
                _ => {}
            }
            return Ok(false);
        }
        InputMode::QuickAdd
        | InputMode::Slice { .. }
        | InputMode::EditNote { .. }
        | InputMode::EditTitle { .. } => {
            match code {
                KeyCode::Esc => {
                    app.mode = InputMode::Normal;
                    app.input_buf.clear();
                }
                KeyCode::Backspace => {
                    app.input_buf.pop();
                }
                KeyCode::Enter => {
                    let text = app.input_buf.trim().to_string();
                    let mode = app.mode.clone();
                    app.mode = InputMode::Normal;
                    app.input_buf.clear();
                    if !text.is_empty() {
                        submit_input(app, mode, text, client).await;
                    }
                }
                KeyCode::Char(c) => {
                    app.input_buf.push(c);
                }
                _ => {}
            }
            return Ok(false);
        }
        InputMode::Normal => {}
    }

    match code {
        KeyCode::Char('q') => return Ok(true),
        KeyCode::Esc => {
            if !app.filter_query.is_empty() {
                app.filter_query.clear();
                app.status_flash = Some("Cleared search filter".into());
            } else if app.project_filter.is_some() {
                app.project_filter = None;
                app.status_flash = Some("Cleared project filter".into());
            }
        }
        KeyCode::Char('?') => app.mode = InputMode::Help,
        KeyCode::Char('/') => app.mode = InputMode::Filter,
        KeyCode::Char('f') => {
            app.needs_me = !app.needs_me;
            app.status_flash = Some(if app.needs_me {
                "Filter: Needs Attention".into()
            } else {
                "Filter: All tasks".into()
            });
        }
        KeyCode::Char('P') => {
            app.cycle_project_filter();
            app.status_flash = Some(format!("Scope: {}", app.scope_title()));
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if !rows.is_empty() {
                app.selected = (app.selected + 1).min(rows.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected = app.selected.saturating_sub(1);
        }
        KeyCode::Tab => app.tab = app.tab.next(),
        KeyCode::Char('1') => app.tab = ActiveTab::Daily,
        KeyCode::Char('2') => app.tab = ActiveTab::LongTerm,
        KeyCode::Char('3') => app.tab = ActiveTab::GlobalPersonal,
        KeyCode::Char('4') => app.tab = ActiveTab::All,
        KeyCode::Char('a') => {
            app.mode = InputMode::QuickAdd;
            app.input_buf.clear();
        }
        KeyCode::Char(' ') | KeyCode::Char('x') => {
            if let Some(t) = app.selected_task(rows) {
                let req = if t.done {
                    RpcRequest::ReopenTask { task_id: t.id }
                } else {
                    RpcRequest::CompleteTask { task_id: t.id }
                };
                send_rpc(app, req, client).await;
            }
        }
        KeyCode::Char('p') => {
            if let Some(t) = app.selected_task(rows) {
                send_rpc(
                    app,
                    RpcRequest::StartTask {
                        task_id: t.id,
                        session: None,
                    },
                    client,
                )
                .await;
            }
        }
        KeyCode::Char('s') => {
            if let Some(t) = app.selected_task(rows) {
                let next_status = t.status.cycle_next();
                let changes = t.status_changes(next_status, Utc::now());
                send_rpc(
                    app,
                    RpcRequest::UpdateTask {
                        task_id: t.id,
                        changes,
                    },
                    client,
                )
                .await;
            }
        }
        KeyCode::Char('!') => {
            if let Some(t) = app.selected_task(rows) {
                let next_pri = match t.priority {
                    None => Some(Priority::High),
                    Some(Priority::High) => Some(Priority::Medium),
                    Some(Priority::Medium) => Some(Priority::Low),
                    Some(Priority::Low) => None,
                };
                send_rpc(
                    app,
                    RpcRequest::UpdateTask {
                        task_id: t.id,
                        changes: vec![TaskChange::Priority(next_pri)],
                    },
                    client,
                )
                .await;
            }
        }
        KeyCode::Char('h') => {
            if let Some(t) = app.selected_task(rows) {
                let day_start = app.snapshot.settings.day_start_hour.unwrap_or(4);
                let today = Planner::new(day_start).today_date(Utc::now());
                let changes = match t.horizon {
                    Horizon::Daily => vec![
                        TaskChange::Horizon(Horizon::LongTerm),
                        TaskChange::Date(None),
                    ],
                    Horizon::LongTerm => vec![
                        TaskChange::Horizon(Horizon::Daily),
                        TaskChange::Date(Some(TaskDate::all_day_local(today))),
                    ],
                };
                send_rpc(
                    app,
                    RpcRequest::UpdateTask {
                        task_id: t.id,
                        changes,
                    },
                    client,
                )
                .await;
            }
        }
        KeyCode::Char('e') => {
            if let Some(t) = app.selected_task(rows) {
                app.mode = InputMode::EditTitle {
                    task_id: t.id.clone(),
                };
                app.input_buf = t.title;
            }
        }
        KeyCode::Char('d') | KeyCode::Delete => {
            if let Some(t) = app.selected_task(rows) {
                app.mode = InputMode::ConfirmDelete {
                    task_id: t.id,
                    title: t.title,
                };
            }
        }
        KeyCode::Char('S') => {
            if let Some(t) = app.selected_task(rows) {
                app.mode = InputMode::Slice {
                    parent_id: t.id.clone(),
                    parent_title: t.title.clone(),
                };
                app.input_buf.clear();
            }
        }
        KeyCode::Char('n') => {
            if let Some(t) = app.selected_task(rows) {
                app.mode = InputMode::EditNote {
                    task_id: t.id.clone(),
                };
                app.input_buf = t.notes.unwrap_or_default();
            }
        }
        KeyCode::Char('c') => {
            if let Some(t) = app.selected_task(rows) {
                send_rpc(app, RpcRequest::CarryOver { task_id: t.id }, client).await;
                app.status_flash = Some("Carried over to today".into());
            }
        }
        KeyCode::Char('r') => {
            app.status_flash = Some("Syncing with Notion…".into());
            send_rpc(app, RpcRequest::Sync { force_full: false }, client).await;
        }
        KeyCode::Char('R') => {
            app.status_flash = Some("Full reconcile with Notion…".into());
            send_rpc(app, RpcRequest::Sync { force_full: true }, client).await;
        }
        KeyCode::Char('o') => {
            if let Some(t) = app.selected_task(rows) {
                if let Some(url) = t.url {
                    open_url(&url);
                    app.status_flash = Some("Opened in Notion".into());
                }
            }
        }
        _ => {}
    }

    Ok(false)
}

async fn submit_input(
    app: &mut AppState,
    mode: InputMode,
    text: String,
    client: Option<&DaemonClient>,
) {
    match mode {
        InputMode::QuickAdd => {
            let day_start = app.snapshot.settings.day_start_hour.unwrap_or(4);
            let today = Planner::new(day_start).today_date(Utc::now());
            if let Some(mut draft) = QuickAdd::parse(&text, today, &app.snapshot.settings.projects)
            {
                if app.tab == ActiveTab::LongTerm && !text.contains("+lt") {
                    draft.horizon = yatd_core::Horizon::LongTerm;
                    draft.date = None;
                }
                if draft.project_id.is_none() {
                    if app.tab == ActiveTab::GlobalPersonal {
                        draft.project_id = app
                            .snapshot
                            .settings
                            .projects
                            .iter()
                            .find(|p| p.kind == ProjectKind::Global)
                            .map(|p| p.data_source_id.clone());
                    } else {
                        draft.project_id = app.scope_project_ids().into_iter().next();
                    }
                }
                send_rpc(app, RpcRequest::CreateTask { task: draft }, client).await;
                app.status_flash = Some("Added task".into());
            }
        }
        InputMode::Slice { parent_id, .. } => {
            send_rpc(
                app,
                RpcRequest::SliceTask {
                    parent_id,
                    title: text,
                    status: None,
                    notes: None,
                    session: None,
                },
                client,
            )
            .await;
            app.status_flash = Some("Sliced 1-day task for today".into());
        }
        InputMode::EditNote { task_id } => {
            send_rpc(
                app,
                RpcRequest::UpdateTask {
                    task_id,
                    changes: vec![TaskChange::Notes(Some(text))],
                },
                client,
            )
            .await;
            app.status_flash = Some("Updated note".into());
        }
        InputMode::EditTitle { task_id } => {
            send_rpc(
                app,
                RpcRequest::UpdateTask {
                    task_id,
                    changes: vec![TaskChange::Title(text)],
                },
                client,
            )
            .await;
            app.status_flash = Some("Updated title".into());
        }
        InputMode::Normal | InputMode::Help | InputMode::Filter | InputMode::ConfirmDelete { .. } => {}
    }
}

async fn send_rpc(app: &mut AppState, req: RpcRequest, client: Option<&DaemonClient>) {
    if let Some(c) = client {
        match c.request(&req).await {
            Ok(RpcMessage::Ok {
                snapshot: Some(s), ..
            }) => {
                app.snapshot = s;
                app.status_flash = None;
            }
            Ok(RpcMessage::Err { error }) => {
                app.status_flash = Some(format!("Error: {error}"));
            }
            Err(e) => {
                app.status_flash = Some(format!("Daemon error: {e}"));
            }
            _ => {}
        }
    } else {
        let _store_lock = match crate::ipc::lock_offline_store(&data_dir()) {
            Ok(lock) => lock,
            Err(e) => { app.status_flash = Some(format!("Error: {e}")); return; }
        };
        let mut store = match LocalStore::load(&data_dir()) {
            Ok(store) => store,
            Err(e) => { app.status_flash = Some(format!("Error: {e}")); return; }
        };
        match req {
            RpcRequest::CreateTask { task } => {
                store.enqueue_create(task);
            }
            RpcRequest::UpdateTask { task_id, changes } => {
                store.enqueue_update(&task_id, changes);
            }
            RpcRequest::CompleteTask { task_id } => {
                if let Some(t) = store.find_task_by_ref(&task_id) {
                    let changes = t.complete_changes(Utc::now());
                    store.enqueue_update(&t.id, changes);
                }
            }
            RpcRequest::ReopenTask { task_id } => {
                if let Some(t) = store.find_task_by_ref(&task_id) {
                    let changes = t.reopen_changes();
                    store.enqueue_update(&t.id, changes);
                }
            }
            RpcRequest::StartTask { task_id, .. } => {
                if let Some(t) = store.find_task_by_ref(&task_id) {
                    let changes = t.start_changes(Utc::now());
                    store.enqueue_update(&t.id, changes);
                }
            }
            RpcRequest::SliceTask {
                parent_id, title, ..
            } => {
                if let Some(parent) = store.find_task_by_ref(&parent_id) {
                    let today = Planner::new(4).today_date(Utc::now());
                    let draft = yatd_core::SyncEngine::build_slice_draft(&parent, &title, today);
                    store.enqueue_create(draft);
                }
            }
            RpcRequest::TrashTask { task_id } => {
                store.enqueue_trash(&task_id);
            }
            RpcRequest::CarryOver { task_id } => {
                if let Some(task) = store.find_task_by_ref(&task_id) {
                    let day_start = store.snapshot.settings.day_start_hour.unwrap_or(4);
                    let today = Planner::new(day_start).today_date(Utc::now());
                    let changes = vec![
                        TaskChange::Date(Some(TaskDate::all_day_local(today))),
                        TaskChange::Status(if task.started_at.is_some() {
                            TaskStatus::Started
                        } else {
                            TaskStatus::Ready
                        }),
                    ];
                    store.enqueue_update(&task.id, changes);
                }
            }
            _ => {}
        }
        app.snapshot = store.snapshot;
    }
}

fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn draw_ui(
    f: &mut ratatui::Frame,
    app: &AppState,
    rows: &[TodoTask],
    progress: &HashMap<String, (usize, usize)>,
) {
    let area = f.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .split(area);

    // Header + Tabs
    let conn_badge = if app.connected {
        "● live"
    } else {
        "○ offline"
    };
    let sync_badge = match app.snapshot.last_sync {
        Some(t) => format!("synced {}", t.with_timezone(&Local).format("%H:%M:%S")),
        None => "local".to_string(),
    };
    let pending_badge = if app.snapshot.pending_count > 0 {
        format!(" · {} pending", app.snapshot.pending_count)
    } else {
        String::new()
    };
    let needs_badge = if app.needs_me { " · NeedsMe" } else { "" };
    let filter_badge = if app.filter_query.trim().is_empty() {
        String::new()
    } else {
        format!(" · [filter: {}]", app.filter_query.trim())
    };
    let title = format!(
        " YATD · {} ({conn_badge} · {sync_badge}{pending_badge}{needs_badge}{filter_badge}) ",
        app.scope_title()
    );
    let tab_titles: Vec<Line> = ActiveTab::titles().iter().map(|t| Line::from(*t)).collect();
    let tabs = Tabs::new(tab_titles)
        .block(Block::default().borders(Borders::ALL).title(title))
        .select(app.tab as usize)
        .highlight_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    f.render_widget(tabs, chunks[0]);

    let show_inspector = !app.compact && area.width >= 90;
    let body_chunks = if show_inspector {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(chunks[1])
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(chunks[1])
    };

    let project_map: HashMap<&str, &Project> = app
        .snapshot
        .settings
        .projects
        .iter()
        .map(|p| (p.data_source_id.as_str(), p))
        .collect();

    // Main list or onboarding
    if app.snapshot.settings.projects.is_empty() && rows.is_empty() {
        let onboarding = Paragraph::new(
            "No Notion projects synced yet.\n\n\
             1. Set Notion token: `yatd auth set-token ntn_...` (or use `ntn login`)\n\
             2. Sync databases:   `yatd sync`\n\
             3. Init Global/Personal lists: `yatd projects init-lists`\n\
             4. Bind this git repo: `yatd projects bind-repo`\n\n\
             Press `a` to add an offline task right away, `r` to sync, or `q` to quit.",
        )
        .block(Block::default().borders(Borders::ALL).title(" Setup "))
        .wrap(Wrap { trim: false });
        f.render_widget(onboarding, body_chunks[0]);
    } else {
        let day_start = app.snapshot.settings.day_start_hour.unwrap_or(4);
        let planner = Planner::new(day_start);
        let now = Utc::now();

        let items: Vec<ListItem> = rows
            .iter()
            .map(|t| render_task_item(t, &project_map, progress, &planner, now, app.compact))
            .collect();

        let list_title = format!(" Tasks ({}) ", rows.len());
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(list_title))
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        let mut list_state = ListState::default();
        if !rows.is_empty() {
            list_state.select(Some(app.selected));
        }
        f.render_stateful_widget(list, body_chunks[0], &mut list_state);
    }

    if show_inspector {
        draw_inspector_pane(f, body_chunks[1], app, rows, &project_map, progress);
    }

    // Footer / Input bar
    let footer_line = match &app.mode {
        InputMode::QuickAdd => Line::from(vec![
            Span::styled("Add> ", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
            Span::raw(&app.input_buf),
            Span::styled("  (@10:00 !h +lt #g #p >ID ?blocked)", Style::default().fg(Color::DarkGray)),
        ]),
        InputMode::Slice { parent_title, .. } => Line::from(vec![
            Span::styled(
                format!("Slice `{parent_title}` -> Today> "),
                Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            ),
            Span::raw(&app.input_buf),
        ]),
        InputMode::EditNote { .. } => Line::from(vec![
            Span::styled("Note> ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::raw(&app.input_buf),
        ]),
        InputMode::EditTitle { .. } => Line::from(vec![
            Span::styled("Title> ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::raw(&app.input_buf),
        ]),
        InputMode::Filter => Line::from(vec![
            Span::styled("Filter/> ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
            Span::raw(&app.filter_query),
            Span::styled("  (Enter keep · Esc clear)", Style::default().fg(Color::DarkGray)),
        ]),
        InputMode::ConfirmDelete { title, .. } => Line::from(vec![
            Span::styled(
                format!("Delete \"{title}\"? [y/N] "),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            Span::styled("(trashing in Notion)", Style::default().fg(Color::DarkGray)),
        ]),
        InputMode::Normal | InputMode::Help => {
            if let Some(ref msg) = app.status_flash {
                Line::from(Span::styled(msg.as_str(), Style::default().fg(Color::Yellow)))
            } else if let Some(ref err) = app.snapshot.last_error {
                Line::from(Span::styled(
                    format!("Sync warning: {err}"),
                    Style::default().fg(Color::Red),
                ))
            } else {
                Line::from(Span::styled(
                    "j/k move · Space done · p start · s status · ! pri · h horizon · a add · e edit · d del · / filter · f needs-me · P proj · r sync · ? help · q quit",
                    Style::default().fg(Color::Gray),
                ))
            }
        }
    };

    let footer = Paragraph::new(footer_line).block(Block::default().borders(Borders::TOP));
    f.render_widget(footer, chunks[2]);

    if app.mode == InputMode::Help {
        draw_help_overlay(f, area);
    }
}

fn render_task_item<'a>(
    t: &TodoTask,
    project_map: &HashMap<&str, &Project>,
    progress: &HashMap<String, (usize, usize)>,
    planner: &Planner,
    now: chrono::DateTime<Utc>,
    compact: bool,
) -> ListItem<'a> {
    let check = if t.done { "✓" } else { "○" };
    let check_style = if t.done {
        Style::default().fg(Color::Green)
    } else if t.status.needs_attention() {
        Style::default().fg(Color::Red)
    } else if t.status == TaskStatus::Started {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::White)
    };

    let pri_span = match t.priority {
        Some(Priority::High) => Span::styled("!H ", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
        Some(Priority::Medium) => Span::styled("!M ", Style::default().fg(Color::Yellow)),
        Some(Priority::Low) => Span::styled("!L ", Style::default().fg(Color::DarkGray)),
        None => Span::raw("   "),
    };

    let status_span = Span::styled(
        format!("{:<7} ", t.status.as_str()),
        match t.status {
            TaskStatus::Blocked => Style::default().fg(Color::Red),
            TaskStatus::Review => Style::default().fg(Color::Magenta),
            TaskStatus::Started => Style::default().fg(Color::Cyan),
            TaskStatus::Done => Style::default().fg(Color::Green),
            _ => Style::default().fg(Color::DarkGray),
        },
    );

    let mut spans = vec![
        Span::styled(format!("{check} "), check_style),
        Span::styled(format!("{:<7} ", t.display_id()), Style::default().fg(Color::DarkGray)),
        status_span,
        pri_span,
        Span::styled(
            t.title.clone(),
            if t.done {
                Style::default().fg(Color::DarkGray).add_modifier(Modifier::CROSSED_OUT)
            } else {
                Style::default()
            },
        ),
    ];

    if let Some((d, tot)) = progress.get(&t.id) {
        spans.push(Span::styled(
            format!(" [{d}/{tot}]"),
            Style::default().fg(Color::Blue),
        ));
    }

    if !compact {
        if let Some(proj) = t.project_id.as_deref().and_then(|id| project_map.get(id).copied()) {
            spans.push(Span::styled(
                format!(" · {}", proj.name),
                Style::default().fg(Color::DarkGray),
            ));
        }
        if planner.bucket(t, now) == Some(yatd_core::Bucket::Overdue) {
            spans.push(Span::styled(" · Overdue", Style::default().fg(Color::LightRed)));
        }
        if let Some(ref note) = t.notes {
            spans.push(Span::styled(
                format!(" · {}", note.chars().take(36).collect::<String>()),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }

    ListItem::new(Line::from(spans))
}

fn draw_inspector_pane(
    f: &mut ratatui::Frame,
    area: Rect,
    app: &AppState,
    rows: &[TodoTask],
    project_map: &HashMap<&str, &Project>,
    progress: &HashMap<String, (usize, usize)>,
) {
    let Some(t) = app.selected_task(rows) else {
        let empty = Paragraph::new("Select a task to inspect details.")
            .block(Block::default().borders(Borders::ALL).title(" Task Details "))
            .wrap(Wrap { trim: false });
        f.render_widget(empty, area);
        return;
    };

    let proj_name = t
        .project_id
        .as_deref()
        .and_then(|id| project_map.get(id).copied())
        .map(|p| p.name.as_str())
        .unwrap_or("Tasks");

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled(
            t.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!("ID: {} ({})", t.display_id(), t.id),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("Project:  ", Style::default().fg(Color::DarkGray)),
            Span::raw(proj_name.to_string()),
        ]),
        Line::from(vec![
            Span::styled("Status:   ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.status.as_str().to_string()),
        ]),
        Line::from(vec![
            Span::styled("Horizon:  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.horizon.as_str().to_string()),
        ]),
        Line::from(vec![
            Span::styled("Priority: ", Style::default().fg(Color::DarkGray)),
            Span::raw(
                t.priority
                    .map(|p| p.as_str().to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ]),
    ];

    if let Some(ref d) = t.date {
        lines.push(Line::from(vec![
            Span::styled("Due/Date: ", Style::default().fg(Color::DarkGray)),
            Span::raw(yatd_core::coding::format_date_string(d.start, d.has_time)),
        ]));
    }
    if let Some(ps) = t.planned_start {
        lines.push(Line::from(vec![
            Span::styled("Planned:  ", Style::default().fg(Color::DarkGray)),
            Span::raw(ps.with_timezone(&Local).format("%H:%M").to_string()),
        ]));
    }
    if let Some(sa) = t.started_at {
        lines.push(Line::from(vec![
            Span::styled("Started:  ", Style::default().fg(Color::DarkGray)),
            Span::raw(sa.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()),
        ]));
    }
    if let Some(fa) = t.finished_at {
        lines.push(Line::from(vec![
            Span::styled("Finished: ", Style::default().fg(Color::DarkGray)),
            Span::raw(fa.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()),
        ]));
    }
    if let Some(ref pid) = t.parent_id {
        let parent_label = app
            .snapshot
            .open
            .iter()
            .chain(app.snapshot.done_today.iter())
            .find(|p| p.id == *pid || p.short_id.as_deref() == Some(pid.as_str()))
            .map(|p| format!("[{}] {}", p.display_id(), p.title))
            .unwrap_or_else(|| pid.clone());
        lines.push(Line::from(vec![
            Span::styled("Parent:   ", Style::default().fg(Color::DarkGray)),
            Span::raw(parent_label),
        ]));
    }
    if let Some((done_c, total_c)) = progress.get(&t.id) {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Child Slices ({done_c}/{total_c}):"),
            Style::default().fg(Color::Blue).add_modifier(Modifier::BOLD),
        )));
        for c in app
            .snapshot
            .open
            .iter()
            .chain(app.snapshot.done_today.iter())
            .filter(|c| c.parent_id.as_deref() == Some(t.id.as_str()))
        {
            let mark = if c.done { "✓" } else { "○" };
            lines.push(Line::from(format!("  {mark} [{}] {}", c.display_id(), c.title)));
        }
    }
    if let Some(ref notes) = t.notes {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Notes:",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(notes.clone()));
    }
    if let Some(ref url) = t.url {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            url.clone(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    let inspector = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(" Task Details "))
        .wrap(Wrap { trim: false });
    f.render_widget(inspector, area);
}

fn draw_help_overlay(f: &mut ratatui::Frame, area: Rect) {
    let w = area.width.min(70);
    let h = area.height.min(22);
    let rect = Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    };
    f.render_widget(Clear, rect);
    let help = Paragraph::new(
        "Navigation & Filtering:\n\
         • j / k / ↑ / ↓   Move selection\n\
         • Tab / 1-4       Switch Daily / Long-term / Global+Personal / All\n\
         • /               Search/filter tasks (Esc clears)\n\
         • f / P           Toggle Needs-Me / Cycle Project filter\n\n\
         Actions:\n\
         • Space / x       Complete or reopen task\n\
         • p               Start / record start time\n\
         • s / ! / h       Cycle status / Cycle priority / Toggle Daily↔Long-term\n\
         • a / e / n       Quick add / Edit title / Edit note\n\
         • S / c           Slice Long-term -> Today / Carry over to Today\n\
         • d / Del         Delete (trash) task with confirmation\n\
         • r / R / o / q   Delta sync / Full reconcile / Open in Notion / Quit",
    )
    .block(Block::default().borders(Borders::ALL).title(" YATD Keybindings (Esc to close) "))
    .wrap(Wrap { trim: false });
    f.render_widget(help, rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_tui_args(scope: &str) -> TuiArgs {
        TuiArgs {
            project: None,
            scope: scope.to_string(),
            horizon: HorizonArg::All,
            compact: false,
            needs_me: false,
            no_daemon: true,
        }
    }

    #[test]
    fn scope_all_starts_on_all_tab() {
        assert_eq!(ActiveTab::from_horizon(HorizonArg::All, "all"), ActiveTab::All);
        assert_eq!(ActiveTab::from_horizon(HorizonArg::All, "."), ActiveTab::Daily);
    }

    #[test]
    fn tui_filter_needs_me_and_project_filter_work() {
        let mut p1 = Project::new("ds-1", "Backend");
        p1.kind = ProjectKind::Project;
        let mut p2 = Project::new("ds-2", "Global");
        p2.kind = ProjectKind::Global;

        let mut t1 = TodoTask::new_draft("Fix auth endpoint");
        t1.id = "local-11111111-1111-1111-1111-111111111111".into();
        t1.project_id = Some("ds-1".into());
        t1.status = TaskStatus::Blocked;
        t1.notes = Some("Waiting on token".into());

        let mut t2 = TodoTask::new_draft("Renew SSL cert");
        t2.id = "local-22222222-2222-2222-2222-222222222222".into();
        t2.project_id = Some("ds-2".into());
        t2.status = TaskStatus::Open;

        let mut snap = StoreSnapshot::default();
        snap.settings.projects = vec![p1, p2];
        snap.open = vec![t1, t2];

        let mut app = AppState::new(snap, &make_tui_args("all"), false);
        assert_eq!(app.tab, ActiveTab::All);
        assert_eq!(app.visible_tasks().0.len(), 2);

        app.filter_query = "token".into();
        let (filtered, _) = app.visible_tasks();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "Fix auth endpoint");

        app.filter_query.clear();
        app.needs_me = true;
        let (attn, _) = app.visible_tasks();
        assert_eq!(attn.len(), 1);
        assert_eq!(attn[0].status, TaskStatus::Blocked);

        app.needs_me = false;
        app.cycle_project_filter();
        assert_eq!(app.project_filter.as_deref(), Some("ds-1"));
        assert_eq!(app.visible_tasks().0.len(), 1);
        app.cycle_project_filter();
        assert_eq!(app.project_filter.as_deref(), Some("ds-2"));
        app.cycle_project_filter();
        assert_eq!(app.project_filter, None);
    }

    #[tokio::test]
    async fn tui_mode_transitions_for_filter_delete_and_edit_title() {
        let mut t1 = TodoTask::new_draft("Original title");
        t1.id = "local-11111111-1111-1111-1111-111111111111".into();
        let mut snap = StoreSnapshot::default();
        snap.open = vec![t1.clone()];

        let mut app = AppState::new(snap, &make_tui_args("all"), false);
        let rows = vec![t1];

        handle_key(&mut app, &rows, KeyCode::Char('/'), KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert_eq!(app.mode, InputMode::Filter);
        handle_key(&mut app, &rows, KeyCode::Char('o'), KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert_eq!(app.filter_query, "o");
        handle_key(&mut app, &rows, KeyCode::Esc, KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert_eq!(app.mode, InputMode::Normal);
        assert!(app.filter_query.is_empty());

        handle_key(&mut app, &rows, KeyCode::Char('e'), KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert!(matches!(app.mode, InputMode::EditTitle { .. }));
        assert_eq!(app.input_buf, "Original title");
        handle_key(&mut app, &rows, KeyCode::Esc, KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert_eq!(app.mode, InputMode::Normal);

        handle_key(&mut app, &rows, KeyCode::Char('d'), KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert!(matches!(app.mode, InputMode::ConfirmDelete { .. }));
        handle_key(&mut app, &rows, KeyCode::Char('n'), KeyModifiers::NONE, None)
            .await
            .unwrap();
        assert_eq!(app.mode, InputMode::Normal);
    }
}
