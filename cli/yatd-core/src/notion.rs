use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use tokio::sync::Semaphore;

use crate::coding::{
    extract_id, format_date_string, parse_notion_date, properties_for_changes, properties_for_task,
    rich_text_items, rich_text_plain, task_from_page, tasks_from_query_response, truncate_utf8,
    NotionError,
};
use crate::models::{
    DiscoveredDatabase, Project, ProjectKind, Schema, SharedSettings, SourceConfig, SourceMetadata,
    TaskChange, TodoTask,
};

pub const NOTION_VERSION: &str = "2026-03-11";

#[async_trait]
pub trait NotionTransport: Send + Sync {
    async fn api(&self, path: &str, method: &str, body: Option<Value>) -> Result<Vec<u8>, NotionError>;
}

/// Direct HTTPS transport calling `api.notion.com` with bounded concurrency and `429` retry backoff.
pub struct NotionHttp {
    token: String,
    base_url: String,
    client: reqwest::Client,
    limiter: Arc<Semaphore>,
}

impl NotionHttp {
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_base_url(token, "https://api.notion.com")
    }

    pub fn with_base_url(token: impl Into<String>, base_url: impl Into<String>) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client");
        Self {
            token: token.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client,
            limiter: Arc::new(Semaphore::new(2)),
        }
    }
}

#[async_trait]
impl NotionTransport for NotionHttp {
    async fn api(&self, path: &str, method: &str, body: Option<Value>) -> Result<Vec<u8>, NotionError> {
        let url = format!("{}{}", self.base_url, path);
        let http_method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|e| NotionError::UnexpectedResponse(format!("Bad method {method}: {e}")))?;

        let mut attempt = 0u32;
        loop {
            let _permit = self
                .limiter
                .acquire()
                .await
                .map_err(|_| NotionError::UnexpectedResponse("Semaphore closed".into()))?;

            let mut req = self
                .client
                .request(http_method.clone(), &url)
                .header("Authorization", format!("Bearer {}", self.token))
                .header("Notion-Version", NOTION_VERSION);

            if let Some(ref payload) = body {
                req = req.header("Content-Type", "application/json").json(payload);
            }

            let resp = req
                .send()
                .await
                .map_err(|e| NotionError::UnexpectedResponse(e.to_string()))?;

            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());

            let bytes = resp
                .bytes()
                .await
                .map_err(|e| NotionError::UnexpectedResponse(e.to_string()))?
                .to_vec();

            drop(_permit);

            if status == 429 && attempt < 3 {
                let wait = retry_after.unwrap_or(1 << attempt).min(15);
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }

            if (200..300).contains(&status) {
                return Ok(bytes);
            }

            let message = extract_notion_error(&bytes);
            if status == 429 {
                return Err(NotionError::RateLimited {
                    retry_after_secs: retry_after,
                    body: message,
                });
            }
            return Err(NotionError::HttpFailed {
                status,
                body: message,
            });
        }
    }
}

fn extract_notion_error(data: &[u8]) -> String {
    if let Ok(val) = serde_json::from_slice::<Value>(data) {
        if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
            return msg.to_string();
        }
    }
    truncate_utf8(data, 300)
}

/// Runs the `ntn` CLI subprocess (`ntn api <path> -X <method> -d <json>`).
/// Automatically retries with `NOTION_KEYRING=0` if OS keychain access fails.
pub struct NtnCli {
    pub executable: PathBuf,
    use_file_auth: AtomicBool,
}

impl NtnCli {
    pub fn new(executable: PathBuf) -> Self {
        let initial = std::env::var("NOTION_KEYRING").ok().as_deref() == Some("0");
        Self {
            executable,
            use_file_auth: AtomicBool::new(initial),
        }
    }

    async fn run_once(
        &self,
        path: &str,
        method: &str,
        body: Option<&Value>,
        disable_keyring: bool,
    ) -> Result<Vec<u8>, NotionError> {
        let mut cmd = tokio::process::Command::new(&self.executable);
        cmd.arg("api")
            .arg(path)
            .arg("-X")
            .arg(method)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if disable_keyring {
            cmd.env("NOTION_KEYRING", "0");
        }
        if let Some(payload) = body {
            cmd.arg("-d").arg(payload.to_string());
        }

        let output = tokio::time::timeout(Duration::from_secs(30), cmd.output())
            .await
            .map_err(|_| NotionError::CliFailed {
                status: -1,
                stderr: "ntn timed out after 30s".into(),
            })?
            .map_err(|_| NotionError::CliNotFound)?;

        if output.status.success() {
            Ok(output.stdout)
        } else {
            let err_msg = if output.stderr.is_empty() {
                truncate_utf8(&output.stdout, 300)
            } else {
                truncate_utf8(&output.stderr, 300)
            };
            Err(NotionError::CliFailed {
                status: output.status.code().unwrap_or(-1),
                stderr: err_msg,
            })
        }
    }
}

#[async_trait]
impl NotionTransport for NtnCli {
    async fn api(&self, path: &str, method: &str, body: Option<Value>) -> Result<Vec<u8>, NotionError> {
        let disable_keyring = self.use_file_auth.load(Ordering::Relaxed);
        match self.run_once(path, method, body.as_ref(), disable_keyring).await {
            Ok(data) => Ok(data),
            Err(NotionError::CliFailed { status: _, stderr })
                if !disable_keyring
                    && (stderr.contains("Failed to fetch token from keychain")
                        || stderr.contains("NOTION_KEYRING=0")) =>
            {
                match self.run_once(path, method, body.as_ref(), true).await {
                    Ok(data) => {
                        self.use_file_auth.store(true, Ordering::Relaxed);
                        Ok(data)
                    }
                    Err(NotionError::CliFailed { status: s2, stderr: e2 }) => Err(NotionError::CliFailed {
                        status: s2,
                        stderr: format!(
                            "{e2}\nRun `NOTION_KEYRING=0 ntn login` or `yatd auth set-token <notion_integration_token>`."
                        ),
                    }),
                    Err(other) => Err(other),
                }
            }
            Err(other) => Err(other),
        }
    }
}

pub struct NotionSource {
    pub data_source_id: String,
    pub transport: Arc<dyn NotionTransport>,
}

impl NotionSource {
    pub fn new(data_source_id: impl Into<String>, transport: Arc<dyn NotionTransport>) -> Self {
        Self {
            data_source_id: data_source_id.into(),
            transport,
        }
    }

    pub async fn fetch_open(&self) -> Result<Vec<TodoTask>, NotionError> {
        self.query(json!({
            "property": Schema::DONE,
            "checkbox": { "equals": false }
        }))
        .await
    }

    pub async fn fetch_done_on(&self, day: chrono::NaiveDate) -> Result<Vec<TodoTask>, NotionError> {
        let from = day - chrono::Duration::days(1);
        let to = day + chrono::Duration::days(2);
        let from_str = from.format("%Y-%m-%d").to_string();
        let to_str = to.format("%Y-%m-%d").to_string();
        let tasks = self
            .query(json!({
                "and": [
                    { "property": Schema::DONE, "checkbox": { "equals": true } },
                    { "property": Schema::DATE, "date": { "on_or_after": from_str } },
                    { "property": Schema::DATE, "date": { "before": to_str } }
                ]
            }))
            .await?;

        Ok(tasks
            .into_iter()
            .filter(|t| {
                t.date
                    .as_ref()
                    .map(|d| d.start.with_timezone(&chrono::Local).date_naive() == day)
                    .unwrap_or(false)
            })
            .collect())
    }

    /// Fetches tasks edited on or after `since` (both open and done) for fast delta sync.
    pub async fn fetch_since(&self, since: DateTime<Utc>) -> Result<Vec<TodoTask>, NotionError> {
        let since_str = format_date_string(since, true);
        self.query(json!({
            "timestamp": "last_edited_time",
            "last_edited_time": { "on_or_after": since_str }
        }))
        .await
    }

    pub async fn open_tasks_titled(&self, title: &str) -> Result<Vec<TodoTask>, NotionError> {
        self.query(json!({
            "and": [
                { "property": Schema::NAME, "title": { "equals": title } },
                { "property": Schema::DONE, "checkbox": { "equals": false } }
            ]
        }))
        .await
    }

    async fn query(&self, filter: Value) -> Result<Vec<TodoTask>, NotionError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut body = Map::new();
            body.insert("filter".to_string(), filter.clone());
            body.insert("page_size".to_string(), json!(100));
            if let Some(ref c) = cursor {
                body.insert("start_cursor".to_string(), Value::String(c.clone()));
            }
            let path = format!("/v1/data_sources/{}/query", self.data_source_id);
            let data = self
                .transport
                .api(&path, "POST", Some(Value::Object(body)))
                .await?;
            let page = tasks_from_query_response(&data)?;
            for mut t in page.tasks {
                t.project_id = Some(self.data_source_id.clone());
                all.push(t);
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        Ok(all)
    }

    /// The same persisted operation UUID is written on the page and queried before
    /// posting again. This also recovers a page whose POST response was lost.
    pub async fn create_idempotent(&self, task: &TodoTask, op_id: &str) -> Result<TodoTask, NotionError> {
        let existing = self.query(json!({
            "property": Schema::CREATE_OP_ID,
            "rich_text": { "equals": op_id }
        })).await?;
        if let Some(created) = existing.into_iter().min_by_key(|t| (t.created_time, t.id.clone())) {
            return Ok(created);
        }
        // A different client may have already created the same unfinished task.
        if !task.done {
            let existing = self.open_tasks_titled(&task.title).await?;
            if let Some(created) = existing.into_iter()
                .filter(|t| t.matches_open_draft(task))
                .min_by_key(|t| (t.created_time, t.id.clone())) {
                return Ok(created);
            }
        }
        self.create_with_operation(task, Some(op_id)).await
    }

    pub async fn create(&self, task: &TodoTask) -> Result<TodoTask, NotionError> {
        self.create_with_operation(task, None).await
    }

    async fn create_with_operation(&self, task: &TodoTask, op_id: Option<&str>) -> Result<TodoTask, NotionError> {
        let mut properties = properties_for_task(task);
        if let Some(op_id) = op_id {
            properties.insert(Schema::CREATE_OP_ID.into(), json!({ "rich_text": rich_text_items(op_id, 2000) }));
        }
        let body = json!({
            "parent": { "type": "data_source_id", "data_source_id": self.data_source_id },
            "properties": Value::Object(properties)
        });
        let data = self.transport.api("/v1/pages", "POST", Some(body)).await?;
        let page: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let mut created = task_from_page(&page)
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        created.project_id = Some(self.data_source_id.clone());
        Ok(created)
    }

    pub async fn update(&self, page_id: &str, changes: &[TaskChange]) -> Result<(), NotionError> {
        if changes.is_empty() {
            return Ok(());
        }
        let body = json!({
            "properties": Value::Object(properties_for_changes(changes))
        });
        let path = format!("/v1/pages/{page_id}");
        self.transport.api(&path, "PATCH", Some(body)).await?;
        Ok(())
    }

    pub async fn trash(&self, page_id: &str) -> Result<(), NotionError> {
        let path = format!("/v1/pages/{page_id}");
        self.transport
            .api(&path, "PATCH", Some(json!({ "in_trash": true })))
            .await?;
        Ok(())
    }

    pub async fn restore(&self, page_id: &str) -> Result<Option<TodoTask>, NotionError> {
        let path = format!("/v1/pages/{page_id}");
        let data = self
            .transport
            .api(&path, "PATCH", Some(json!({ "in_trash": false })))
            .await?;
        let page: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let mut restored = task_from_page(&page);
        if let Some(ref mut t) = restored {
            t.project_id = Some(self.data_source_id.clone());
        }
        Ok(restored)
    }

    pub async fn metadata(&self) -> Result<SourceMetadata, NotionError> {
        let path = format!("/v1/data_sources/{}", self.data_source_id);
        let data = self.transport.api(&path, "GET", None).await?;
        let ds: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let title = rich_text_plain(ds.get("title"));
        let parent_page_id = ds
            .get("database_parent")
            .and_then(|v| v.get("page_id"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        Ok(SourceMetadata {
            title,
            parent_page_id,
        })
    }

    pub async fn ensure_schema(&self) -> Result<(), NotionError> {
        let path = format!("/v1/data_sources/{}", self.data_source_id);
        let data = self.transport.api(&path, "GET", None).await?;
        let ds: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let existing = ds
            .get("properties")
            .and_then(|v| v.as_object())
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;

        let mut missing = Map::new();
        for (k, v) in Schema::added_properties() {
            if !existing.contains_key(k) {
                missing.insert(k.to_string(), v);
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        self.transport
            .api(&path, "PATCH", Some(json!({ "properties": Value::Object(missing) })))
            .await?;
        Ok(())
    }

    pub async fn page_info(
        page_id: &str,
        transport: &dyn NotionTransport,
    ) -> Result<SourceMetadata, NotionError> {
        let path = format!("/v1/pages/{page_id}");
        let data = transport.api(&path, "GET", None).await?;
        let page: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let props = page.get("properties").and_then(|v| v.as_object());
        let title = props
            .and_then(|map| {
                map.values()
                    .find(|v| v.get("type").and_then(|t| t.as_str()) == Some("title"))
            })
            .map(|prop| rich_text_plain(prop.get("title")))
            .unwrap_or_default();
        let parent_page_id = page
            .get("parent")
            .and_then(|v| v.get("page_id"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        Ok(SourceMetadata {
            title,
            parent_page_id,
        })
    }

    pub async fn bootstrap(
        transport: &dyn NotionTransport,
        parent_page_id: Option<&str>,
    ) -> Result<SourceConfig, NotionError> {
        Self::create_page_with_database(transport, parent_page_id, "YATD", "✅", "Tasks", Some("YATD"))
            .await
    }

    pub async fn create_project(
        name: &str,
        kind: ProjectKind,
        parent_page_id: &str,
        transport: &dyn NotionTransport,
    ) -> Result<Project, NotionError> {
        let emoji = match kind {
            ProjectKind::Global => "🌐",
            ProjectKind::Personal => "🏠",
            ProjectKind::Project => "📁",
        };
        let short_key = derive_short_key(name, kind);
        let id_prefix = derive_id_prefix(name, kind);
        let cfg = Self::create_page_with_database(
            transport,
            Some(parent_page_id),
            name,
            emoji,
            name,
            Some(&id_prefix),
        )
        .await?;
        Ok(Project {
            data_source_id: cfg.data_source_id,
            name: name.to_string(),
            page_url: cfg.page_url,
            kind,
            short_key: Some(short_key),
            git_remotes: Vec::new(),
            always_surface_reminders: matches!(kind, ProjectKind::Global | ProjectKind::Personal),
            color: None,
        })
    }

    async fn create_page_with_database(
        transport: &dyn NotionTransport,
        parent_page_id: Option<&str>,
        page_title: &str,
        emoji: &str,
        db_title: &str,
        id_prefix: Option<&str>,
    ) -> Result<SourceConfig, NotionError> {
        let parent = match parent_page_id {
            Some(id) => json!({ "type": "page_id", "page_id": id }),
            None => json!({ "type": "workspace", "workspace": true }),
        };
        let page_data = transport
            .api(
                "/v1/pages",
                "POST",
                Some(json!({
                    "parent": parent,
                    "icon": { "type": "emoji", "emoji": emoji },
                    "properties": {
                        "title": { "title": [{ "text": { "content": page_title } }] }
                    }
                })),
            )
            .await?;
        let page: Value = serde_json::from_slice(&page_data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&page_data, 300)))?;
        let page_id = page
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&page_data, 300)))?;

        let db_data = match transport
            .api(
                "/v1/databases",
                "POST",
                Some(Schema::create_database_body(page_id, db_title, id_prefix)),
            )
            .await
        {
            Ok(data) => data,
            Err(err) => {
                // Clean up the empty wrapper page if database creation failed.
                let _ = transport
                    .api(&format!("/v1/pages/{page_id}"), "PATCH", Some(json!({ "in_trash": true })))
                    .await;
                return Err(err);
            }
        };
        let db: Value = serde_json::from_slice(&db_data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&db_data, 300)))?;
        let ds_id = db
            .get("data_sources")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&db_data, 300)))?;

        Ok(SourceConfig {
            data_source_id: ds_id.to_string(),
            page_url: page.get("url").and_then(|v| v.as_str()).map(ToString::to_string),
        })
    }

    pub async fn discover(transport: &dyn NotionTransport) -> Result<Vec<DiscoveredDatabase>, NotionError> {
        let mut found = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut body = Map::new();
            body.insert(
                "filter".to_string(),
                json!({ "property": "object", "value": "data_source" }),
            );
            body.insert("page_size".to_string(), json!(100));
            if let Some(ref c) = cursor {
                body.insert("start_cursor".to_string(), Value::String(c.clone()));
            }
            let data = transport
                .api("/v1/search", "POST", Some(Value::Object(body)))
                .await?;
            let root: Value = serde_json::from_slice(&data)
                .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
            let results = root
                .get("results")
                .and_then(|v| v.as_array())
                .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;

            for ds in results {
                let Some(id) = ds.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                if ds.get("in_trash").and_then(|v| v.as_bool()) == Some(true) {
                    continue;
                }
                let Some(props) = ds.get("properties").and_then(|v| v.as_object()) else {
                    continue;
                };
                if !Schema::matches(props) {
                    continue;
                }
                let title = rich_text_plain(ds.get("title"));
                let last_edited = ds
                    .get("last_edited_time")
                    .and_then(|v| v.as_str())
                    .and_then(parse_notion_date)
                    .map(|(dt, _)| dt);
                found.push(DiscoveredDatabase {
                    config: SourceConfig {
                        data_source_id: id.to_string(),
                        page_url: ds.get("url").and_then(|v| v.as_str()).map(ToString::to_string),
                    },
                    title: if title.is_empty() {
                        "Untitled".to_string()
                    } else {
                        title
                    },
                    last_edited,
                });
            }

            cursor = if root.get("has_more").and_then(|v| v.as_bool()) == Some(true) {
                root.get("next_cursor")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
            } else {
                None
            };
            if cursor.is_none() {
                break;
            }
        }
        found.sort_by(|a, b| b.last_edited.cmp(&a.last_edited));
        Ok(found)
    }

    pub async fn resolve(input: &str, transport: &dyn NotionTransport) -> Result<SourceConfig, NotionError> {
        let id = extract_id(input).ok_or(NotionError::NotConfigured)?;
        if let Ok(data) = transport.api(&format!("/v1/data_sources/{id}"), "GET", None).await {
            if let Ok(obj) = serde_json::from_slice::<Value>(&data) {
                if obj.get("object").and_then(|v| v.as_str()) == Some("data_source") {
                    return Ok(SourceConfig {
                        data_source_id: id,
                        page_url: Some(input.to_string()),
                    });
                }
            }
        }
        if let Ok(data) = transport.api(&format!("/v1/pages/{id}"), "GET", None).await {
            if let Ok(obj) = serde_json::from_slice::<Value>(&data) {
                if obj.get("object").and_then(|v| v.as_str()) == Some("page") {
                    return Self::bootstrap(transport, Some(&id)).await;
                }
            }
        }
        let data = transport
            .api(&format!("/v1/databases/{id}"), "GET", None)
            .await?;
        let db: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let ds_id = db
            .get("data_sources")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        Ok(SourceConfig {
            data_source_id: ds_id.to_string(),
            page_url: Some(input.to_string()),
        })
    }
}

fn derive_short_key(name: &str, kind: ProjectKind) -> String {
    match kind {
        ProjectKind::Global => "g".to_string(),
        ProjectKind::Personal => "p".to_string(),
        ProjectKind::Project => {
            let cleaned: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(6)
                .collect::<String>()
                .to_ascii_lowercase();
            if cleaned.is_empty() {
                "proj".to_string()
            } else {
                cleaned
            }
        }
    }
}

/// Derives a Notion `unique_id` prefix (2-10 chars: ASCII letter, then letters/digits/hyphens).
pub fn derive_id_prefix(name: &str, kind: ProjectKind) -> String {
    match kind {
        ProjectKind::Global => "GLB".to_string(),
        ProjectKind::Personal => "PER".to_string(),
        ProjectKind::Project => {
            let filtered: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .skip_while(|c| !c.is_ascii_alphabetic())
                .take(10)
                .collect::<String>()
                .to_ascii_uppercase();
            if filtered.is_empty() {
                "PRJ".to_string()
            } else if filtered.len() == 1 {
                format!("{filtered}T")
            } else {
                filtered
            }
        }
    }
}

/// Reads and writes `"YATD settings"` toggle JSON code block on the root YATD page,
/// matching `YATDCore/Sources/YATDCore/SharedSettings.swift`.
pub struct NotionSettingsDocument {
    pub root_page_id: String,
    pub transport: Arc<dyn NotionTransport>,
}

pub struct LoadedSettings {
    pub settings: Option<SharedSettings>,
    pub code_block_id: Option<String>,
}

impl NotionSettingsDocument {
    pub const TOGGLE_TITLE: &'static str = "YATD settings";

    pub fn new(root_page_id: impl Into<String>, transport: Arc<dyn NotionTransport>) -> Self {
        Self {
            root_page_id: root_page_id.into(),
            transport,
        }
    }

    pub async fn load(&self) -> Result<LoadedSettings, NotionError> {
        let top = self.children(&self.root_page_id).await?;
        let Some(toggle) = top.into_iter().find(|b| is_settings_toggle(b)) else {
            return Ok(LoadedSettings {
                settings: None,
                code_block_id: None,
            });
        };
        let Some(toggle_id) = toggle.get("id").and_then(|v| v.as_str()) else {
            return Ok(LoadedSettings {
                settings: None,
                code_block_id: None,
            });
        };
        let kids = self.children(toggle_id).await?;
        let Some(code) = kids
            .into_iter()
            .find(|b| b.get("type").and_then(|v| v.as_str()) == Some("code"))
        else {
            return Ok(LoadedSettings {
                settings: None,
                code_block_id: None,
            });
        };
        let code_id = code.get("id").and_then(|v| v.as_str()).map(ToString::to_string);
        let text = rich_text_plain(code.get("code").and_then(|c| c.get("rich_text")));
        let settings = serde_json::from_str::<SharedSettings>(&text).ok();
        Ok(LoadedSettings {
            settings,
            code_block_id: code_id,
        })
    }

    pub async fn save(
        &self,
        settings: &SharedSettings,
        code_block_id: Option<&str>,
    ) -> Result<String, NotionError> {
        let json_str = serde_json::to_string_pretty(settings)
            .map_err(|e| NotionError::UnexpectedResponse(e.to_string()))?;
        let code_obj = json!({
            "language": "json",
            "rich_text": rich_text_items(&json_str, 2000)
        });

        if let Some(cid) = code_block_id {
            self.transport
                .api(
                    &format!("/v1/blocks/{cid}"),
                    "PATCH",
                    Some(json!({ "code": code_obj })),
                )
                .await?;
            return Ok(cid.to_string());
        }

        let body = json!({
            "children": [{
                "type": "toggle",
                "toggle": {
                    "rich_text": [{ "type": "text", "text": { "content": Self::TOGGLE_TITLE } }],
                    "color": "gray",
                    "children": [
                        {
                            "type": "paragraph",
                            "paragraph": {
                                "rich_text": [{
                                    "type": "text",
                                    "text": { "content": "Projects and schedule shared by YATD on all your devices. Edited by the app." }
                                }]
                            }
                        },
                        {
                            "type": "code",
                            "code": code_obj
                        }
                    ]
                }
            }]
        });

        let data = self
            .transport
            .api(
                &format!("/v1/blocks/{}/children", self.root_page_id),
                "PATCH",
                Some(body),
            )
            .await?;
        let root: Value = serde_json::from_slice(&data)
            .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
        let toggle_id = root
            .get("results")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.iter().find(|b| is_settings_toggle(b)))
            .and_then(|b| b.get("id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;

        let kids = self.children(toggle_id).await?;
        let code_id = kids
            .into_iter()
            .find(|b| b.get("type").and_then(|v| v.as_str()) == Some("code"))
            .and_then(|b| b.get("id").and_then(|v| v.as_str()).map(ToString::to_string))
            .ok_or_else(|| NotionError::UnexpectedResponse("Missing code block in settings toggle".into()))?;
        Ok(code_id)
    }

    async fn children(&self, block_id: &str) -> Result<Vec<Value>, NotionError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut path = format!("/v1/blocks/{block_id}/children?page_size=100");
            if let Some(ref c) = cursor {
                path.push_str("&start_cursor=");
                path.push_str(c);
            }
            let data = self.transport.api(&path, "GET", None).await?;
            let root: Value = serde_json::from_slice(&data)
                .map_err(|_| NotionError::UnexpectedResponse(truncate_utf8(&data, 300)))?;
            if let Some(arr) = root.get("results").and_then(|v| v.as_array()) {
                all.extend(arr.iter().cloned());
            }
            cursor = if root.get("has_more").and_then(|v| v.as_bool()) == Some(true) {
                root.get("next_cursor")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
            } else {
                None
            };
            if cursor.is_none() {
                break;
            }
        }
        Ok(all)
    }
}

fn is_settings_toggle(block: &Value) -> bool {
    block.get("type").and_then(|v| v.as_str()) == Some("toggle")
        && rich_text_plain(block.get("toggle").and_then(|t| t.get("rich_text")))
            == NotionSettingsDocument::TOGGLE_TITLE
}
