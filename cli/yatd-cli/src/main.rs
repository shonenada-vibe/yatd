mod commands;
mod herdr;
mod ipc;
mod skill;
mod tui;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use yatd_core::{config_dir, data_dir, runtime_dir};

use commands::{
    cmd_add, cmd_auth, cmd_carry_over, cmd_complete, cmd_config, cmd_edit, cmd_ls, cmd_note,
    cmd_projects, cmd_reopen, cmd_rm, cmd_show, cmd_slice, cmd_start, cmd_status, cmd_sync,
    AddArgs, AuthCommand, ConfigCommand, EditArgs, LsArgs, NoteArgs, ProjectsCommand, ShowArgs,
    SliceArgs, StatusArgs, SyncArgs, TaskIdArgs,
};
use herdr::{run_herdr_command, HerdrCommand};
use ipc::{run_daemon, DaemonClient, RpcMessage, RpcRequest};
use skill::{run_skill_command, SkillCommand};
use tui::{run_tui, TuiArgs};

#[derive(Parser, Debug)]
#[command(name = "yatd", version, about = "YATD — cross-machine Notion task manager & Herdr multi-pane plugin")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Open an interactive YATD TUI panel (runs multiple independent panels in Herdr)
    Tui(TuiArgs),
    /// List tasks (auto-scoped by git repo, or Global/Personal outside git)
    Ls(LsArgs),
    /// Quick-add a task (supports @10:00, ^14:30, !h, +lt, #g, #p, >ID, ?status)
    Add(AddArgs),
    /// Slice a Long-term task into a 1-day Daily task for today
    Slice(SliceArgs),
    /// Update task status (open, ready, started, blocked, review, done)
    Status(StatusArgs),
    /// Set or clear task notes
    Note(NoteArgs),
    /// Show full details of a single task
    #[command(visible_alias = "get")]
    Show(ShowArgs),
    /// Edit task fields (title, status, priority, horizon, due date, notes, parent)
    Edit(EditArgs),
    /// Mark a task as Done
    Done(TaskIdArgs),
    /// Reopen a completed task
    Reopen(TaskIdArgs),
    /// Start a task (sets Status=Started and Started timestamp)
    Start(TaskIdArgs),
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
    let cmd = cli.command.unwrap_or_else(|| {
        Command::Tui(TuiArgs {
            project: None,
            scope: "all".to_string(),
            horizon: herdr::HorizonArg::All,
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
        Command::CarryOver(args) => cmd_carry_over(args).await,
        Command::Rm(args) => cmd_rm(args).await,
        Command::Projects(sub) => cmd_projects(sub).await,
        Command::Auth(sub) => cmd_auth(sub),
        Command::Config(sub) => cmd_config(sub).await,
        Command::Skill(sub) => run_skill_command(sub),
        Command::Sync(args) => cmd_sync(args).await,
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
            assert_eq!(commands.len(), 5);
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
                text: "Ship Electron GUI !h +lt".into(),
                default_project_id: None,
                default_horizon: None,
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
                assert_eq!(t.horizon, yatd_core::Horizon::LongTerm);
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
}
