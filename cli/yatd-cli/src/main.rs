mod commands;
mod herdr;
mod ipc;
mod skill;
mod tui;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use yatd_core::{config_dir, data_dir, runtime_dir};

use commands::{
    cmd_add, cmd_attach, cmd_auth, cmd_carry_over, cmd_complete, cmd_config, cmd_context,
    cmd_detach, cmd_edit, cmd_ls, cmd_note, cmd_projects, cmd_reopen, cmd_resume, cmd_rm,
    cmd_show, cmd_slice, cmd_start, cmd_status, cmd_sync, AddArgs, AttachArgs, AuthCommand,
    ConfigCommand, ContextArgs, DetachArgs, EditArgs, LsArgs, NoteArgs, ProjectsCommand,
    ResumeArgs, ShowArgs, SliceArgs, StartArgs, StatusArgs, SyncArgs, TaskIdArgs,
};
use herdr::{run_herdr_command, HerdrCommand};
use ipc::{run_daemon, DaemonClient, RpcMessage, RpcRequest};
use skill::{run_skill_command, SkillCommand};
use tui::{run_tui, TuiArgs};

#[derive(Parser, Debug)]
#[command(name = "yatd", version, about = "YATD — cross-machine Notion task manager & Herdr multi-pane plugin")]
struct Cli {
    /// Resume the agent session/thread/conversation linked to a task ID (shortcut for `yatd resume <ID>`)
    #[arg(short = 'r', long = "resume", value_name = "TASK_ID")]
    resume: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Open an interactive YATD TUI panel (runs multiple independent panels in Herdr)
    Tui(TuiArgs),
    /// List tasks (auto-scoped by git repo, or Global/Personal outside git)
    Ls(LsArgs),
    /// Quick-add a task (supports @10:00, ^14:30, !h, ~, #g, #p, >ID, ?status)
    Add(AddArgs),
    /// Create a subtask under any parent task
    #[command(visible_aliases = ["sub", "subtask"])]
    Slice(SliceArgs),
    /// Update task status (open, ready, started, blocked, review, done)
    Status(StatusArgs),
    /// Set or clear task notes
    Note(NoteArgs),
    /// Show full details of a single task
    #[command(visible_alias = "get")]
    Show(ShowArgs),
    /// Edit task fields (title, status, priority, due date, notes, parent)
    Edit(EditArgs),
    /// Mark a task as Done
    Done(TaskIdArgs),
    /// Reopen a completed task
    Reopen(TaskIdArgs),
    /// Start a task (sets Status=Started and Started timestamp)
    Start(StartArgs),
    /// Attach an agent session (agent, session/thread ID, machine, model) to a task
    Attach(AttachArgs),
    /// Detach matching agent session(s) from a task
    Detach(DetachArgs),
    /// Carry over an overdue task to Today
    #[command(visible_alias = "carry")]
    CarryOver(TaskIdArgs),
    /// Delete (trash) a task in Notion
    #[command(visible_aliases = ["delete", "trash"])]
    Rm(TaskIdArgs),
    /// Manage Notion projects and Global/Personal lists
    #[command(subcommand)]
    Projects(ProjectsCommand),
    /// Manage Notion credentials
    #[command(subcommand)]
    Auth(AuthCommand),
    /// View or update local YATD configuration
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Print or install the YATD agent SKILL.md
    #[command(subcommand)]
    Skill(SkillCommand),
    /// Sync now with Notion
    Sync(SyncArgs),
    /// Resume the agent CLI for a task's linked session/thread/conversation
    Resume(ResumeArgs),
    /// Inspect current directory's bound YATD project library & agent sync policy
    Context(ContextArgs),
    /// Herdr workspace/pane helpers (spawn many independent panels)
    #[command(subcommand)]
    Herdr(HerdrCommand),
    /// Run or control the background sync daemon
    Daemon {
        #[arg(long)]
        stop: bool,
        #[arg(long)]
        status: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(task_id) = cli.resume {
        if cli.command.is_some() {
            return Err(anyhow!(
                "`--resume` cannot be combined with a subcommand; use `yatd resume <ID> ...`"
            ));
        }
        return cmd_resume(ResumeArgs::from_task_id(task_id)).await;
    }
    let cmd = cli.command.unwrap_or_else(|| {
        Command::Tui(TuiArgs {
            project: None,
            scope: "all".to_string(),
            compact: false,
            needs_me: false,
            no_daemon: false,
        })
    });

    match cmd {
        Command::Tui(args) => run_tui(args).await,
        Command::Ls(args) => cmd_ls(args).await,
        Command::Add(args) => cmd_add(args).await,
        Command::Slice(args) => cmd_slice(args).await,
        Command::Status(args) => cmd_status(args).await,
        Command::Note(args) => cmd_note(args).await,
        Command::Show(args) => cmd_show(args).await,
        Command::Edit(args) => cmd_edit(args).await,
        Command::Done(args) => cmd_complete(args).await,
        Command::Reopen(args) => cmd_reopen(args).await,
        Command::Start(args) => cmd_start(args).await,
        Command::Attach(args) => cmd_attach(args).await,
        Command::Detach(args) => cmd_detach(args).await,
        Command::CarryOver(args) => cmd_carry_over(args).await,
        Command::Rm(args) => cmd_rm(args).await,
        Command::Projects(sub) => cmd_projects(sub).await,
        Command::Auth(sub) => cmd_auth(sub),
        Command::Config(sub) => cmd_config(sub).await,
        Command::Skill(sub) => run_skill_command(sub),
        Command::Sync(args) => cmd_sync(args).await,
        Command::Resume(args) => cmd_resume(args).await,
        Command::Context(args) => cmd_context(args).await,
        Command::Herdr(sub) => run_herdr_command(sub).await,
        Command::Daemon { stop, status } => {
            let client = DaemonClient::default_dir();
            if stop {
                match client.request(&RpcRequest::Shutdown).await {
                    Ok(_) => println!("Stopped yatd daemon."),
                    Err(_) => println!("yatd daemon is not running."),
                }
                Ok(())
            } else if status {
                match client.request(&RpcRequest::Snapshot).await {
                    Ok(RpcMessage::Ok { snapshot: Some(s), .. }) => {
                        println!(
                            "yatd daemon running · {} open · {} projects · {} pending",
                            s.open.len(),
                            s.settings.projects.len(),
                            s.pending_count
                        );
                        Ok(())
                    }
                    _ => Err(anyhow!("yatd daemon is not running.")),
                }
            } else {
                run_daemon(runtime_dir(), config_dir(), data_dir()).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::time::timeout;
    use uuid::Uuid;
    use yatd_core::TodoTask;

    use crate::ipc::{DaemonHub, RpcMessage, RpcRequest};

    #[tokio::test]
    async fn daemon_broadcasts_mutations_to_multiple_subscribers() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::create_dir_all(&dt_dir).unwrap();

        let hub = DaemonHub::new(cfg_dir, dt_dir, false).unwrap();

        // Connect two simulated Herdr TUI pane subscribers + one CLI caller over in-memory duplex streams
        let (sub1_client, sub1_server) = tokio::io::duplex(4096);
        let (sub2_client, sub2_server) = tokio::io::duplex(4096);
        let (cli_client, cli_server) = tokio::io::duplex(4096);

        let (r1, w1) = tokio::io::split(sub1_server);
        let (r2, w2) = tokio::io::split(sub2_server);
        let (rc, wc) = tokio::io::split(cli_server);
        hub.spawn_client(r1, w1);
        hub.spawn_client(r2, w2);
        hub.spawn_client(rc, wc);

        let (cr1, mut cw1) = tokio::io::split(sub1_client);
        let (cr2, mut cw2) = tokio::io::split(sub2_client);
        let (crc, mut cwc) = tokio::io::split(cli_client);
        let mut lines1 = BufReader::new(cr1).lines();
        let mut lines2 = BufReader::new(cr2).lines();
        let mut lines_cli = BufReader::new(crc).lines();

        let sub_req = format!("{}\n", serde_json::to_string(&RpcRequest::Subscribe).unwrap());
        cw1.write_all(sub_req.as_bytes()).await.unwrap();
        cw2.write_all(sub_req.as_bytes()).await.unwrap();

        let init1: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines1.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        let init2: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines2.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        assert!(matches!(init1, RpcMessage::Event { .. }));
        assert!(matches!(init2, RpcMessage::Event { .. }));

        // Create a task through RPC caller
        let create_req = format!(
            "{}\n",
            serde_json::to_string(&RpcRequest::CreateTask {
                task: TodoTask::new_draft("Sync across Herdr panes"),
            })
            .unwrap()
        );
        cwc.write_all(create_req.as_bytes()).await.unwrap();
        let resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines_cli.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        assert!(matches!(resp, RpcMessage::Ok { task: Some(_), .. }));

        // Both subscribers immediately receive the updated snapshot
        let ev1: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines1.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        let ev2: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines2.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        match (ev1, ev2) {
            (RpcMessage::Event { snapshot: s1 }, RpcMessage::Event { snapshot: s2 }) => {
                assert!(s1.open.iter().any(|t| t.title == "Sync across Herdr panes"));
                assert!(s2.open.iter().any(|t| t.title == "Sync across Herdr panes"));
            }
            other => panic!("unexpected event messages: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn herdr_plugin_manifest_is_valid_toml() {
        let raw = include_str!("../../../herdr-plugin.toml");
        let parsed: toml::Value = toml::from_str(raw).expect("valid herdr-plugin.toml");
        assert_eq!(parsed.get("id").and_then(|v| v.as_str()), Some("yatd"));

        let panes = parsed.get("panes").and_then(|v| v.as_array()).expect("panes array");
        assert!(!panes.is_empty());
        let mut pane_ids = std::collections::HashSet::new();
        for p in panes {
            let id = p.get("id").and_then(|v| v.as_str()).expect("pane id");
            assert!(pane_ids.insert(id), "duplicate pane id: {id}");
        }

        let actions = parsed.get("actions").and_then(|v| v.as_array()).expect("actions array");
        assert!(!actions.is_empty());
        let mut action_ids = std::collections::HashSet::new();
        for a in actions {
            let id = a.get("id").and_then(|v| v.as_str()).expect("action id");
            assert!(action_ids.insert(id), "duplicate action id: {id}");
        }
    }

    #[test]
    fn herdr_config_template_matches_manifest_actions() {
        let manifest_raw = include_str!("../../../herdr-plugin.toml");
        let manifest: toml::Value = toml::from_str(manifest_raw).expect("valid herdr-plugin.toml");
        let action_ids: std::collections::HashSet<&str> = manifest
            .get("actions")
            .and_then(|v| v.as_array())
            .unwrap()
            .iter()
            .filter_map(|a| a.get("id").and_then(|v| v.as_str()))
            .collect();

        for windows in [false, true] {
            let rendered = crate::herdr::render_config_template(windows);
            let parsed: toml::Value = toml::from_str(&rendered).expect("valid config template TOML");
            let commands = parsed
                .get("keys")
                .and_then(|k| k.get("command"))
                .and_then(|c| c.as_array())
                .expect("keys.command array");
            assert_eq!(commands.len(), 4);
            for entry in commands {
                let cmd = entry.get("command").and_then(|v| v.as_str()).expect("command");
                let action_id = cmd.strip_prefix("yatd.").expect("yatd. prefix");
                assert!(
                    action_ids.contains(action_id),
                    "template references missing action `{action_id}`"
                );
            }
        }
    }

    #[test]
    fn builds_exact_herdr_plugin_pane_open_flags() {
        let split_args = crate::herdr::build_plugin_pane_open_args(
            "project",
            crate::herdr::PanelPlacement::Split,
            crate::herdr::SplitDirection::Right,
            Some("w1"),
            Some("w1:p1"),
            Some("/tmp/repo"),
            true,
        );
        assert_eq!(
            split_args,
            vec![
                "plugin",
                "pane",
                "open",
                "--plugin",
                "yatd",
                "--entrypoint",
                "project",
                "--placement",
                "split",
                "--direction",
                "right",
                "--target-pane",
                "w1:p1",
                "--cwd",
                "/tmp/repo",
                "--focus",
            ]
        );

        let overlay_args = crate::herdr::build_plugin_pane_open_args(
            "board",
            crate::herdr::PanelPlacement::Overlay,
            crate::herdr::SplitDirection::Right,
            Some("w1"),
            Some("w1:p1"),
            Some("/tmp/repo"),
            true,
        );
        assert_eq!(
            overlay_args,
            vec![
                "plugin",
                "pane",
                "open",
                "--plugin",
                "yatd",
                "--entrypoint",
                "board",
                "--placement",
                "overlay",
                "--workspace",
                "w1",
                "--cwd",
                "/tmp/repo",
                "--focus",
            ]
        );
    }

    #[test]
    fn extracts_pane_id_from_plugin_pane_opened_json() {
        let json = br#"{"id":"cli:plugin","result":{"plugin_pane":{"entrypoint":"project","pane":{"pane_id":"wC:p6"}},"type":"plugin_pane_opened"}}"#;
        let pid = crate::herdr::extract_pane_id(json, "pane").unwrap();
        assert_eq!(pid, "wC:p6");
    }

    #[tokio::test]
    async fn daemon_quick_add_and_trash_rpc_work_over_duplex() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-qa-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::create_dir_all(&dt_dir).unwrap();

        let hub = DaemonHub::new(cfg_dir, dt_dir, false).unwrap();
        let (cli_client, cli_server) = tokio::io::duplex(4096);
        let (rc, wc) = tokio::io::split(cli_server);
        hub.spawn_client(rc, wc);

        let (crc, mut cwc) = tokio::io::split(cli_client);
        let mut lines = BufReader::new(crc).lines();

        let qa_req = format!(
            "{}\n",
            serde_json::to_string(&RpcRequest::QuickAdd {
                text: "Ship Electron GUI !h ~".into(),
                default_project_id: None,
            })
            .unwrap()
        );
        cwc.write_all(qa_req.as_bytes()).await.unwrap();
        let qa_resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        let created_id = match qa_resp {
            RpcMessage::Ok {
                task: Some(t),
                snapshot: Some(s),
                ..
            } => {
                assert_eq!(t.title, "Ship Electron GUI");
                assert!(t.date.is_none());
                assert_eq!(s.open.len(), 1);
                t.id
            }
            other => panic!("unexpected quick_add response: {other:?}"),
        };

        let trash_req = format!(
            "{}\n",
            serde_json::to_string(&RpcRequest::TrashTask {
                task_id: created_id,
            })
            .unwrap()
        );
        cwc.write_all(trash_req.as_bytes()).await.unwrap();
        let trash_resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        match trash_resp {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => assert!(s.open.is_empty()),
            other => panic!("unexpected trash response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn daemon_get_set_config_and_flush_rpc_work_over_duplex() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-cfg-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::create_dir_all(&dt_dir).unwrap();

        let hub = DaemonHub::new(cfg_dir.clone(), dt_dir, false).unwrap();
        let (cli_client, cli_server) = tokio::io::duplex(4096);
        let (rc, wc) = tokio::io::split(cli_server);
        hub.spawn_client(rc, wc);

        let (crc, mut cwc) = tokio::io::split(cli_client);
        let mut lines = BufReader::new(crc).lines();

        let set_req = format!(
            "{}\n",
            serde_json::to_string(&RpcRequest::SetConfig {
                poll_seconds: Some(15),
                day_start_hour: Some(5),
                machine_name: Some("dev-mac".into()),
                agent_sync_scope: Some(yatd_core::AgentSyncScope::BoundProject),
            })
            .unwrap()
        );
        cwc.write_all(set_req.as_bytes()).await.unwrap();
        let set_resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        match set_resp {
            RpcMessage::Ok {
                snapshot: Some(s),
                message: Some(msg),
                ..
            } => {
                assert_eq!(s.settings.day_start_hour, Some(5));
                let val: serde_json::Value = serde_json::from_str(&msg).unwrap();
                assert_eq!(val["pollSeconds"], 15);
                assert_eq!(val["dayStartHour"], 5);
            }
            other => panic!("unexpected set_config response: {other:?}"),
        }

        let get_req = format!("{}\n", serde_json::to_string(&RpcRequest::GetConfig).unwrap());
        cwc.write_all(get_req.as_bytes()).await.unwrap();
        let get_resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        match get_resp {
            RpcMessage::Ok {
                message: Some(msg), ..
            } => {
                let val: serde_json::Value = serde_json::from_str(&msg).unwrap();
                assert_eq!(val["pollSeconds"], 15);
                assert_eq!(val["dayStartHour"], 5);
                assert_eq!(val["agentSyncScope"], "bound-project");
            }
            other => panic!("unexpected get_config response: {other:?}"),
        }

        let flush_req = format!("{}\n", serde_json::to_string(&RpcRequest::Flush).unwrap());
        cwc.write_all(flush_req.as_bytes()).await.unwrap();
        let flush_resp: RpcMessage =
            serde_json::from_str(&timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap())
                .unwrap();
        assert!(matches!(flush_resp, RpcMessage::Ok { snapshot: Some(_), .. }));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn is_permission_denied_detects_wrapped_io_permission_errors() {
        let perm = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Operation not permitted",
        ))
        .context("Connecting to /Users/test/.yatd/ipc.sock");
        assert!(crate::ipc::is_permission_denied(&perm));

        let not_found = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "No such file or directory",
        ));
        assert!(!crate::ipc::is_permission_denied(&not_found));
    }

    struct SlowMockTransport {
        post_delay_ms: u64,
        post_count: std::sync::atomic::AtomicUsize,
        patch_paths: std::sync::Mutex<Vec<String>>,
        pages: std::sync::Mutex<Vec<serde_json::Value>>,
    }

    impl SlowMockTransport {
        fn new(post_delay_ms: u64) -> Self {
            Self {
                post_delay_ms,
                post_count: std::sync::atomic::AtomicUsize::new(0),
                patch_paths: std::sync::Mutex::new(Vec::new()),
                pages: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl yatd_core::NotionTransport for SlowMockTransport {
        async fn api(
            &self,
            path: &str,
            method: &str,
            body: Option<serde_json::Value>,
        ) -> Result<Vec<u8>, yatd_core::NotionError> {
            use serde_json::json;
            use std::sync::atomic::Ordering;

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
                if self.post_delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(self.post_delay_ms)).await;
                }
                let seq = self.post_count.fetch_add(1, Ordering::SeqCst) + 1;
                let id = format!("page-created-{seq}");
                let props = body.unwrap().get("properties").cloned().unwrap();
                let done_flag = props["Done"]["checkbox"].as_bool().unwrap_or(false);
                let status_name = props["Status"]["select"]["name"].as_str().unwrap_or("Open");
                let parent_rt = props.get("Parent ID").cloned().unwrap_or_else(|| json!({ "rich_text": [] }));
                let notes_rt = props.get("Notes").cloned().unwrap_or_else(|| json!({ "rich_text": [] }));
                let new_page = json!({
                    "object": "page",
                    "id": id,
                    "created_time": "2026-12-08T02:00:00.000Z",
                    "last_edited_time": "2026-12-08T02:00:00.000Z",
                    "in_trash": false,
                    "properties": {
                        "Name": { "title": [{ "plain_text": props["Name"]["title"][0]["text"]["content"].as_str().unwrap_or("New") }] },
                        "YATD Creation ID": props["YATD Creation ID"].clone(),
                        "Done": { "checkbox": done_flag },
                        "Horizon": { "select": { "name": "Daily" } },
                        "Status": { "select": { "name": status_name } },
                        "Parent ID": { "rich_text": parent_rt["rich_text"].as_array().cloned().unwrap_or_default().into_iter().map(|item| json!({ "plain_text": item["text"]["content"].as_str().unwrap_or("") })).collect::<Vec<_>>() },
                        "Notes": { "rich_text": notes_rt["rich_text"].as_array().cloned().unwrap_or_default().into_iter().map(|item| json!({ "plain_text": item["text"]["content"].as_str().unwrap_or("") })).collect::<Vec<_>>() },
                        "Agent Sessions": {
                            "rich_text": props
                                .get("Agent Sessions")
                                .and_then(|v| v["rich_text"].as_array())
                                .cloned()
                                .unwrap_or_default()
                                .into_iter()
                                .map(|item| json!({ "plain_text": item["text"]["content"].as_str().unwrap_or("") }))
                                .collect::<Vec<_>>()
                        }
                    }
                });
                self.pages.lock().unwrap().push(new_page.clone());
                return Ok(serde_json::to_vec(&new_page).unwrap());
            }
            if method == "PATCH" && path.starts_with("/v1/pages/") {
                self.patch_paths.lock().unwrap().push(path.to_string());
                return Ok(b"{}".to_vec());
            }
            Ok(b"{}".to_vec())
        }
    }

    fn seed_store_with_project(dt_dir: &std::path::Path) {
        let mut store = yatd_core::LocalStore::load(dt_dir).unwrap();
        let mut project = yatd_core::Project::new("ds-1", "YATD");
        project.short_key = Some("yatd".into());
        store.snapshot.settings.projects.push(project);
        store.snapshot.root_page_id = Some("root-1".into());
        store
            .snapshot
            .schema_versions
            .insert("ds-1".into(), yatd_core::Schema::SCHEMA_VERSION);
        store.save().unwrap();
    }

    async fn send_rpc(
        cwc: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>,
        lines: &mut tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
        req: &RpcRequest,
    ) -> RpcMessage {
        let line = format!("{}\n", serde_json::to_string(req).unwrap());
        cwc.write_all(line.as_bytes()).await.unwrap();
        let raw = timeout(Duration::from_secs(3), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    #[tokio::test]
    async fn simultaneous_create_requests_reuse_one_task_and_post_once() {
        let base = std::env::temp_dir().join(format!("yt-same-draft-{}", Uuid::new_v4()));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);
        let transport = std::sync::Arc::new(SlowMockTransport::new(60));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();
        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();
        let (c2, s2) = tokio::io::duplex(8192);
        let (r2, w2) = tokio::io::split(s2);
        hub.spawn_client(r2, w2);
        let (cr2, mut cw2) = tokio::io::split(c2);
        let mut lines2 = BufReader::new(cr2).lines();
        let mut task = TodoTask::new_draft("智能工具管理权限调整为采集管理员");
        task.project_id = Some("ds-1".into());
        let req = RpcRequest::CreateTask { task };
        let (first, second) = tokio::join!(
            send_rpc(&mut cw1, &mut lines1, &req),
            send_rpc(&mut cw2, &mut lines2, &req)
        );
        match (first, second) {
            (RpcMessage::Ok { task: Some(a), .. }, RpcMessage::Ok { task: Some(b), .. }) => assert_eq!(a.id, b.id),
            other => panic!("unexpected responses: {other:?}"),
        }
        let response = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match response {
            RpcMessage::Ok { snapshot: Some(s), .. } => {
                assert_eq!(s.pending_count, 0);
                assert_eq!(s.open.len(), 1);
            }
            other => panic!("unexpected response: {other:?}"),
        }
        assert_eq!(transport.post_count.load(std::sync::atomic::Ordering::SeqCst), 1);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn concurrent_create_flush_and_sync_creates_page_only_once() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-dup1-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        let transport = std::sync::Arc::new(SlowMockTransport::new(60));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let (c2, s2) = tokio::io::duplex(8192);
        let (r2, w2) = tokio::io::split(s2);
        hub.spawn_client(r2, w2);
        let (cr2, mut cw2) = tokio::io::split(c2);
        let mut lines2 = BufReader::new(cr2).lines();

        let mut draft = yatd_core::TodoTask::new_draft("Single create test");
        draft.project_id = Some("ds-1".into());
        let create_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: draft }).await;
        assert!(matches!(create_resp, RpcMessage::Ok { task: Some(_), .. }));

        // Immediately race Flush and Sync while background flush is in flight
        let (flush_resp, sync_resp) = tokio::join!(
            send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush),
            send_rpc(&mut cw2, &mut lines2, &RpcRequest::Sync { force_full: false }),
        );
        assert!(matches!(flush_resp, RpcMessage::Ok { .. }));
        match sync_resp {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => {
                assert_eq!(s.pending_count, 0);
                assert_eq!(s.open.len(), 1);
                assert_eq!(s.open[0].id, "page-created-1");
            }
            other => panic!("unexpected sync response: {other:?}"),
        }
        assert_eq!(
            transport
                .post_count
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn followup_start_while_create_inflight_remaps_to_real_id() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-dup2-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        let transport = std::sync::Arc::new(SlowMockTransport::new(60));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut draft = yatd_core::TodoTask::new_draft("In-flight update test");
        draft.project_id = Some("ds-1".into());
        let local_id = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: draft }).await {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected create response: {other:?}"),
        };

        // Wait briefly so background flush has copied the queue and is awaiting POST /v1/pages
        tokio::time::sleep(Duration::from_millis(15)).await;

        let start_resp = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::StartTask {
                task_id: local_id.clone(),
                session: None,
            },
        )
        .await;
        assert!(matches!(start_resp, RpcMessage::Ok { task: Some(_), .. }));

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match flush_resp {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => {
                assert_eq!(s.pending_count, 0);
                assert_eq!(s.open.len(), 1);
                assert_eq!(s.open[0].id, "page-created-1");
                assert_eq!(s.open[0].status, yatd_core::TaskStatus::Started);
            }
            other => panic!("unexpected flush response: {other:?}"),
        }

        assert_eq!(
            transport
                .post_count
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        let patches = transport.patch_paths.lock().unwrap().clone();
        assert_eq!(patches, vec!["/v1/pages/page-created-1"]);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn sync_flushing_queued_create_does_not_requeue_on_subsequent_flush() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-dup3-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        // Pre-populate queue on disk before starting DaemonHub
        {
            let mut store = yatd_core::LocalStore::load(&dt_dir).unwrap();
            let mut draft = yatd_core::TodoTask::new_draft("Prequeued task");
            draft.project_id = Some("ds-1".into());
            store.enqueue_create(draft);
        }

        let transport = std::sync::Arc::new(SlowMockTransport::new(10));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let sync1 = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Sync { force_full: false }).await;
        match sync1 {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => assert_eq!(s.pending_count, 0),
            other => panic!("unexpected sync1: {other:?}"),
        }

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        assert!(matches!(flush_resp, RpcMessage::Ok { .. }));

        let sync2 = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Sync { force_full: false }).await;
        match sync2 {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => {
                assert_eq!(s.pending_count, 0);
                assert_eq!(s.open.len(), 1);
            }
            other => panic!("unexpected sync2: {other:?}"),
        }

        assert_eq!(
            transport
                .post_count
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn slice_task_creates_subtask_under_daily_parent_with_status_notes_and_quickadd() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-sub-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        let transport = std::sync::Arc::new(SlowMockTransport::new(5));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut parent = yatd_core::TodoTask::new_draft("Large requirement");
        parent.project_id = Some("ds-1".into());
        let parent_id = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: parent }).await {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected parent create: {other:?}"),
        };

        let sub1 = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::SliceTask {
                parent_id: parent_id.clone(),
                title: "Confirm API schema".into(),
                status: Some(yatd_core::TaskStatus::Review),
                notes: Some("Confirm field names".into()),
                session: None,
            },
        )
        .await;
        match sub1 {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.title, "Confirm API schema");
                assert_eq!(t.status, yatd_core::TaskStatus::Review);
                assert_eq!(t.notes.as_deref(), Some("Confirm field names"));
                assert_eq!(t.parent_id.as_deref(), Some(parent_id.as_str()));
            }
            other => panic!("unexpected sub1 response: {other:?}"),
        }

        let sub2 = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::SliceTask {
                parent_id: parent_id.clone(),
                title: "Verify edge cases ?review !h".into(),
                status: None,
                notes: None,
                session: None,
            },
        )
        .await;
        match sub2 {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.title, "Verify edge cases");
                assert_eq!(t.status, yatd_core::TaskStatus::Review);
                assert_eq!(t.priority, Some(yatd_core::Priority::High));
                assert_eq!(t.parent_id.as_deref(), Some(parent_id.as_str()));
            }
            other => panic!("unexpected sub2 response: {other:?}"),
        }

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match flush_resp {
            RpcMessage::Ok {
                snapshot: Some(s), ..
            } => {
                assert_eq!(s.pending_count, 0);
                assert_eq!(s.open.len(), 3);
                let real_parent = s.open.iter().find(|t| t.title == "Large requirement").unwrap();
                let children: Vec<_> = s
                    .open
                    .iter()
                    .filter(|t| t.parent_id.as_deref() == Some(real_parent.id.as_str()))
                    .collect();
                assert_eq!(children.len(), 2);
            }
            other => panic!("unexpected flush response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn daemon_attaches_multiple_agents_and_detaches() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-agent-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        let transport = std::sync::Arc::new(SlowMockTransport::new(5));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut draft = yatd_core::TodoTask::new_draft("Multi-agent task");
        draft.project_id = Some("ds-1".into());
        let task_id = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: draft }).await {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected create: {other:?}"),
        };

        let attach1 = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::AttachAgent {
                task_id: task_id.clone(),
                session: yatd_core::AgentSession {
                    agent: "codex".into(),
                    session_id: "thread-1".into(),
                    machine: None,
                    model: Some("gpt-5".into()),
                },
            },
        )
        .await;
        match attach1 {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.agent_sessions.len(), 1);
                assert_eq!(t.agent_sessions[0].agent, "codex");
                assert!(t.agent_sessions[0].machine.as_deref().is_some_and(|m| !m.is_empty()));
            }
            other => panic!("unexpected attach1: {other:?}"),
        }

        // Attach a second agent session on the same task
        let attach2 = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::AttachAgent {
                task_id: task_id.clone(),
                session: yatd_core::AgentSession {
                    agent: "antigravity-cli".into(),
                    session_id: "conv-2".into(),
                    machine: Some("build-box".into()),
                    model: Some("gemini-2.5-pro".into()),
                },
            },
        )
        .await;
        match attach2 {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.agent_sessions.len(), 2);
            }
            other => panic!("unexpected attach2: {other:?}"),
        }

        // Upsert existing (codex, thread-1) updates machine without adding a duplicate
        let attach_dup = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::AttachAgent {
                task_id: task_id.clone(),
                session: yatd_core::AgentSession {
                    agent: "codex".into(),
                    session_id: "thread-1".into(),
                    machine: Some("laptop".into()),
                    model: None,
                },
            },
        )
        .await;
        match attach_dup {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.agent_sessions.len(), 2);
                assert_eq!(t.agent_sessions[0].machine.as_deref(), Some("laptop"));
                assert_eq!(t.agent_sessions[0].model.as_deref(), Some("gpt-5"));
            }
            other => panic!("unexpected attach_dup: {other:?}"),
        }

        // Detach codex
        let detach = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::DetachAgent {
                task_id: task_id.clone(),
                session_id: Some("thread-1".into()),
                agent: None,
            },
        )
        .await;
        match detach {
            RpcMessage::Ok { task: Some(t), .. } => {
                assert_eq!(t.agent_sessions.len(), 1);
                assert_eq!(t.agent_sessions[0].agent, "antigravity-cli");
            }
            other => panic!("unexpected detach: {other:?}"),
        }

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        assert!(matches!(flush_resp, RpcMessage::Ok { .. }));
        assert!(!transport.patch_paths.lock().unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unbound_add_guardrail_respects_scope_and_explicit_target() {
        use crate::commands::should_block_unbound_add;
        use yatd_core::AgentSyncScope;

        // BoundProject blocks agent-initiated adds when no target/project is bound
        assert!(should_block_unbound_add(
            AgentSyncScope::BoundProject,
            false,
            false,
            true
        ));
        // BoundProject allows agent adds when a bound project or explicit flag resolved target
        assert!(!should_block_unbound_add(
            AgentSyncScope::BoundProject,
            false,
            true,
            true
        ));
        // BoundProject allows plain human CLI adds without agent link flags
        assert!(!should_block_unbound_add(
            AgentSyncScope::BoundProject,
            false,
            false,
            false
        ));
        // --require-project blocks any unresolved add regardless of scope
        assert!(should_block_unbound_add(
            AgentSyncScope::All,
            true,
            false,
            false
        ));
        // Scope=All allows agent add fallback to Global when --require-project is not set
        assert!(!should_block_unbound_add(
            AgentSyncScope::All,
            false,
            false,
            true
        ));
    }

    #[test]
    fn cli_parses_top_level_resume_flag_and_subcommand() {
        use clap::Parser;
        use crate::{Cli, Command};

        let bare = Cli::try_parse_from(["yatd"]).unwrap();
        assert!(bare.resume.is_none());
        assert!(bare.command.is_none());

        let long_flag = Cli::try_parse_from(["yatd", "--resume", "linksee-27"]).unwrap();
        assert_eq!(long_flag.resume.as_deref(), Some("linksee-27"));
        assert!(long_flag.command.is_none());

        let short_flag = Cli::try_parse_from(["yatd", "-r", "YATD-14"]).unwrap();
        assert_eq!(short_flag.resume.as_deref(), Some("YATD-14"));
        assert!(short_flag.command.is_none());

        let sub = Cli::try_parse_from([
            "yatd",
            "resume",
            "linksee-27",
            "--agent",
            "codex",
            "--print",
            "--",
            "--no-alt-screen",
        ])
        .unwrap();
        assert!(sub.resume.is_none());
        match sub.command {
            Some(Command::Resume(args)) => {
                assert_eq!(args.id, "linksee-27");
                assert_eq!(args.agent.as_deref(), Some("codex"));
                assert!(args.print);
                assert_eq!(args.extra_args, vec!["--no-alt-screen"]);
            }
            other => panic!("expected Command::Resume, got {other:?}"),
        }
    }

    #[test]
    fn build_resume_command_maps_codex_agy_grok_claude() {
        use crate::commands::build_resume_command;
        use yatd_core::AgentSession;

        let codex = build_resume_command(
            &AgentSession {
                agent: "codex".into(),
                session_id: "01a25e5a-3e18".into(),
                machine: None,
                model: None,
            },
            &["--no-alt-screen".into()],
        )
        .unwrap();
        assert_eq!(codex.program, "codex");
        assert_eq!(
            codex.args,
            vec!["resume", "01a25e5a-3e18", "--no-alt-screen"]
        );

        for agy_name in ["antigravity", "antigravity-cli", "antigravity-ide", "agy"] {
            let cmd = build_resume_command(
                &AgentSession {
                    agent: agy_name.into(),
                    session_id: "6109b212-c8b0".into(),
                    machine: None,
                    model: None,
                },
                &[],
            )
            .unwrap();
            assert_eq!(cmd.program, "agy");
            assert_eq!(cmd.args, vec!["--resume", "6109b212-c8b0"]);
        }

        let grok = build_resume_command(
            &AgentSession {
                agent: "grok".into(),
                session_id: "grok-123".into(),
                machine: None,
                model: None,
            },
            &[],
        )
        .unwrap();
        assert_eq!(grok.program, "grok");
        assert_eq!(grok.args, vec!["--resume", "grok-123"]);

        let claude = build_resume_command(
            &AgentSession {
                agent: "claude".into(),
                session_id: "cl-456".into(),
                machine: None,
                model: None,
            },
            &[],
        )
        .unwrap();
        assert_eq!(claude.program, "claude");
        assert_eq!(claude.args, vec!["--resume", "cl-456"]);

        let err = build_resume_command(
            &AgentSession {
                agent: "unknown-agent".into(),
                session_id: "abc".into(),
                machine: None,
                model: None,
            },
            &[],
        )
        .unwrap_err();
        assert!(err.to_string().contains("Unsupported agent"));
    }

    #[test]
    fn filter_and_default_resume_session_prefers_current_machine() {
        use crate::commands::{default_session_index, filter_resume_sessions};
        use yatd_core::AgentSession;

        let sessions = vec![
            AgentSession {
                agent: "antigravity-cli".into(),
                session_id: "conv-remote".into(),
                machine: Some("cloud-box".into()),
                model: None,
            },
            AgentSession {
                agent: "codex".into(),
                session_id: "thr-local".into(),
                machine: Some("mac-mini".into()),
                model: None,
            },
            AgentSession {
                agent: "antigravity".into(),
                session_id: "conv-local-2".into(),
                machine: Some("mac-mini".into()),
                model: None,
            },
        ];

        let agy_only = filter_resume_sessions(&sessions, Some("agy"), None);
        assert_eq!(agy_only.len(), 2);

        let prefix_only = filter_resume_sessions(&sessions, None, Some("thr-loc"));
        assert_eq!(prefix_only.len(), 1);
        assert_eq!(prefix_only[0].session_id, "thr-local");

        let all_refs: Vec<&AgentSession> = sessions.iter().collect();
        assert_eq!(default_session_index(&all_refs, Some("mac-mini")), 2);
        assert_eq!(default_session_index(&all_refs, Some("cloud-box")), 0);
        assert_eq!(default_session_index(&all_refs, Some("other")), 2);
    }

    #[tokio::test]
    async fn daemon_move_task_rpc_moves_task_and_child_to_target_project() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-move-rpc-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();

        let mut store = yatd_core::LocalStore::load(&dt_dir).unwrap();
        store.snapshot.settings.projects = vec![
            yatd_core::Project::new("ds-1", "Alpha"),
            yatd_core::Project::new("ds-2", "Beta"),
        ];
        store.save().unwrap();

        let transport = std::sync::Arc::new(SlowMockTransport::new(5));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut parent = yatd_core::TodoTask::new_draft("Move parent");
        parent.project_id = Some("ds-1".into());
        let parent_id = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: parent }).await {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected create parent: {other:?}"),
        };

        let _child = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::SliceTask {
                parent_id: parent_id.clone(),
                title: "Move child".into(),
                status: None,
                notes: None,
                session: None,
            },
        )
        .await;

        let moved_resp = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::MoveTask {
                task_id: parent_id,
                target_project_id: "ds-2".into(),
            },
        )
        .await;
        match moved_resp {
            RpcMessage::Ok {
                task: Some(moved),
                snapshot: Some(snap),
                ..
            } => {
                assert_eq!(moved.project_id.as_deref(), Some("ds-2"));
                assert_eq!(snap.open.len(), 2);
                assert!(snap.open.iter().all(|t| t.project_id.as_deref() == Some("ds-2")));
                let moved_child = snap.open.iter().find(|t| t.title == "Move child").unwrap();
                assert_eq!(moved_child.parent_id.as_deref(), Some(moved.id.as_str()));
            }
            other => panic!("unexpected move response: {other:?}"),
        }

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match flush_resp {
            RpcMessage::Ok {
                snapshot: Some(snap), ..
            } => {
                assert_eq!(snap.pending_count, 0);
                assert_eq!(snap.open.len(), 2);
                assert!(snap.open.iter().all(|t| t.project_id.as_deref() == Some("ds-2")));
            }
            other => panic!("unexpected flush response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn daemon_restore_task_rpc_restores_trashed_task() {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let base = std::env::temp_dir().join(format!("yt-restore-rpc-{short_id}"));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("dt");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_store_with_project(&dt_dir);

        let transport = std::sync::Arc::new(SlowMockTransport::new(5));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut draft = yatd_core::TodoTask::new_draft("Undo delete item");
        draft.project_id = Some("ds-1".into());
        let created = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: draft }).await {
            RpcMessage::Ok { task: Some(t), .. } => t,
            other => panic!("unexpected create: {other:?}"),
        };

        let _flushed = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        let trashed_task = match send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::TrashTask {
                task_id: created.id.clone(),
            },
        )
        .await
        {
            RpcMessage::Ok {
                task: Some(t),
                snapshot: Some(snap),
                ..
            } => {
                assert!(snap.open.is_empty());
                t
            }
            other => panic!("unexpected trash: {other:?}"),
        };

        let _flushed2 = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        let restored = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::RestoreTask { task: trashed_task },
        )
        .await;
        match restored {
            RpcMessage::Ok {
                task: Some(t),
                snapshot: Some(snap),
                ..
            } => {
                assert_eq!(t.title, "Undo delete item");
                assert_eq!(snap.open.len(), 1);
            }
            other => panic!("unexpected restore: {other:?}"),
        }

        let flush_final = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match flush_final {
            RpcMessage::Ok {
                snapshot: Some(snap), ..
            } => {
                assert_eq!(snap.pending_count, 0);
                assert_eq!(snap.open.len(), 1);
                assert_eq!(transport.patch_paths.lock().unwrap().len(), 2);
            }
            other => panic!("unexpected flush: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn daemon_complete_task_cascades_to_subtasks() {
        let base = std::env::temp_dir().join(format!("yatd-complete-cascade-{}", uuid::Uuid::new_v4()));
        let cfg_dir = base.join("cfg");
        let dt_dir = base.join("data");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::create_dir_all(&dt_dir).unwrap();

        let mut store = yatd_core::LocalStore::load(&dt_dir).unwrap();
        store.snapshot.settings.projects = vec![yatd_core::Project::new("ds-1", "Alpha")];
        store.save().unwrap();

        let transport = std::sync::Arc::new(SlowMockTransport::new(5));
        let hub = DaemonHub::new_with_transport(cfg_dir, dt_dir, transport.clone()).unwrap();

        let (c1, s1) = tokio::io::duplex(8192);
        let (r1, w1) = tokio::io::split(s1);
        hub.spawn_client(r1, w1);
        let (cr1, mut cw1) = tokio::io::split(c1);
        let mut lines1 = BufReader::new(cr1).lines();

        let mut parent = yatd_core::TodoTask::new_draft("Parent feature");
        parent.project_id = Some("ds-1".into());
        let parent_id = match send_rpc(&mut cw1, &mut lines1, &RpcRequest::CreateTask { task: parent }).await {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected create parent: {other:?}"),
        };

        let child_id = match send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::SliceTask {
                parent_id: parent_id.clone(),
                title: "Child step 1".into(),
                status: None,
                notes: None,
                session: None,
            },
        )
        .await
        {
            RpcMessage::Ok { task: Some(t), .. } => t.id,
            other => panic!("unexpected slice child: {other:?}"),
        };

        let _grandchild = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::SliceTask {
                parent_id: child_id,
                title: "Grandchild step".into(),
                status: None,
                notes: None,
                session: None,
            },
        )
        .await;

        // Flush creates first so completing exercises remote PATCH updates for parent + subtasks.
        let _flushed_creates = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;

        let complete_resp = send_rpc(
            &mut cw1,
            &mut lines1,
            &RpcRequest::CompleteTask { task_id: parent_id },
        )
        .await;
        match complete_resp {
            RpcMessage::Ok {
                task: Some(done_parent),
                snapshot: Some(snap),
                ..
            } => {
                assert!(done_parent.done);
                assert!(snap.open.is_empty());
                assert_eq!(snap.done_today.len(), 3);
                assert!(snap.done_today.iter().all(|t| t.done && t.status == yatd_core::TaskStatus::Done));
            }
            other => panic!("unexpected complete response: {other:?}"),
        }

        let flush_resp = send_rpc(&mut cw1, &mut lines1, &RpcRequest::Flush).await;
        match flush_resp {
            RpcMessage::Ok {
                snapshot: Some(snap), ..
            } => {
                assert_eq!(snap.pending_count, 0);
                assert!(snap.open.is_empty());
                assert_eq!(snap.done_today.len(), 3);
                assert_eq!(transport.patch_paths.lock().unwrap().len(), 3);
            }
            other => panic!("unexpected flush response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
