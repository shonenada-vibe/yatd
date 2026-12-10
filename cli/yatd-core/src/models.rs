use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Priority {
    #[serde(rename = "High")]
    High,
    #[serde(rename = "Medium")]
    Medium,
    #[serde(rename = "Low")]
    Low,
}

impl Priority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Priority::High => "High",
            Priority::Medium => "Medium",
            Priority::Low => "Low",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "High" => Some(Priority::High),
            "Medium" => Some(Priority::Medium),
            "Low" => Some(Priority::Low),
            _ => None,
        }
    }

    /// Parses priority loosely from CLI/quick-add inputs (`h`/`high`/`1`, etc.).
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "h" | "high" | "1" => Some(Priority::High),
            "m" | "med" | "medium" | "2" => Some(Priority::Medium),
            "l" | "low" | "3" => Some(Priority::Low),
            _ => None,
        }
    }

    /// Lower sorts first. Tasks without priority sit between Medium (1) and Low (3).
    pub fn rank(&self) -> u8 {
        match self {
            Priority::High => 0,
            Priority::Medium => 1,
            Priority::Low => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Repeat {
    #[serde(rename = "Daily")]
    Daily,
    #[serde(rename = "Weekdays")]
    Weekdays,
}

impl Repeat {
    pub fn as_str(&self) -> &'static str {
        match self {
            Repeat::Daily => "Daily",
            Repeat::Weekdays => "Weekdays",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "Daily" => Some(Repeat::Daily),
            "Weekdays" => Some(Repeat::Weekdays),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Horizon {
    #[default]
    #[serde(rename = "Daily")]
    Daily,
    #[serde(rename = "Long-term")]
    LongTerm,
}

impl Horizon {
    pub fn as_str(&self) -> &'static str {
        match self {
            Horizon::Daily => "Daily",
            Horizon::LongTerm => "Long-term",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "daily" => Some(Horizon::Daily),
            "long-term" | "longterm" | "lt" => Some(Horizon::LongTerm),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TaskStatus {
    #[default]
    #[serde(rename = "Open")]
    Open,
    #[serde(rename = "Ready")]
    Ready,
    #[serde(rename = "Started")]
    Started,
    #[serde(rename = "Blocked")]
    Blocked,
    #[serde(rename = "Review")]
    Review,
    #[serde(rename = "Done")]
    Done,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Open => "Open",
            TaskStatus::Ready => "Ready",
            TaskStatus::Started => "Started",
            TaskStatus::Blocked => "Blocked",
            TaskStatus::Review => "Review",
            TaskStatus::Done => "Done",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "open" => Some(TaskStatus::Open),
            "ready" => Some(TaskStatus::Ready),
            "started" => Some(TaskStatus::Started),
            "blocked" => Some(TaskStatus::Blocked),
            "review" => Some(TaskStatus::Review),
            "done" => Some(TaskStatus::Done),
            _ => None,
        }
    }

    pub fn cycle_next(&self) -> Self {
        match self {
            TaskStatus::Open => TaskStatus::Ready,
            TaskStatus::Ready => TaskStatus::Started,
            TaskStatus::Started => TaskStatus::Blocked,
            TaskStatus::Blocked => TaskStatus::Review,
            TaskStatus::Review => TaskStatus::Done,
            TaskStatus::Done => TaskStatus::Open,
        }
    }

    pub fn needs_attention(&self) -> bool {
        matches!(self, TaskStatus::Blocked | TaskStatus::Review)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDate {
    pub start: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<DateTime<Utc>>,
    pub has_time: bool,
}

impl TaskDate {
    pub fn all_day_local(day: NaiveDate) -> Self {
        let naive = day.and_time(NaiveTime::MIN);
        let local_dt = Local
            .from_local_datetime(&naive)
            .earliest()
            .unwrap_or_else(|| Utc::now().with_timezone(&Local));
        Self {
            start: local_dt.with_timezone(&Utc),
            end: None,
            has_time: false,
        }
    }

    pub fn timed(start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> Self {
        Self {
            start,
            end,
            has_time: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSession {
    pub agent: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl AgentSession {
    pub fn normalized(
        agent: &str,
        session_id: &str,
        machine: Option<&str>,
        model: Option<&str>,
    ) -> Option<Self> {
        let agent = agent.trim();
        let session_id = session_id.trim();
        if agent.is_empty() || session_id.is_empty() {
            return None;
        }
        let clean_opt = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };
        Some(Self {
            agent: agent.to_string(),
            session_id: session_id.to_string(),
            machine: clean_opt(machine),
            model: clean_opt(model),
        })
    }

    pub fn same_key(&self, other: &Self) -> bool {
        self.agent.eq_ignore_ascii_case(&other.agent) && self.session_id == other.session_id
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoTask {
    pub id: String,
    pub title: String,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<TaskDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_start: Option<DateTime<Utc>>,
    pub created_time: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_edited_time: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,

    // New v2 properties (backward-compatible)
    #[serde(default)]
    pub horizon: Horizon,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_sessions: Vec<AgentSession>,
}

impl TodoTask {
    pub fn new_draft(title: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            title: title.into(),
            done: false,
            date: None,
            priority: None,
            repeat: None,
            order: None,
            started_at: None,
            finished_at: None,
            planned_start: None,
            created_time: Utc::now(),
            last_edited_time: None,
            url: None,
            project_id: None,
            horizon: Horizon::Daily,
            status: TaskStatus::Open,
            parent_id: None,
            notes: None,
            short_id: None,
            agent_sessions: Vec::new(),
        }
    }

    /// Identity of a task occurrence, independent of its mutable status or notes.
    pub fn same_creation_scope(&self, other: &Self) -> bool {
        self.project_id == other.project_id
            && self.title.trim() == other.title.trim()
            && self.parent_id == other.parent_id
            && self.horizon == other.horizon
            && self.date == other.date
            && self.repeat == other.repeat
    }

    /// Reuse unfinished work without discarding explicitly requested task details.
    pub fn matches_open_draft(&self, draft: &Self) -> bool {
        !self.done && !draft.done
            && self.same_creation_scope(draft)
            && draft.priority.is_none_or(|priority| self.priority == Some(priority))
            && draft.planned_start.is_none_or(|start| self.planned_start == Some(start))
            && (draft.status == TaskStatus::Open || self.status == draft.status)
            && draft.notes.as_ref().is_none_or(|notes| self.notes.as_ref() == Some(notes))
    }

    pub fn tracks_time(&self) -> bool {
        self.repeat.is_none()
    }

    pub fn display_id(&self) -> String {
        if let Some(ref sid) = self.short_id {
            if !sid.is_empty() {
                return sid.clone();
            }
        }
        let raw_id = self.id.strip_prefix("local-").unwrap_or(&self.id);
        let hex: String = raw_id.chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect();
        if hex.is_empty() {
            "draft".to_string()
        } else {
            hex
        }
    }

    pub fn is_running(&self, now: DateTime<Utc>) -> bool {
        if !self.tracks_time() || self.done {
            return false;
        }
        matches!(self.started_at, Some(s) if s <= now)
    }

    pub fn start_changes(&self, now: DateTime<Utc>) -> Vec<TaskChange> {
        if !self.tracks_time() || self.done {
            return vec![];
        }
        let mut changes = Vec::new();
        if self.started_at.is_none() {
            changes.push(TaskChange::StartedAt(Some(now)));
        }
        if self.status != TaskStatus::Started {
            changes.push(TaskChange::Status(TaskStatus::Started));
        }
        changes
    }

    pub fn complete_changes(&self, now: DateTime<Utc>) -> Vec<TaskChange> {
        let mut changes = vec![TaskChange::Done(true), TaskChange::Status(TaskStatus::Done)];
        if self.tracks_time() {
            changes.push(TaskChange::FinishedAt(Some(now)));
        }
        changes
    }

    pub fn reopen_changes(&self) -> Vec<TaskChange> {
        let next_status = if self.started_at.is_some() {
            TaskStatus::Started
        } else {
            TaskStatus::Open
        };
        let mut changes = vec![TaskChange::Done(false), TaskChange::Status(next_status)];
        if self.tracks_time() {
            changes.push(TaskChange::FinishedAt(None));
        }
        changes
    }

    pub fn status_changes(&self, status: TaskStatus, now: DateTime<Utc>) -> Vec<TaskChange> {
        match status {
            TaskStatus::Done => self.complete_changes(now),
            TaskStatus::Started => {
                let mut changes = vec![TaskChange::Status(TaskStatus::Started)];
                if self.done {
                    changes.push(TaskChange::Done(false));
                    if self.tracks_time() {
                        changes.push(TaskChange::FinishedAt(None));
                    }
                }
                if self.tracks_time() && self.started_at.is_none() {
                    changes.push(TaskChange::StartedAt(Some(now)));
                }
                changes
            }
            other => {
                let mut changes = vec![TaskChange::Status(other)];
                if self.done {
                    changes.push(TaskChange::Done(false));
                    if self.tracks_time() {
                        changes.push(TaskChange::FinishedAt(None));
                    }
                }
                changes
            }
        }
    }

    pub fn upsert_agent_session(&mut self, session: AgentSession) -> bool {
        let Some(incoming) = AgentSession::normalized(
            &session.agent,
            &session.session_id,
            session.machine.as_deref(),
            session.model.as_deref(),
        ) else {
            return false;
        };
        if let Some(existing) = self.agent_sessions.iter_mut().find(|s| s.same_key(&incoming)) {
            let mut changed = false;
            if incoming.machine.is_some() && existing.machine != incoming.machine {
                existing.machine = incoming.machine;
                changed = true;
            }
            if incoming.model.is_some() && existing.model != incoming.model {
                existing.model = incoming.model;
                changed = true;
            }
            return changed;
        }
        self.agent_sessions.push(incoming);
        true
    }

    pub fn remove_agent_sessions(
        &mut self,
        session_id: Option<&str>,
        agent: Option<&str>,
    ) -> bool {
        let sid = session_id.map(str::trim).filter(|s| !s.is_empty());
        let ag = agent.map(str::trim).filter(|s| !s.is_empty());
        if sid.is_none() && ag.is_none() {
            return false;
        }
        let before = self.agent_sessions.len();
        self.agent_sessions.retain(|s| {
            let matches_sid = sid.is_none_or(|id| s.session_id == id);
            let matches_ag = ag.is_none_or(|a| s.agent.eq_ignore_ascii_case(a));
            !(matches_sid && matches_ag)
        });
        self.agent_sessions.len() != before
    }

    pub fn unique_agents(&self) -> Vec<String> {
        dedup_case_insensitive(self.agent_sessions.iter().map(|s| s.agent.as_str()))
    }

    pub fn unique_machines(&self) -> Vec<String> {
        dedup_case_insensitive(
            self.agent_sessions
                .iter()
                .filter_map(|s| s.machine.as_deref()),
        )
    }

    pub fn applying(&self, changes: &[TaskChange]) -> Self {
        let mut t = self.clone();
        for c in changes {
            match c {
                TaskChange::Done(d) => t.done = *d,
                TaskChange::Date(d) => t.date = d.clone(),
                TaskChange::StartedAt(d) => t.started_at = *d,
                TaskChange::FinishedAt(d) => t.finished_at = *d,
                TaskChange::PlannedStart(d) => t.planned_start = *d,
                TaskChange::Horizon(h) => t.horizon = *h,
                TaskChange::Status(s) => t.status = *s,
                TaskChange::ParentId(p) => t.parent_id = p.clone(),
                TaskChange::Notes(n) => t.notes = n.clone(),
                TaskChange::Title(title) => t.title = title.clone(),
                TaskChange::Priority(p) => t.priority = *p,
                TaskChange::AgentSessions(sessions) => t.agent_sessions = sessions.clone(),
            }
        }
        t
    }
}

fn dedup_case_insensitive<'a>(items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if !seen.contains(&lower) {
            seen.push(lower);
            out.push(trimmed.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum TaskChange {
    Done(bool),
    Date(Option<TaskDate>),
    StartedAt(Option<DateTime<Utc>>),
    FinishedAt(Option<DateTime<Utc>>),
    PlannedStart(Option<DateTime<Utc>>),
    Horizon(Horizon),
    Status(TaskStatus),
    ParentId(Option<String>),
    Notes(Option<String>),
    Title(String),
    Priority(Option<Priority>),
    AgentSessions(Vec<AgentSession>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    #[default]
    Project,
    Global,
    Personal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(rename = "dataSourceID")]
    pub data_source_id: String,
    pub name: String,
    #[serde(rename = "pageURL", default, skip_serializing_if = "Option::is_none")]
    pub page_url: Option<String>,
    #[serde(default, skip_serializing_if = "is_default_kind")]
    pub kind: ProjectKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub git_remotes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub always_surface_reminders: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

fn is_default_kind(k: &ProjectKind) -> bool {
    *k == ProjectKind::Project
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Project {
    pub fn new(data_source_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            data_source_id: data_source_id.into(),
            name: name.into(),
            page_url: None,
            kind: ProjectKind::Project,
            short_key: None,
            git_remotes: Vec::new(),
            always_surface_reminders: false,
            color: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRule {
    pub id: String,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    pub start_minute: i32,
    pub end_minute: i32,
    #[serde(rename = "projectIDs")]
    pub project_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSettings {
    pub version: u32,
    pub projects: Vec<Project>,
    #[serde(default)]
    pub rules: Vec<ScheduleRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_start_hour: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for SharedSettings {
    fn default() -> Self {
        Self {
            version: 2,
            projects: Vec::new(),
            rules: Vec::new(),
            day_start_hour: Some(4),
            updated_at: None,
        }
    }
}

impl SharedSettings {
    /// Combines local entries into `self` (the shared copy), keeping shared order
    /// and appending local-only projects/rules. Preserves Swift `merged(withLocal:)` semantics
    /// while upgrading v2 metadata.
    pub fn merged_with_local(&self, local: &SharedSettings) -> SharedSettings {
        let mut projects = self.projects.clone();
        for lp in &local.projects {
            if let Some(existing) = projects.iter_mut().find(|p| p.data_source_id == lp.data_source_id) {
                for remote in &lp.git_remotes {
                    if !existing.git_remotes.contains(remote) {
                        existing.git_remotes.push(remote.clone());
                    }
                }
                if existing.short_key.is_none() {
                    existing.short_key = lp.short_key.clone();
                }
                if existing.kind == ProjectKind::Project && lp.kind != ProjectKind::Project {
                    existing.kind = lp.kind;
                }
            } else {
                projects.push(lp.clone());
            }
        }

        let mut rules = self.rules.clone();
        for lr in &local.rules {
            if !rules.iter().any(|r| r.id == lr.id) {
                rules.push(lr.clone());
            }
        }

        SharedSettings {
            version: self.version.max(local.version),
            projects,
            rules,
            day_start_hour: self.day_start_hour.or(local.day_start_hour),
            updated_at: match (self.updated_at, local.updated_at) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceConfig {
    #[serde(rename = "dataSourceID")]
    pub data_source_id: String,
    #[serde(rename = "pageURL", default, skip_serializing_if = "Option::is_none")]
    pub page_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMetadata {
    pub title: String,
    pub parent_page_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredDatabase {
    pub config: SourceConfig,
    pub title: String,
    pub last_edited: Option<DateTime<Utc>>,
}

/// Property names and Notion schema definitions matching `YATDCore/Sources/YATDCore/Models.swift`.
pub struct Schema;

impl Schema {
    pub const NAME: &'static str = "Name";
    pub const DONE: &'static str = "Done";
    pub const DATE: &'static str = "Date";
    pub const PRIORITY: &'static str = "Priority";
    pub const REPEAT: &'static str = "Repeat";
    pub const ORDER: &'static str = "Order";
    pub const STARTED: &'static str = "Started";
    pub const FINISHED: &'static str = "Finished";
    pub const PLANNED_START: &'static str = "Plan Start";

    // New v2 properties
    pub const HORIZON: &'static str = "Horizon";
    pub const STATUS: &'static str = "Status";
    pub const PARENT_ID: &'static str = "Parent ID";
    pub const NOTES: &'static str = "Notes";
    pub const SHORT_ID: &'static str = "ID";

    pub const CREATE_OP_ID: &'static str = "YATD Creation ID";
    pub const AGENT_SESSIONS: &'static str = "Agent Sessions";
    pub const AGENTS: &'static str = "Agents";
    pub const MACHINES: &'static str = "Machines";

    pub const SCHEMA_VERSION: u32 = 4;

    /// Properties added safely via `PATCH /v1/data_sources/{id}` to older YATD databases.
    pub fn added_properties() -> Vec<(&'static str, Value)> {
        vec![
            (Self::STARTED, json!({ "date": {} })),
            (Self::FINISHED, json!({ "date": {} })),
            (Self::PLANNED_START, json!({ "date": {} })),
            (
                Self::HORIZON,
                json!({
                    "select": {
                        "options": [
                            { "name": "Daily", "color": "blue" },
                            { "name": "Long-term", "color": "purple" }
                        ]
                    }
                }),
            ),
            (
                Self::STATUS,
                json!({
                    "select": {
                        "options": [
                            { "name": "Open", "color": "gray" },
                            { "name": "Ready", "color": "blue" },
                            { "name": "Started", "color": "yellow" },
                            { "name": "Blocked", "color": "red" },
                            { "name": "Review", "color": "purple" },
                            { "name": "Done", "color": "green" }
                        ]
                    }
                }),
            ),
            (Self::PARENT_ID, json!({ "rich_text": {} })),
            (Self::NOTES, json!({ "rich_text": {} })),
            (Self::CREATE_OP_ID, json!({ "rich_text": {} })),
            (Self::AGENT_SESSIONS, json!({ "rich_text": {} })),
            (Self::AGENTS, json!({ "multi_select": {} })),
            (Self::MACHINES, json!({ "multi_select": {} })),
        ]
    }

    pub fn matches(properties: &serde_json::Map<String, Value>) -> bool {
        let required = [
            (Self::NAME, "title"),
            (Self::DONE, "checkbox"),
            (Self::DATE, "date"),
            (Self::REPEAT, "select"),
        ];
        required.iter().all(|(key, ty)| {
            properties
                .get(*key)
                .and_then(|v| v.get("type"))
                .and_then(|v| v.as_str())
                == Some(*ty)
        })
    }

    pub fn create_database_body(parent_page_id: &str, title: &str, id_prefix: Option<&str>) -> Value {
        let mut props = json!({
            Self::NAME: { "title": {} },
            Self::DONE: { "checkbox": {} },
            Self::DATE: { "date": {} },
            Self::PRIORITY: {
                "select": {
                    "options": [
                        { "name": "High", "color": "red" },
                        { "name": "Medium", "color": "yellow" },
                        { "name": "Low", "color": "gray" }
                    ]
                }
            },
            Self::REPEAT: {
                "select": {
                    "options": [
                        { "name": "Daily", "color": "blue" },
                        { "name": "Weekdays", "color": "purple" }
                    ]
                }
            },
            Self::ORDER: { "number": { "format": "number" } },
            Self::STARTED: { "date": {} },
            Self::FINISHED: { "date": {} },
            Self::PLANNED_START: { "date": {} },
            Self::HORIZON: {
                "select": {
                    "options": [
                        { "name": "Daily", "color": "blue" },
                        { "name": "Long-term", "color": "purple" }
                    ]
                }
            },
            Self::STATUS: {
                "select": {
                    "options": [
                        { "name": "Open", "color": "gray" },
                        { "name": "Ready", "color": "blue" },
                        { "name": "Started", "color": "yellow" },
                        { "name": "Blocked", "color": "red" },
                        { "name": "Review", "color": "purple" },
                        { "name": "Done", "color": "green" }
                    ]
                }
            },
            Self::PARENT_ID: { "rich_text": {} },
            Self::NOTES: { "rich_text": {} },
            Self::CREATE_OP_ID: { "rich_text": {} },
            Self::AGENT_SESSIONS: { "rich_text": {} },
            Self::AGENTS: { "multi_select": {} },
            Self::MACHINES: { "multi_select": {} }
        });

        if let Some(prefix) = id_prefix {
            if let Some(map) = props.as_object_mut() {
                map.insert(
                    Self::SHORT_ID.to_string(),
                    json!({ "unique_id": { "prefix": prefix } }),
                );
            }
        }

        json!({
            "parent": { "type": "page_id", "page_id": parent_page_id },
            "is_inline": true,
            "title": [{ "text": { "content": title } }],
            "initial_data_source": {
                "properties": props
            }
        })
    }
}
