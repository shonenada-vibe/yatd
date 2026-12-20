pub mod coding;
pub mod config;
pub mod git;
pub mod models;
pub mod notion;
pub mod planner;
pub mod quick_add;
pub mod store;

pub use coding::{extract_id, tasks_from_query_response, NotionError};
pub use config::{
    config_dir, data_dir, detect_hostname, resolve_agent_sync_scope, resolve_auth,
    resolve_machine_name, runtime_dir, AgentSyncScope, ConnectionMode, LocalConfig, ResolvedAuth,
};
pub use git::{detect_repo, match_project_for_repo, normalize_remote, RepoContext};
pub use models::{
    AgentSession, DiscoveredDatabase, Priority, Project, ProjectKind, Repeat, ScheduleRule, Schema,
    SharedSettings, SourceConfig, SourceMetadata, TaskChange, TaskDate, TaskStatus, TodoTask,
};
pub use notion::{NotionHttp, NotionSettingsDocument, NotionSource, NotionTransport, NtnCli};
pub use planner::{active_project_ids, Bucket, Planner};
pub use quick_add::QuickAdd;
pub use store::{FlushReport, LocalStore, QueuedMutation, StoreSnapshot, SyncEngine};

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use chrono::{Local, NaiveDate, NaiveTime, TimeZone, Utc};
    use serde_json::{json, Value};
    use uuid::Uuid;

    use super::*;

    #[test]
    fn parses_existing_swift_query_fixture() {
        let bytes = include_bytes!("../../../YATDCore/Tests/YATDCoreTests/Fixtures/query.json");
        let page = tasks_from_query_response(bytes).expect("parse fixture");
        assert!(page.next_cursor.is_none());
        assert_eq!(page.tasks.len(), 4);

        assert_eq!(page.tasks[0].title, "Read 20 pages");
        assert_eq!(page.tasks[0].repeat, Some(Repeat::Daily));
        assert!(!page.tasks[0].done);

        assert_eq!(page.tasks[1].title, "Overdue thing");
        assert!(page.tasks[1].repeat.is_none());

        assert_eq!(page.tasks[2].title, "Standup");
        assert_eq!(page.tasks[2].repeat, Some(Repeat::Weekdays));
        assert!(page.tasks[2].date.as_ref().unwrap().has_time);

        assert_eq!(page.tasks[3].title, "Try YATD");
        assert_eq!(page.tasks[3].priority, Some(Priority::High));
    }

    #[test]
    fn shared_settings_v1_backward_compat_and_v2_merge() {
        let v1_json = r#"{
            "version": 1,
            "dayStartHour": 5,
            "projects": [
                { "dataSourceID": "ds-1", "name": "Work", "pageURL": "https://notion.so/ds1" }
            ],
            "rules": [
                {
                    "id": "11111111-1111-1111-1111-111111111111",
                    "weekdays": [2, 3, 4, 5, 6],
                    "startMinute": 540,
                    "endMinute": 1080,
                    "projectIDs": ["ds-1"]
                }
            ]
        }"#;
        let remote: SharedSettings = serde_json::from_str(v1_json).expect("decode v1");
        assert_eq!(remote.version, 1);
        assert_eq!(remote.projects[0].kind, ProjectKind::Project);
        assert!(remote.projects[0].git_remotes.is_empty());

        let mut local = SharedSettings::default();
        let mut work = Project::new("ds-1", "Work");
        work.git_remotes.push("github.com/shonenada/work".into());
        let mut global = Project::new("ds-g", "Global");
        global.kind = ProjectKind::Global;
        local.projects = vec![work, global];

        let merged = remote.merged_with_local(&local);
        assert_eq!(merged.version, 2);
        assert_eq!(merged.projects.len(), 2);
        assert_eq!(
            merged.projects[0].git_remotes,
            vec!["github.com/shonenada/work".to_string()]
        );
        assert_eq!(merged.projects[1].kind, ProjectKind::Global);

        // Round-trip serialization preserves fields
        let encoded = serde_json::to_string(&merged).unwrap();
        let decoded: SharedSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, merged);
    }

    #[test]
    fn planner_ranking_and_progress() {
        let planner = Planner::new(4);
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let now = Local
            .from_local_datetime(&today.and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap()))
            .unwrap()
            .with_timezone(&Utc);

        let mut blocked = TodoTask::new_draft("Blocked task");
        blocked.id = "t1".into();
        blocked.status = TaskStatus::Blocked;
        blocked.date = Some(TaskDate::all_day_local(today));

        let mut today_high = TodoTask::new_draft("High priority today");
        today_high.id = "t2".into();
        today_high.priority = Some(Priority::High);
        today_high.date = Some(TaskDate::all_day_local(today));

        let mut overdue = TodoTask::new_draft("Yesterday task");
        overdue.id = "t3".into();
        overdue.date = Some(TaskDate::all_day_local(today - chrono::Duration::days(1)));

        let mut parent = TodoTask::new_draft("Ship v2");
        parent.id = "lt1".into();
        parent.status = TaskStatus::Started;

        let mut slice_done = TodoTask::new_draft("Done slice");
        slice_done.id = "s1".into();
        slice_done.done = true;
        slice_done.status = TaskStatus::Done;
        slice_done.parent_id = Some("lt1".into());

        let mut slice_open = TodoTask::new_draft("Open slice");
        slice_open.id = "s2".into();
        slice_open.parent_id = Some("lt1".into());
        slice_open.date = Some(TaskDate::all_day_local(today));

        let mut upcoming = TodoTask::new_draft("Next week task");
        upcoming.id = "u1".into();
        upcoming.date = Some(TaskDate::all_day_local(today + chrono::Duration::days(5)));

        let all = vec![today_high, overdue, blocked, parent, slice_done, slice_open, upcoming];
        let ranked = planner.ranked(&all, now);
        assert_eq!(ranked.len(), 6);
        assert_eq!(ranked[0].id, "t1"); // NeedsAttention first
        assert_eq!(ranked[1].id, "lt1"); // InProgress next
        assert_eq!(ranked[2].id, "t3"); // Overdue before Today
        assert_eq!(ranked[3].id, "t2"); // High priority Today before unprioritized Today
        assert_eq!(ranked[4].id, "s2"); // Today
        assert_eq!(ranked[5].id, "u1"); // Upcoming last
        assert_eq!(planner.bucket(&all[6], now), Some(Bucket::Upcoming));

        let progress = planner.child_progress(&all);
        assert_eq!(progress.get("lt1"), Some(&(1, 2)));
    }

    #[test]
    fn quick_add_parses_legacy_and_v2_tokens() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let mut global = Project::new("ds-g", "Global");
        global.kind = ProjectKind::Global;
        let mut personal = Project::new("ds-p", "Personal");
        personal.kind = ProjectKind::Personal;
        let mut yatd = Project::new("ds-y", "YATD");
        yatd.short_key = Some("yatd".into());
        let projects = vec![global, personal, yatd];

        let t1 = QuickAdd::parse("Standup @10:00-10:15 !h *weekdays #yatd", today, &projects).unwrap();
        assert_eq!(t1.title, "Standup");
        assert_eq!(t1.priority, Some(Priority::High));
        assert_eq!(t1.repeat, Some(Repeat::Weekdays));
        assert_eq!(t1.project_id.as_deref(), Some("ds-y"));
        assert!(t1.date.unwrap().has_time);

        let t2 = QuickAdd::parse("Build sync daemon ~ >YATD-12 ?blocked #yatd", today, &projects).unwrap();
        assert_eq!(t2.title, "Build sync daemon");
        assert_eq!(t2.parent_id.as_deref(), Some("YATD-12"));
        assert_eq!(t2.status, TaskStatus::Blocked);
        assert!(t2.date.is_none());

        let t3 = QuickAdd::parse("Buy coffee #p !l", today, &projects).unwrap();
        assert_eq!(t3.project_id.as_deref(), Some("ds-p"));
        assert_eq!(t3.priority, Some(Priority::Low));

        let t4 = QuickAdd::parse("Renew domain #g", today, &projects).unwrap();
        assert_eq!(t4.project_id.as_deref(), Some("ds-g"));
    }

    #[test]
    fn git_remote_normalization_and_matching() {
        assert_eq!(
            normalize_remote("git@github.com:shonenada/yatd.git").as_deref(),
            Some("github.com/shonenada/yatd")
        );
        assert_eq!(
            normalize_remote("https://github.com/shonenada/yatd.git/").as_deref(),
            Some("github.com/shonenada/yatd")
        );
        assert_eq!(
            normalize_remote("ssh://git@github.com/shonenada/yatd").as_deref(),
            Some("github.com/shonenada/yatd")
        );

        let mut p = Project::new("ds-y", "My Tasks");
        p.git_remotes.push("github.com/shonenada/yatd".into());
        let repo = RepoContext {
            root: "/tmp/yatd".into(),
            repo_name: "yatd".into(),
            remote_slug: Some("github.com/shonenada/yatd".into()),
        };
        let projects = [p];
        let matched = match_project_for_repo(&repo, &projects).unwrap();
        assert_eq!(matched.data_source_id, "ds-y");
    }

    struct MockTransport {
        requests: Mutex<Vec<(String, String)>>,
        pages: Mutex<Vec<Value>>,
        lose_create_response: std::sync::atomic::AtomicBool,
    }

    impl MockTransport {
        fn new() -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                lose_create_response: std::sync::atomic::AtomicBool::new(false),
                pages: Mutex::new(vec![json!({
                    "object": "page",
                    "id": "page-1",
                    "created_time": "2026-12-02T01:00:00.000Z",
                    "last_edited_time": "2026-12-02T01:00:00.000Z",
                    "in_trash": false,
                    "properties": {
                        "Name": { "title": [{ "plain_text": "Existing task" }] },
                        "Done": { "checkbox": false },
                        "Horizon": { "select": { "name": "Daily" } },
                        "Status": { "select": { "name": "Open" } }
                    }
                })]),
            }
        }
    }

    #[async_trait]
    impl NotionTransport for MockTransport {
        async fn api(&self, path: &str, method: &str, body: Option<Value>) -> Result<Vec<u8>, NotionError> {
            self.requests
                .lock()
                .unwrap()
                .push((method.to_string(), path.to_string()));

            if method == "GET" && path.starts_with("/v1/data_sources/") {
                return Ok(serde_json::to_vec(&json!({
                    "object": "data_source",
                    "id": "ds-1",
                    "title": [{ "plain_text": "YATD" }],
                    "database_parent": { "page_id": "root-1" },
                    "properties": {
                        "Name": { "type": "title" },
                        "Done": { "type": "checkbox" },
                        "Date": { "type": "date" },
                        "Repeat": { "type": "select" },
                        "Started": { "type": "date" },
                        "Finished": { "type": "date" },
                        "Plan Start": { "type": "date" },
                        "Horizon": { "type": "select" },
                        "Status": { "type": "select" },
                        "Parent ID": { "type": "rich_text" },
                        "Notes": { "type": "rich_text" },
                        "YATD Creation ID": { "type": "rich_text" }
                    }
                }))
                .unwrap());
            }
            if method == "GET" && path == "/v1/pages/root-1" {
                return Ok(serde_json::to_vec(&json!({
                    "object": "page",
                    "id": "root-1",
                    "parent": { "type": "workspace" },
                    "properties": { "title": { "type": "title", "title": [{ "plain_text": "YATD" }] } }
                }))
                .unwrap());
            }
            if method == "GET" && path.starts_with("/v1/blocks/") {
                return Ok(serde_json::to_vec(&json!({
                    "object": "list",
                    "results": [],
                    "has_more": false
                }))
                .unwrap());
            }
            if method == "PATCH" && path.contains("/children") {
                return Ok(serde_json::to_vec(&json!({
                    "results": [{
                        "id": "toggle-1",
                        "type": "toggle",
                        "toggle": { "rich_text": [{ "plain_text": "YATD settings" }] }
                    }]
                }))
                .unwrap());
            }
            if method == "POST" && path.ends_with("/query") {
                let mut pages = self.pages.lock().unwrap().clone();
                if let Some(key) = body.as_ref().and_then(|b| b["filter"]["rich_text"]["equals"].as_str()) {
                    pages.retain(|p| p["properties"]["YATD Creation ID"]["rich_text"][0]["text"]["content"].as_str() == Some(key));
                }
                return Ok(serde_json::to_vec(&json!({
                    "object": "list",
                    "results": pages,
                    "has_more": false
                }))
                .unwrap());
            }
            if method == "POST" && path == "/v1/pages" {
                let props = body.unwrap().get("properties").cloned().unwrap();
                let new_page = json!({
                    "object": "page",
                    "id": "page-created",
                    "created_time": "2026-12-02T02:00:00.000Z",
                    "last_edited_time": "2026-12-02T02:00:00.000Z",
                    "in_trash": false,
                    "properties": {
                        "Name": { "title": [{ "plain_text": props["Name"]["title"][0]["text"]["content"].as_str().unwrap_or("New") }] },
                        "YATD Creation ID": props["YATD Creation ID"].clone(),
                        "Agent Sessions": props.get("Agent Sessions").cloned().unwrap_or(Value::Null),
                        "Done": { "checkbox": false },
                        "Horizon": { "select": { "name": "Daily" } },
                        "Status": { "select": { "name": "Open" } }
                    }
                });
                self.pages.lock().unwrap().push(new_page.clone());
                if self.lose_create_response.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    return Err(NotionError::UnexpectedResponse("lost POST response".into()));
                }
                return Ok(serde_json::to_vec(&new_page).unwrap());
            }
            if method == "PATCH" && path.starts_with("/v1/pages/") {
                return Ok(b"{}".to_vec());
            }
            Ok(b"{}".to_vec())
        }
    }

    #[tokio::test]
    async fn lost_create_response_recovers_same_page_after_restart_even_if_done() {
        let dir = std::env::temp_dir().join(format!("yatd-idempotent-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();
        let mut draft = TodoTask::new_draft("Retry safely");
        draft.project_id = Some("ds-1".into());
        let local = store.enqueue_create(draft);
        let transport = Arc::new(MockTransport::new());
        transport.lose_create_response.store(true, std::sync::atomic::Ordering::SeqCst);
        let engine = SyncEngine::new(transport.clone());
        assert!(engine.flush_queue(&mut store).await.is_err());
        assert_eq!(store.queue.len(), 1);
        // The page can be completed by another client before recovery.
        {
            let mut pages = transport.pages.lock().unwrap();
            let page = pages.last_mut().unwrap();
            page["properties"]["Done"] = json!({"checkbox": true});
            page["properties"]["Status"] = json!({"select": {"name": "Done"}});
        }
        drop(store);
        let mut store = LocalStore::load(&dir).unwrap();
        engine.flush_queue(&mut store).await.unwrap();
        assert!(store.queue.is_empty());
        assert!(!store.snapshot.open.iter().any(|t| t.id == local.id));
        assert_eq!(store.snapshot.done_today[0].id, "page-created");
        assert_eq!(transport.requests.lock().unwrap().iter().filter(|(method, path)| method == "POST" && path == "/v1/pages").count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_open_drafts_reuse_id_but_different_scope_stays_distinct() {
        let mut store = LocalStore::from_snapshot(StoreSnapshot::default());
        let mut draft = TodoTask::new_draft("Fix issue");
        draft.project_id = Some("ds-1".into());
        let first = store.enqueue_create(draft.clone());
        assert_eq!(store.enqueue_create(draft.clone()).id, first.id);
        assert_eq!(store.queue.len(), 1);
        let mut child = draft.clone();
        child.parent_id = Some("parent-1".into());
        assert_ne!(store.enqueue_create(child).id, first.id);
        let mut different_date = draft.clone();
        different_date.date = Some(TaskDate::all_day_local(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap()));
        assert_ne!(store.enqueue_create(different_date).id, first.id);
        draft.project_id = Some("ds-2".into());
        assert_ne!(store.enqueue_create(draft).id, first.id);
        assert_eq!(store.queue.len(), 4);
    }

    #[tokio::test]
    async fn remote_open_task_is_reused_for_stale_local_cache() {
        let mut store = LocalStore::from_snapshot(StoreSnapshot::default());
        let mut draft = TodoTask::new_draft("Existing task");
        draft.project_id = Some("ds-1".into());
        store.enqueue_create(draft);
        let transport = Arc::new(MockTransport::new());
        SyncEngine::new(transport.clone()).flush_queue(&mut store).await.unwrap();
        assert_eq!(store.snapshot.open.len(), 1);
        assert_eq!(store.snapshot.open[0].id, "page-1");
        assert!(!transport.requests.lock().unwrap().iter().any(|(method, path)| method == "POST" && path == "/v1/pages"));
    }

    #[test]
    fn network_copy_never_overwrites_live_queue() {
        let dir = std::env::temp_dir().join(format!("yatd-copy-{}", Uuid::new_v4()));
        let mut live = LocalStore::load(&dir).unwrap();
        live.enqueue_create(TodoTask::new_draft("First"));
        let mut copy = live.network_copy();
        live.enqueue_create(TodoTask::new_draft("Second"));
        copy.queue.clear();
        copy.save().unwrap();
        assert_eq!(LocalStore::load(&dir).unwrap().queue.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn offline_queue_persists_and_flushes_on_sync() {
        let dir = std::env::temp_dir().join(format!("yatd-test-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();
        let mut project = Project::new("ds-1", "YATD");
        project.short_key = Some("yatd".into());
        store.snapshot.settings.projects.push(project);
        store.snapshot.root_page_id = Some("root-1".into());

        // Enqueue offline create + update
        let mut draft = TodoTask::new_draft("Queued offline task");
        draft.project_id = Some("ds-1".into());
        let created_local = store.enqueue_create(draft);
        assert!(created_local.id.starts_with("local-"));
        store.enqueue_update(&created_local.id, vec![TaskChange::Status(TaskStatus::Started)]);
        drop(store);

        // Reload from disk and verify queue survived
        let mut reloaded = LocalStore::load(&dir).unwrap();
        assert_eq!(reloaded.queue.len(), 1);
        assert_eq!(reloaded.snapshot.open.len(), 1);

        let transport = Arc::new(MockTransport::new());
        let engine = SyncEngine::new(transport.clone());
        engine.sync(&mut reloaded, false).await.unwrap();

        assert!(reloaded.queue.is_empty());
        assert_eq!(reloaded.snapshot.open.len(), 2);
        assert!(reloaded.snapshot.open.iter().any(|t| t.id == "page-created"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ntn_cli_retries_with_notion_keyring_zero_on_keychain_error() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("yatd-ntn-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-ntn.sh");
        let body = r#"#!/bin/sh
if [ "${NOTION_KEYRING:-}" = "0" ]; then
  printf '{"ok":true}'
  exit 0
fi
echo "error: Failed to fetch token from keychain" >&2
echo "  hint: Set NOTION_KEYRING=0 to use file-based auth instead of the OS keychain." >&2
exit 1
"#;
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let cli = NtnCli::new(script);
        let res = cli.api("/v1/search", "POST", None).await.expect("should retry with NOTION_KEYRING=0");
        assert_eq!(String::from_utf8_lossy(&res), r#"{"ok":true}"#);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn derive_id_prefix_enforces_notion_rules() {
        use crate::notion::derive_id_prefix;

        assert_eq!(derive_id_prefix("Global", ProjectKind::Global), "GLB");
        assert_eq!(derive_id_prefix("Personal", ProjectKind::Personal), "PER");
        assert_eq!(derive_id_prefix("yatd", ProjectKind::Project), "YATD");
        assert_eq!(derive_id_prefix("a", ProjectKind::Project), "AT");
        assert_eq!(derive_id_prefix("123_foo_bar", ProjectKind::Project), "FOOBAR");
        assert_eq!(derive_id_prefix("very-long-project-name", ProjectKind::Project), "VERY-LONG-");
        assert_eq!(derive_id_prefix("12345", ProjectKind::Project), "PRJ");
    }

    #[test]
    fn local_id_display_and_lookup_strip_prefix() {
        let dir = std::env::temp_dir().join(format!("yatd-id-test-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();
        let mut task = TodoTask::new_draft("Local task");
        task.id = "local-550e8400-e29b-41d4-a716-446655440000".into();
        store.snapshot.open.push(task.clone());

        assert_eq!(task.display_id(), "550e84");
        assert_eq!(
            store.find_task_by_ref("550e84").map(|t| t.id),
            Some("local-550e8400-e29b-41d4-a716-446655440000".into())
        );
        assert_eq!(
            store
                .find_task_by_ref("local-550e8400-e29b-41d4-a716-446655440000")
                .map(|t| t.id),
            Some("local-550e8400-e29b-41d4-a716-446655440000".into())
        );
        assert_eq!(
            store.find_task_by_ref("550E8400").map(|t| t.id),
            Some("local-550e8400-e29b-41d4-a716-446655440000".into())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_readonly_does_not_create_missing_dir_and_reads_existing_cache() {
        let base = std::env::temp_dir().join(format!("yatd-ro-test-{}", Uuid::new_v4()));
        let missing = base.join("missing");
        let empty = LocalStore::load_readonly(&missing).unwrap();
        assert!(!missing.exists());
        assert!(empty.snapshot.open.is_empty());

        let mut writable = LocalStore::load(&missing).unwrap();
        let mut task = TodoTask::new_draft("Cached task");
        task.id = "cached-1".into();
        writable.snapshot.open.push(task);
        writable.save().unwrap();

        let reloaded = LocalStore::load_readonly(&missing).unwrap();
        assert_eq!(reloaded.snapshot.open.len(), 1);
        assert_eq!(reloaded.snapshot.open[0].title, "Cached task");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn priority_from_str_loose_and_masked_token() {
        assert_eq!(Priority::from_str_loose("h"), Some(Priority::High));
        assert_eq!(Priority::from_str_loose("HIGH"), Some(Priority::High));
        assert_eq!(Priority::from_str_loose("1"), Some(Priority::High));
        assert_eq!(Priority::from_str_loose("med"), Some(Priority::Medium));
        assert_eq!(Priority::from_str_loose("2"), Some(Priority::Medium));
        assert_eq!(Priority::from_str_loose("L"), Some(Priority::Low));
        assert_eq!(Priority::from_str_loose("3"), Some(Priority::Low));
        assert_eq!(Priority::from_str_loose("invalid"), None);

        let mut cfg = LocalConfig::default();
        assert_eq!(cfg.poll_seconds, 20);
        assert_eq!(cfg.masked_token(), None);

        cfg.token = Some("short".into());
        assert_eq!(cfg.masked_token(), Some("***".into()));

        cfg.token = Some("ntn_1234567890abcdef".into());
        assert_eq!(cfg.masked_token(), Some("ntn_12...cdef".into()));
    }

    #[test]
    fn agent_session_upsert_dedup_and_remove() {
        let mut task = TodoTask::new_draft("Implement multi-agent links");
        assert!(task.upsert_agent_session(AgentSession {
            agent: "codex".into(),
            session_id: "thr-1".into(),
            machine: Some("mac-mini".into()),
            model: None,
        }));
        assert_eq!(task.agent_sessions.len(), 1);

        // Re-attaching same (agent, sessionId) updates model without duplicating
        assert!(task.upsert_agent_session(AgentSession {
            agent: "CODEX".into(),
            session_id: "thr-1".into(),
            machine: None,
            model: Some("gpt-5".into()),
        }));
        assert_eq!(task.agent_sessions.len(), 1);
        assert_eq!(task.agent_sessions[0].machine.as_deref(), Some("mac-mini"));
        assert_eq!(task.agent_sessions[0].model.as_deref(), Some("gpt-5"));

        // Re-attaching with identical data is a no-op
        assert!(!task.upsert_agent_session(AgentSession {
            agent: "codex".into(),
            session_id: "thr-1".into(),
            machine: Some("mac-mini".into()),
            model: Some("gpt-5".into()),
        }));

        // Attaching second agent appends
        assert!(task.upsert_agent_session(AgentSession {
            agent: "antigravity-cli".into(),
            session_id: "conv-2".into(),
            machine: Some("workstation".into()),
            model: Some("gemini-2.5-pro".into()),
        }));
        assert_eq!(task.agent_sessions.len(), 2);
        assert_eq!(task.unique_agents(), vec!["codex", "antigravity-cli"]);
        assert_eq!(task.unique_machines(), vec!["mac-mini", "workstation"]);

        assert!(task.remove_agent_sessions(Some("thr-1"), None));
        assert_eq!(task.agent_sessions.len(), 1);
        assert_eq!(task.agent_sessions[0].session_id, "conv-2");

        assert!(!task.remove_agent_sessions(None, None));
        assert!(task.remove_agent_sessions(None, Some("ANTIGRAVITY-CLI")));
        assert!(task.agent_sessions.is_empty());
    }

    #[test]
    fn agent_sessions_notion_round_trip_and_multi_select() {
        let mut task = TodoTask::new_draft("Track session");
        task.agent_sessions = vec![
            AgentSession {
                agent: "codex".into(),
                session_id: "t-1".into(),
                machine: Some("mac,mini".into()),
                model: Some("gpt-5".into()),
            },
            AgentSession {
                agent: "claude".into(),
                session_id: "c-2".into(),
                machine: Some("mac,mini".into()),
                model: None,
            },
        ];

        let props = coding::properties_for_task(&task);
        assert!(props.contains_key(Schema::AGENT_SESSIONS));
        let agents_ms = props[Schema::AGENTS]["multi_select"].as_array().unwrap();
        assert_eq!(agents_ms.len(), 2);
        let machines_ms = props[Schema::MACHINES]["multi_select"].as_array().unwrap();
        assert_eq!(machines_ms.len(), 1);
        assert_eq!(machines_ms[0]["name"].as_str(), Some("mac-mini"));

        let page = json!({
            "object": "page",
            "id": "page-sessions",
            "created_time": "2026-12-09T01:00:00.000Z",
            "last_edited_time": "2026-12-09T01:00:00.000Z",
            "in_trash": false,
            "properties": {
                "Name": { "title": [{ "plain_text": "Track session" }] },
                "Done": { "checkbox": false },
                "Horizon": { "select": { "name": "Daily" } },
                "Status": { "select": { "name": "Started" } },
                "Agent Sessions": props[Schema::AGENT_SESSIONS].clone(),
            }
        });

        let parsed = coding::task_from_page(&page).expect("parse page with sessions");
        assert_eq!(parsed.agent_sessions, task.agent_sessions);

        // Clearing sessions clears both rich_text and multi_select fields
        let clear_props =
            coding::properties_for_changes(&[TaskChange::AgentSessions(Vec::new())]);
        assert_eq!(clear_props[Schema::AGENT_SESSIONS], json!({ "rich_text": [] }));
        assert_eq!(clear_props[Schema::AGENTS], json!({ "multi_select": [] }));
        assert_eq!(clear_props[Schema::MACHINES], json!({ "multi_select": [] }));
    }

    #[test]
    fn machine_name_resolution_uses_config_and_hostname() {
        let mut cfg = LocalConfig::default();
        cfg.machine_name = Some("custom-box".into());
        assert_eq!(resolve_machine_name(&cfg).as_deref(), Some("custom-box"));

        let auto_cfg = LocalConfig::default();
        // Should return non-empty hostname on developer workstation unless both env & hostname fail
        let detected = resolve_machine_name(&auto_cfg);
        assert!(detected.as_deref().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn agent_sync_scope_parsing_and_config_round_trip() {
        assert_eq!(AgentSyncScope::default(), AgentSyncScope::All);
        assert_eq!(
            AgentSyncScope::from_str_opt("bound-project"),
            Some(AgentSyncScope::BoundProject)
        );
        assert_eq!(
            AgentSyncScope::from_str_opt("bound"),
            Some(AgentSyncScope::BoundProject)
        );
        assert_eq!(
            AgentSyncScope::from_str_opt("all"),
            Some(AgentSyncScope::All)
        );
        assert_eq!(AgentSyncScope::from_str_opt("nope"), None);

        // Missing field in existing config.toml defaults cleanly to `all`
        let legacy: LocalConfig = toml::from_str("poll_seconds = 30\n").unwrap();
        assert_eq!(legacy.agent_sync_scope, AgentSyncScope::All);

        let mut cfg = LocalConfig::default();
        cfg.agent_sync_scope = AgentSyncScope::BoundProject;
        let raw = toml::to_string_pretty(&cfg).unwrap();
        assert!(raw.contains("agent_sync_scope = \"bound-project\""));
        let decoded: LocalConfig = toml::from_str(&raw).unwrap();
        assert_eq!(decoded.agent_sync_scope, AgentSyncScope::BoundProject);
    }

    #[tokio::test]
    async fn move_task_with_subtasks_creates_in_target_remaps_parent_and_trashes_source() {
        struct MoveMockTransport {
            created: Mutex<Vec<(String, Value)>>,
            trashed: Mutex<Vec<String>>,
        }

        #[async_trait]
        impl NotionTransport for MoveMockTransport {
            async fn api(
                &self,
                path: &str,
                method: &str,
                body: Option<Value>,
            ) -> Result<Vec<u8>, NotionError> {
                if method == "GET" && path.starts_with("/v1/data_sources/") {
                    return Ok(serde_json::to_vec(&json!({
                        "object": "data_source",
                        "id": "ds-target",
                        "properties": {
                            "Name": { "type": "title" },
                            "Done": { "type": "checkbox" },
                            "Date": { "type": "date" },
                            "Priority": { "type": "select" },
                            "Repeat": { "type": "select" },
                            "Order": { "type": "number" },
                            "Started": { "type": "date" },
                            "Finished": { "type": "date" },
                            "Plan Start": { "type": "date" },
                            "Status": { "type": "select" },
                            "Parent ID": { "type": "rich_text" },
                            "Notes": { "type": "rich_text" },
                            "YATD Creation ID": { "type": "rich_text" },
                            "Agent Sessions": { "type": "rich_text" },
                            "Agents": { "type": "multi_select" },
                            "Machines": { "type": "multi_select" }
                        }
                    }))
                    .unwrap());
                }
                if method == "POST" && path.ends_with("/query") {
                    return Ok(serde_json::to_vec(&json!({
                        "object": "list",
                        "results": [],
                        "has_more": false
                    }))
                    .unwrap());
                }
                if method == "POST" && path == "/v1/pages" {
                    let payload = body.unwrap();
                    let mut created = self.created.lock().unwrap();
                    let id = format!("page-moved-{}", created.len() + 1);
                    let props = payload["properties"].clone();
                    created.push((id.clone(), payload));
                    return Ok(serde_json::to_vec(&json!({
                        "object": "page",
                        "id": id,
                        "created_time": "2026-12-12T08:00:00.000Z",
                        "last_edited_time": "2026-12-12T08:00:00.000Z",
                        "in_trash": false,
                        "properties": props
                    }))
                    .unwrap());
                }
                if method == "PATCH" && path.starts_with("/v1/pages/") {
                    if body.as_ref().and_then(|b| b.get("in_trash")).and_then(|v| v.as_bool()) == Some(true) {
                        let page_id = path.trim_start_matches("/v1/pages/").to_string();
                        self.trashed.lock().unwrap().push(page_id);
                    }
                    return Ok(b"{}".to_vec());
                }
                Ok(b"{}".to_vec())
            }
        }

        let dir = std::env::temp_dir().join(format!("yatd-move-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();
        let mut parent = TodoTask::new_draft("Parent task");
        parent.id = "src-parent".into();
        parent.project_id = Some("ds-source".into());
        parent.status = TaskStatus::Review;
        parent.notes = Some("Keep these notes".into());
        parent.agent_sessions = vec![AgentSession {
            agent: "codex".into(),
            session_id: "sess-1".into(),
            machine: Some("mac-mini".into()),
            model: None,
        }];

        let mut open_child = TodoTask::new_draft("Open child");
        open_child.id = "src-child-open".into();
        open_child.project_id = Some("ds-source".into());
        open_child.parent_id = Some("src-parent".into());

        let mut done_child = TodoTask::new_draft("Done child");
        done_child.id = "src-child-done".into();
        done_child.project_id = Some("ds-source".into());
        done_child.parent_id = Some("src-parent".into());
        done_child.done = true;
        done_child.status = TaskStatus::Done;

        store.snapshot.open = vec![parent, open_child];
        store.snapshot.done_today = vec![done_child];

        let moved_root = store.enqueue_move_task("src-parent", "ds-target").unwrap();
        assert_eq!(moved_root.project_id.as_deref(), Some("ds-target"));
        assert!(moved_root.parent_id.is_none());
        assert_eq!(store.queue.len(), 6); // 3 creates + 3 trashes

        let transport = Arc::new(MoveMockTransport {
            created: Mutex::new(Vec::new()),
            trashed: Mutex::new(Vec::new()),
        });
        SyncEngine::new(transport.clone()).flush_queue(&mut store).await.unwrap();

        assert!(store.queue.is_empty());
        assert_eq!(store.snapshot.open.len(), 2);
        assert_eq!(store.snapshot.done_today.len(), 1);

        let moved_parent = store.snapshot.open.iter().find(|t| t.title == "Parent task").unwrap();
        assert_eq!(moved_parent.id, "page-moved-1");
        assert_eq!(moved_parent.project_id.as_deref(), Some("ds-target"));
        assert_eq!(moved_parent.status, TaskStatus::Review);
        assert_eq!(moved_parent.notes.as_deref(), Some("Keep these notes"));
        assert_eq!(moved_parent.agent_sessions.len(), 1);

        let moved_open_child = store.snapshot.open.iter().find(|t| t.title == "Open child").unwrap();
        assert_eq!(moved_open_child.parent_id.as_deref(), Some("page-moved-1"));

        let moved_done_child = &store.snapshot.done_today[0];
        assert_eq!(moved_done_child.parent_id.as_deref(), Some("page-moved-1"));
        assert!(moved_done_child.done);

        let trashed = transport.trashed.lock().unwrap().clone();
        assert_eq!(trashed, vec!["src-parent", "src-child-open", "src-child-done"]);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn restore_cancels_queued_trash_or_untrashes_remote_page() {
        struct RestoreMockTransport {
            patches: Mutex<Vec<(String, Value)>>,
        }

        #[async_trait]
        impl NotionTransport for RestoreMockTransport {
            async fn api(
                &self,
                path: &str,
                method: &str,
                body: Option<Value>,
            ) -> Result<Vec<u8>, NotionError> {
                if method == "PATCH" && path.starts_with("/v1/pages/") {
                    let payload = body.unwrap_or_default();
                    self.patches.lock().unwrap().push((path.to_string(), payload));
                    return Ok(serde_json::to_vec(&json!({
                        "object": "page",
                        "id": "page-1",
                        "created_time": "2026-12-12T08:00:00.000Z",
                        "last_edited_time": "2026-12-12T08:01:00.000Z",
                        "in_trash": false,
                        "properties": {
                            "Name": { "title": [{ "plain_text": "Restored item" }] },
                            "Done": { "checkbox": false },
                            "Status": { "select": { "name": "Review" } }
                        }
                    }))
                    .unwrap());
                }
                Ok(b"{}".to_vec())
            }
        }

        // Case A: restoring while Trash is still queued cancels the Trash without touching Notion
        let dir = std::env::temp_dir().join(format!("yatd-restore-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();
        let mut task = TodoTask::new_draft("Restored item");
        task.id = "page-1".into();
        task.project_id = Some("ds-1".into());
        task.status = TaskStatus::Review;
        store.snapshot.open = vec![task.clone()];

        store.enqueue_trash("page-1");
        assert_eq!(store.queue.len(), 1);
        assert!(store.snapshot.open.is_empty());

        store.enqueue_restore(task.clone());
        assert!(store.queue.is_empty());
        assert_eq!(store.snapshot.open.len(), 1);

        // Case B: restoring after Trash already flushed sends PATCH in_trash=false and restores snapshot
        let transport = Arc::new(RestoreMockTransport {
            patches: Mutex::new(Vec::new()),
        });
        let engine = SyncEngine::new(transport.clone());

        store.enqueue_trash("page-1");
        engine.flush_queue(&mut store).await.unwrap();
        assert!(store.snapshot.open.is_empty());

        store.enqueue_restore(task);
        assert_eq!(store.queue.len(), 1);
        engine.flush_queue(&mut store).await.unwrap();

        assert!(store.queue.is_empty());
        assert_eq!(store.snapshot.open.len(), 1);
        assert_eq!(store.snapshot.open[0].status, TaskStatus::Review);
        let patches = transport.patches.lock().unwrap();
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0], ("/v1/pages/page-1".into(), json!({ "in_trash": true })));
        assert_eq!(patches[1], ("/v1/pages/page-1".into(), json!({ "in_trash": false })));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn complete_task_cascades_to_nested_subtasks_and_preserves_already_done_children() {
        let dir = std::env::temp_dir().join(format!("yatd-cascade-done-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();

        let earlier = Utc.with_ymd_and_hms(2026, 12, 18, 8, 0, 0).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();

        let mut parent = TodoTask::new_draft("Parent task");
        parent.id = "parent-1".into();
        parent.project_id = Some("ds-1".into());

        let mut child_open = TodoTask::new_draft("Open child");
        child_open.id = "child-open".into();
        child_open.project_id = Some("ds-1".into());
        child_open.parent_id = Some("parent-1".into());
        child_open.status = TaskStatus::Review;

        let mut child_done = TodoTask::new_draft("Already done child");
        child_done.id = "child-done".into();
        child_done.project_id = Some("ds-1".into());
        child_done.parent_id = Some("parent-1".into());
        child_done.done = true;
        child_done.status = TaskStatus::Done;
        child_done.finished_at = Some(earlier);

        let mut grandchild = TodoTask::new_draft("Open grandchild");
        grandchild.id = "grandchild-1".into();
        grandchild.project_id = Some("ds-1".into());
        grandchild.parent_id = Some("child-done".into());

        let mut unrelated = TodoTask::new_draft("Unrelated task");
        unrelated.id = "other-1".into();
        unrelated.project_id = Some("ds-1".into());

        store.snapshot.open = vec![parent, child_open, grandchild, unrelated];
        store.snapshot.done_today = vec![child_done];

        let completed = store.enqueue_complete_task("parent-1", now).unwrap();
        assert!(completed.done);
        assert_eq!(completed.status, TaskStatus::Done);
        assert_eq!(completed.finished_at, Some(now));

        // Only unrelated remains open.
        assert_eq!(store.snapshot.open.len(), 1);
        assert_eq!(store.snapshot.open[0].id, "other-1");

        // Parent + open child + open grandchild + already-done child are all in done_today.
        assert_eq!(store.snapshot.done_today.len(), 4);
        let done_child_open = store
            .snapshot
            .done_today
            .iter()
            .find(|t| t.id == "child-open")
            .unwrap();
        assert!(done_child_open.done);
        assert_eq!(done_child_open.status, TaskStatus::Done);
        assert_eq!(done_child_open.finished_at, Some(now));

        let done_grandchild = store
            .snapshot
            .done_today
            .iter()
            .find(|t| t.id == "grandchild-1")
            .unwrap();
        assert!(done_grandchild.done);
        assert_eq!(done_grandchild.status, TaskStatus::Done);
        assert_eq!(done_grandchild.finished_at, Some(now));

        // Already-done child must keep its original finished_at and not enqueue a redundant update.
        let preserved_child = store
            .snapshot
            .done_today
            .iter()
            .find(|t| t.id == "child-done")
            .unwrap();
        assert_eq!(preserved_child.finished_at, Some(earlier));
        assert_eq!(store.queue.len(), 3); // parent + child-open + grandchild-1

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn update_task_transition_to_done_cascades_and_handles_cycles() {
        let dir = std::env::temp_dir().join(format!("yatd-update-done-{}", Uuid::new_v4()));
        let mut store = LocalStore::load(&dir).unwrap();

        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 30, 0).unwrap();

        let mut a = TodoTask::new_draft("Task A");
        a.id = "a".into();
        a.project_id = Some("ds-1".into());
        a.parent_id = Some("b".into()); // cycle A <-> B

        let mut b = TodoTask::new_draft("Task B");
        b.id = "b".into();
        b.project_id = Some("ds-1".into());
        b.parent_id = Some("a".into());

        store.snapshot.open = vec![a.clone(), b];

        let changes = a.status_changes(TaskStatus::Done, now);
        let updated = store.enqueue_update("a", changes).unwrap();
        assert!(updated.done);
        assert!(store.snapshot.open.is_empty());
        assert_eq!(store.snapshot.done_today.len(), 2);

        // Editing notes on an already-done parent should NOT cascade to a later-reopened child.
        store.enqueue_update(
            "b",
            vec![
                TaskChange::Done(false),
                TaskChange::Status(TaskStatus::Open),
                TaskChange::FinishedAt(None),
            ],
        );
        assert_eq!(store.snapshot.open.len(), 1);
        store.enqueue_update("a", vec![TaskChange::Notes(Some("Post-done note".into()))]);
        assert_eq!(store.snapshot.open.len(), 1);
        assert_eq!(store.snapshot.open[0].id, "b");

        std::fs::remove_dir_all(dir).unwrap();
    }
}
