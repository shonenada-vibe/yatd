use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde_json::{json, Map, Value};
use thiserror::Error;

use crate::models::{
    AgentSession, Horizon, Priority, Repeat, Schema, TaskChange, TaskDate, TaskStatus, TodoTask,
};

#[derive(Debug, Error)]
pub enum NotionError {
    #[error("Unexpected Notion response: {0}")]
    UnexpectedResponse(String),
    #[error("Couldn't find the `ntn` CLI. Install it or set its path in config.")]
    CliNotFound,
    #[error("ntn exited with {status}: {stderr}")]
    CliFailed { status: i32, stderr: String },
    #[error("No Notion database configured yet.")]
    NotConfigured,
    #[error("Add a Notion integration token (`yatd auth set-token <token>`) or sign in with `ntn login`.")]
    NotSignedIn,
    #[error("Notion error {status}: {body}")]
    HttpFailed { status: u16, body: String },
    #[error("Rate limited by Notion (429)")]
    RateLimited { retry_after_secs: Option<u64>, body: String },
}

pub struct QueryPageResult {
    pub tasks: Vec<TodoTask>,
    pub next_cursor: Option<String>,
}

pub fn tasks_from_query_response(data: &[u8]) -> Result<QueryPageResult, NotionError> {
    let root: Value = serde_json::from_slice(data)
        .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(data, 300)))?;
    let results = root
        .get("results")
        .and_then(|v| v.as_array())
        .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(data, 300)))?;

    let next_cursor = if root.get("has_more").and_then(|v| v.as_bool()) == Some(true) {
        root.get("next_cursor")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
    } else {
        None
    };

    let tasks = results.iter().filter_map(task_from_page).collect();
    Ok(QueryPageResult { tasks, next_cursor })
}

pub fn task_from_page(page: &Value) -> Option<TodoTask> {
    let id = page.get("id")?.as_str()?.to_string();
    if page.get("in_trash").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let props = page.get("properties")?.as_object()?;

    let title = rich_text_plain(props.get(Schema::NAME).and_then(|v| v.get("title")));
    let done = props
        .get(Schema::DONE)
        .and_then(|v| v.get("checkbox"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let priority = select_name(props.get(Schema::PRIORITY)).and_then(Priority::from_str_opt);
    let repeat = select_name(props.get(Schema::REPEAT)).and_then(Repeat::from_str_opt);
    let order = props.get(Schema::ORDER).and_then(|v| v.get("number")).and_then(|v| v.as_f64());

    let date = parse_task_date(props.get(Schema::DATE));
    let started_at = parse_datetime_prop(props.get(Schema::STARTED));
    let finished_at = parse_datetime_prop(props.get(Schema::FINISHED));
    let planned_start = parse_datetime_prop(props.get(Schema::PLANNED_START));

    let created_time = page
        .get("created_time")
        .and_then(|v| v.as_str())
        .and_then(parse_notion_date)
        .map(|(dt, _)| dt)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    let last_edited_time = page
        .get("last_edited_time")
        .and_then(|v| v.as_str())
        .and_then(parse_notion_date)
        .map(|(dt, _)| dt);
    let url = page.get("url").and_then(|v| v.as_str()).map(ToString::to_string);

    let horizon = select_name(props.get(Schema::HORIZON))
        .and_then(Horizon::from_str_opt)
        .unwrap_or_else(|| {
            // Backward compatibility: undated legacy tasks without Horizon behave as Long-term only if explicitly tagged;
            // default legacy behavior treats undated tasks as Daily/Someday unless Horizon is Long-term.
            Horizon::Daily
        });

    let status = select_name(props.get(Schema::STATUS))
        .and_then(TaskStatus::from_str_opt)
        .unwrap_or_else(|| {
            if done {
                TaskStatus::Done
            } else if started_at.is_some() {
                TaskStatus::Started
            } else {
                TaskStatus::Open
            }
        });

    let parent_id = props
        .get(Schema::PARENT_ID)
        .and_then(|v| v.get("rich_text"))
        .map(|rt| rich_text_plain(Some(rt)))
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string());

    let notes = props
        .get(Schema::NOTES)
        .and_then(|v| v.get("rich_text"))
        .map(|rt| rich_text_plain(Some(rt)))
        .filter(|s| !s.is_empty());

    let short_id = parse_unique_id(props.get(Schema::SHORT_ID));

    let agent_sessions = props
        .get(Schema::AGENT_SESSIONS)
        .and_then(|v| v.get("rich_text"))
        .map(|rt| rich_text_plain(Some(rt)))
        .filter(|s| !s.trim().is_empty())
        .and_then(|raw| serde_json::from_str::<Vec<AgentSession>>(&raw).ok())
        .unwrap_or_default();

    Some(TodoTask {
        id,
        title,
        done,
        date,
        priority,
        repeat,
        order,
        started_at,
        finished_at,
        planned_start,
        created_time,
        last_edited_time,
        url,
        project_id: None,
        horizon,
        status,
        parent_id,
        notes,
        short_id,
        agent_sessions,
    })
}

fn parse_unique_id(prop: Option<&Value>) -> Option<String> {
    let uid = prop?.get("unique_id")?;
    let number = uid.get("number")?.as_u64()?;
    match uid.get("prefix").and_then(|v| v.as_str()) {
        Some(prefix) if !prefix.is_empty() => Some(format!("{prefix}-{number}")),
        _ => Some(number.to_string()),
    }
}

pub fn rich_text_plain(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(|v| v.as_array()) else {
        return String::new();
    };
    arr.iter()
        .filter_map(|item| {
            item.get("plain_text")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("text").and_then(|t| t.get("content")).and_then(|v| v.as_str()))
        })
        .collect::<Vec<_>>()
        .join("")
}

pub fn rich_text_items(text: &str, chunk: usize) -> Value {
    if text.is_empty() {
        return json!([]);
    }
    let mut items = Vec::new();
    let mut buf = String::new();
    let mut count = 0;
    for ch in text.chars() {
        buf.push(ch);
        count += 1;
        if count >= chunk {
            items.push(json!({ "type": "text", "text": { "content": buf } }));
            buf.clear();
            count = 0;
        }
    }
    if !buf.is_empty() {
        items.push(json!({ "type": "text", "text": { "content": buf } }));
    }
    Value::Array(items)
}

fn select_name(prop: Option<&Value>) -> Option<&str> {
    prop?.get("select")?.get("name")?.as_str()
}

fn parse_task_date(prop: Option<&Value>) -> Option<TaskDate> {
    let d = prop?.get("date")?;
    let start_str = d.get("start")?.as_str()?;
    let (start, has_time) = parse_notion_date(start_str)?;
    let end = d
        .get("end")
        .and_then(|v| v.as_str())
        .and_then(parse_notion_date)
        .map(|(dt, _)| dt);
    Some(TaskDate { start, end, has_time })
}

fn parse_datetime_prop(prop: Option<&Value>) -> Option<DateTime<Utc>> {
    let s = prop?.get("date")?.get("start")?.as_str()?;
    parse_notion_date(s).map(|(dt, _)| dt)
}

/// Parses `YYYY-MM-DD` (local all-day midnight) or ISO 8601 date-time.
pub fn parse_notion_date(s: &str) -> Option<(DateTime<Utc>, bool)> {
    if s.len() == 10 {
        let day = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
        let naive = day.and_time(NaiveTime::MIN);
        let local_dt = Local.from_local_datetime(&naive).earliest()?;
        return Some((local_dt.with_timezone(&Utc), false));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some((dt.with_timezone(&Utc), true));
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        let local_dt = Local.from_local_datetime(&naive).earliest()?;
        return Some((local_dt.with_timezone(&Utc), true));
    }
    None
}

pub fn format_date_string(dt: DateTime<Utc>, has_time: bool) -> String {
    let local_dt = dt.with_timezone(&Local);
    if has_time {
        local_dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    } else {
        local_dt.format("%Y-%m-%d").to_string()
    }
}

pub fn date_property(date: Option<&TaskDate>) -> Value {
    match date {
        None => json!({ "date": Value::Null }),
        Some(d) => {
            let mut obj = Map::new();
            obj.insert(
                "start".to_string(),
                Value::String(format_date_string(d.start, d.has_time)),
            );
            if let Some(end) = d.end {
                obj.insert(
                    "end".to_string(),
                    Value::String(format_date_string(end, d.has_time)),
                );
            }
            json!({ "date": Value::Object(obj) })
        }
    }
}

pub fn timestamp_property(dt: Option<DateTime<Utc>>) -> Value {
    let td = dt.map(|s| TaskDate {
        start: s,
        end: None,
        has_time: true,
    });
    date_property(td.as_ref())
}

pub fn properties_for_task(task: &TodoTask) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert(
        Schema::NAME.to_string(),
        json!({ "title": [{ "text": { "content": task.title } }] }),
    );
    p.insert(Schema::DONE.to_string(), json!({ "checkbox": task.done }));
    p.insert(
        Schema::HORIZON.to_string(),
        json!({ "select": { "name": task.horizon.as_str() } }),
    );
    p.insert(
        Schema::STATUS.to_string(),
        json!({ "select": { "name": task.status.as_str() } }),
    );

    if let Some(ref date) = task.date {
        p.insert(Schema::DATE.to_string(), date_property(Some(date)));
    }
    if let Some(priority) = task.priority {
        p.insert(
            Schema::PRIORITY.to_string(),
            json!({ "select": { "name": priority.as_str() } }),
        );
    }
    if let Some(repeat) = task.repeat {
        p.insert(
            Schema::REPEAT.to_string(),
            json!({ "select": { "name": repeat.as_str() } }),
        );
    }
    if let Some(order) = task.order {
        p.insert(Schema::ORDER.to_string(), json!({ "number": order }));
    }
    if let Some(started) = task.started_at {
        p.insert(Schema::STARTED.to_string(), timestamp_property(Some(started)));
    }
    if let Some(finished) = task.finished_at {
        p.insert(Schema::FINISHED.to_string(), timestamp_property(Some(finished)));
    }
    if let Some(planned) = task.planned_start {
        p.insert(
            Schema::PLANNED_START.to_string(),
            timestamp_property(Some(planned)),
        );
    }
    if let Some(ref parent_id) = task.parent_id {
        p.insert(
            Schema::PARENT_ID.to_string(),
            json!({ "rich_text": rich_text_items(parent_id, 2000) }),
        );
    }
    if let Some(ref notes) = task.notes {
        p.insert(
            Schema::NOTES.to_string(),
            json!({ "rich_text": rich_text_items(notes, 2000) }),
        );
    }
    if !task.agent_sessions.is_empty() {
        insert_agent_session_properties(&mut p, &task.agent_sessions);
    }
    p
}

fn sanitize_multi_select_option(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .replace(',', "-")
        .chars()
        .take(100)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn multi_select_value<'a>(items: impl Iterator<Item = &'a str>) -> Value {
    let mut seen = Vec::new();
    let mut options = Vec::new();
    for item in items {
        let Some(opt) = sanitize_multi_select_option(item) else {
            continue;
        };
        let lower = opt.to_ascii_lowercase();
        if !seen.contains(&lower) {
            seen.push(lower);
            options.push(json!({ "name": opt }));
        }
    }
    json!({ "multi_select": options })
}

pub fn insert_agent_session_properties(p: &mut Map<String, Value>, sessions: &[AgentSession]) {
    if sessions.is_empty() {
        p.insert(
            Schema::AGENT_SESSIONS.to_string(),
            json!({ "rich_text": [] }),
        );
        p.insert(Schema::AGENTS.to_string(), json!({ "multi_select": [] }));
        p.insert(Schema::MACHINES.to_string(), json!({ "multi_select": [] }));
        return;
    }
    let json_text = serde_json::to_string(sessions).unwrap_or_else(|_| "[]".into());
    p.insert(
        Schema::AGENT_SESSIONS.to_string(),
        json!({ "rich_text": rich_text_items(&json_text, 2000) }),
    );
    p.insert(
        Schema::AGENTS.to_string(),
        multi_select_value(sessions.iter().map(|s| s.agent.as_str())),
    );
    p.insert(
        Schema::MACHINES.to_string(),
        multi_select_value(sessions.iter().filter_map(|s| s.machine.as_deref())),
    );
}

pub fn properties_for_changes(changes: &[TaskChange]) -> Map<String, Value> {
    let mut p = Map::new();
    for change in changes {
        match change {
            TaskChange::Done(done) => {
                p.insert(Schema::DONE.to_string(), json!({ "checkbox": *done }));
            }
            TaskChange::Date(date) => {
                p.insert(Schema::DATE.to_string(), date_property(date.as_ref()));
            }
            TaskChange::StartedAt(dt) => {
                p.insert(Schema::STARTED.to_string(), timestamp_property(*dt));
            }
            TaskChange::FinishedAt(dt) => {
                p.insert(Schema::FINISHED.to_string(), timestamp_property(*dt));
            }
            TaskChange::PlannedStart(dt) => {
                p.insert(Schema::PLANNED_START.to_string(), timestamp_property(*dt));
            }
            TaskChange::Horizon(h) => {
                p.insert(
                    Schema::HORIZON.to_string(),
                    json!({ "select": { "name": h.as_str() } }),
                );
            }
            TaskChange::Status(s) => {
                p.insert(
                    Schema::STATUS.to_string(),
                    json!({ "select": { "name": s.as_str() } }),
                );
            }
            TaskChange::ParentId(parent) => {
                let items = parent
                    .as_deref()
                    .map(|s| rich_text_items(s, 2000))
                    .unwrap_or_else(|| json!([]));
                p.insert(Schema::PARENT_ID.to_string(), json!({ "rich_text": items }));
            }
            TaskChange::Notes(notes) => {
                let items = notes
                    .as_deref()
                    .map(|s| rich_text_items(s, 2000))
                    .unwrap_or_else(|| json!([]));
                p.insert(Schema::NOTES.to_string(), json!({ "rich_text": items }));
            }
            TaskChange::Title(title) => {
                p.insert(
                    Schema::NAME.to_string(),
                    json!({ "title": [{ "text": { "content": title } }] }),
                );
            }
            TaskChange::Priority(priority) => {
                let val = match priority {
                    Some(pr) => json!({ "select": { "name": pr.as_str() } }),
                    None => json!({ "select": Value::Null }),
                };
                p.insert(Schema::PRIORITY.to_string(), val);
            }
            TaskChange::AgentSessions(sessions) => {
                insert_agent_session_properties(&mut p, sessions);
            }
        }
    }
    p
}

/// Extracts a Notion ID (32 hex chars, dashed or bare) from a URL or raw ID and returns it dashed.
pub fn extract_id(input: &str) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    // Scan for dashed 8-4-4-4-12 UUID not bounded by hex chars.
    if bytes.len() >= 36 {
        for i in 0..=bytes.len() - 36 {
            let prev_hex = i > 0 && bytes[i - 1].is_ascii_hexdigit();
            let next_hex = i + 36 < bytes.len() && bytes[i + 36].is_ascii_hexdigit();
            if prev_hex || next_hex {
                continue;
            }
            let slice = &lower[i..i + 36];
            if is_dashed_uuid(slice) {
                return Some(slice.to_string());
            }
        }
    }

    // Scan for bare 32 hex chars not bounded by hex chars.
    if bytes.len() >= 32 {
        for i in 0..=bytes.len() - 32 {
            let prev_hex = i > 0 && bytes[i - 1].is_ascii_hexdigit();
            let next_hex = i + 32 < bytes.len() && bytes[i + 32].is_ascii_hexdigit();
            if prev_hex || next_hex {
                continue;
            }
            let slice = &lower[i..i + 32];
            if slice.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(format!(
                    "{}-{}-{}-{}-{}",
                    &slice[0..8],
                    &slice[8..12],
                    &slice[12..16],
                    &slice[16..20],
                    &slice[20..32]
                ));
            }
        }
    }

    None
}

fn is_dashed_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (idx, &ch) in b.iter().enumerate() {
        let is_dash = matches!(idx, 8 | 13 | 18 | 23);
        if is_dash {
            if ch != b'-' {
                return false;
            }
        } else if !ch.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

pub fn truncate_utf8(data: &[u8], max_chars: usize) -> String {
    let s = String::from_utf8_lossy(data);
    s.chars().take(max_chars).collect()
}
