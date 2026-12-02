use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use clap::{Args, Subcommand, ValueEnum};
use serde_json::Value;
use yatd_core::{detect_repo, match_project_for_repo, Planner, QuickAdd};

use crate::ipc::{DaemonClient, RpcMessage, RpcRequest};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PanelPlacement {
    Overlay,
    Split,
    Tab,
    Zoomed,
}

impl PanelPlacement {
    pub fn as_str(self) -> &'static str {
        match self {
            PanelPlacement::Overlay => "overlay",
            PanelPlacement::Split => "split",
            PanelPlacement::Tab => "tab",
            PanelPlacement::Zoomed => "zoomed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SplitDirection {
    Right,
    Down,
}

impl SplitDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            SplitDirection::Right => "right",
            SplitDirection::Down => "down",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum HorizonArg {
    All,
    Daily,
    LongTerm,
}

impl HorizonArg {
    pub fn as_flag(self) -> &'static str {
        match self {
            HorizonArg::All => "all",
            HorizonArg::Daily => "daily",
            HorizonArg::LongTerm => "long-term",
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum HerdrCommand {
    /// Open a scoped YATD panel in Herdr (plugin pane by default, or --new-pane for raw split)
    Panel(PanelArgs),
    /// Open stacked Daily + Long-term panels for the current project
    PanelPair(PanelPairArgs),
    /// Compact one-line QuickAdd prompt (for Herdr overlay / popup)
    QuickCapture(QuickCaptureArgs),
    /// Print conflict-free keybindings for ~/.config/herdr/config.toml
    ConfigTemplate(ConfigTemplateArgs),
}

#[derive(Args, Debug)]
pub struct PanelArgs {
    /// Plugin pane entrypoint in herdr-plugin.toml: project, daily, long-term, reminders, board, capture
    #[arg(long)]
    pub entrypoint: Option<String>,

    /// Placement inside Herdr: overlay, split, tab, or zoomed
    #[arg(long, value_enum, default_value_t = PanelPlacement::Split)]
    pub placement: PanelPlacement,

    /// Split direction when placement = split: right or down
    #[arg(long, alias = "split", value_enum, default_value_t = SplitDirection::Right)]
    pub direction: SplitDirection,

    /// Scope: "." (auto-detect current git repo), "global", "personal", "global,personal", "all", or project name
    #[arg(long, default_value = ".")]
    pub scope: String,

    /// Horizon filter: all, daily, or long-term
    #[arg(long, value_enum, default_value_t = HorizonArg::All)]
    pub horizon: HorizonArg,

    /// Compact rendering for narrow side splits
    #[arg(long)]
    pub compact: bool,

    /// Custom pane title (when spawning with --new-pane)
    #[arg(long)]
    pub title: Option<String>,

    /// Force spawning a fresh terminal split via `herdr pane split` + `herdr pane run`
    #[arg(long)]
    pub new_pane: bool,
}

#[derive(Args, Debug)]
pub struct PanelPairArgs {
    /// Scope: "." (auto-detect current git repo) or project name
    #[arg(long, default_value = ".")]
    pub scope: String,
}

#[derive(Args, Debug)]
pub struct QuickCaptureArgs {
    /// Optional default scope prefix (e.g., #g, #p, or project)
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Args, Debug)]
pub struct ConfigTemplateArgs {
    /// Emit Windows action IDs (-windows)
    #[arg(long, default_value_t = cfg!(windows))]
    pub windows: bool,
}

pub fn render_config_template(windows: bool) -> String {
    let suffix = if windows { "-windows" } else { "" };
    format!(
        "# YATD Herdr plugin keybindings (add to ~/.config/herdr/config.toml)\n\
         # Reload with: herdr server reload-config\n\n\
         [[keys.command]]\n\
         key = \"prefix+y\"\n\
         type = \"plugin_action\"\n\
         command = \"yatd.panel-project{suffix}\"\n\
         description = \"Open YATD Project Panel\"\n\n\
         [[keys.command]]\n\
         key = \"prefix+shift+y\"\n\
         type = \"plugin_action\"\n\
         command = \"yatd.panel-daily-longterm{suffix}\"\n\
         description = \"Open YATD Daily + Long-term Panels\"\n\n\
         [[keys.command]]\n\
         key = \"prefix+m\"\n\
         type = \"plugin_action\"\n\
         command = \"yatd.panel-reminders{suffix}\"\n\
         description = \"Open YATD Global & Personal Panel\"\n\n\
         [[keys.command]]\n\
         key = \"prefix+shift+o\"\n\
         type = \"plugin_action\"\n\
         command = \"yatd.open-board{suffix}\"\n\
         description = \"Open YATD Board Overlay\"\n\n\
         [[keys.command]]\n\
         key = \"prefix+shift+a\"\n\
         type = \"plugin_action\"\n\
         command = \"yatd.quick-capture{suffix}\"\n\
         description = \"YATD Quick Capture\"\n"
    )
}

fn herdr_bin() -> String {
    std::env::var("HERDR_BIN_PATH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "herdr".to_string())
}

fn yatd_exe() -> String {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "yatd".to_string())
}

fn build_tui_command(scope: &str, horizon: HorizonArg, compact: bool) -> String {
    let mut parts = vec![
        shell_escape(&yatd_exe()),
        "tui".to_string(),
        "--scope".to_string(),
        shell_escape(scope),
        "--horizon".to_string(),
        horizon.as_flag().to_string(),
    ];
    if compact {
        parts.push("--compact".to_string());
    }
    let cmd = parts.join(" ");
    #[cfg(unix)]
    {
        format!("exec {cmd}")
    }
    #[cfg(windows)]
    {
        cmd
    }
}

fn shell_escape(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ',' | ':'))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub async fn run_herdr_command(cmd: HerdrCommand) -> Result<()> {
    match cmd {
        HerdrCommand::Panel(args) => open_panel(args),
        HerdrCommand::PanelPair(args) => open_panel_pair(args),
        HerdrCommand::QuickCapture(args) => quick_capture(args).await,
        HerdrCommand::ConfigTemplate(args) => {
            print!("{}", render_config_template(args.windows));
            Ok(())
        }
    }
}

fn first_nonempty_env(keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

fn ensure_herdr_env() -> Result<()> {
    let inside = std::env::var("HERDR_ENV").ok().as_deref() == Some("1")
        || first_nonempty_env(&[
            "HERDR_BIN_PATH",
            "HERDR_WORKSPACE_ID",
            "HERDR_PLUGIN_WORKSPACE_ID",
            "HERDR_PANE_ID",
            "HERDR_PLUGIN_PANE_ID",
        ])
        .is_some();
    if !inside {
        return Err(anyhow!(
            "Not running inside Herdr. Run `yatd tui` directly, or invoke from a Herdr pane/keybinding."
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
struct HerdrPaneContext {
    pane_id: Option<String>,
    workspace_id: Option<String>,
    cwd: Option<PathBuf>,
}

fn resolve_herdr_context(bin: &str) -> HerdrPaneContext {
    let mut ctx = HerdrPaneContext {
        pane_id: first_nonempty_env(&["HERDR_PANE_ID", "HERDR_PLUGIN_PANE_ID"]),
        workspace_id: first_nonempty_env(&["HERDR_WORKSPACE_ID", "HERDR_PLUGIN_WORKSPACE_ID"]),
        cwd: first_nonempty_env(&["HERDR_PLUGIN_CWD", "HERDR_CWD"]).map(PathBuf::from),
    };

    if ctx.pane_id.is_none() || ctx.workspace_id.is_none() || ctx.cwd.is_none() {
        let out = if let Some(ref pid) = ctx.pane_id {
            Command::new(bin).args(["pane", "get", pid]).output().ok()
        } else {
            Command::new(bin).args(["pane", "current"]).output().ok()
        };
        if let Some(o) = out {
            if o.status.success() {
                if let Ok(val) = serde_json::from_slice::<Value>(&o.stdout) {
                    let result = val.get("result");
                    let pane_obj = result.and_then(|r| r.get("pane"));

                    if ctx.pane_id.is_none() {
                        ctx.pane_id = pane_obj
                            .and_then(|p| p.get("pane_id"))
                            .or_else(|| result.and_then(|r| r.get("pane_id")))
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string);
                    }
                    if ctx.workspace_id.is_none() {
                        ctx.workspace_id = pane_obj
                            .and_then(|p| p.get("workspace_id"))
                            .or_else(|| result.and_then(|r| r.get("workspace_id")))
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string);
                    }
                    if ctx.cwd.is_none() {
                        ctx.cwd = pane_obj
                            .and_then(|p| {
                                p.get("foreground_cwd")
                                    .or_else(|| p.get("cwd"))
                                    .or_else(|| p.get("current_dir"))
                            })
                            .or_else(|| {
                                result.and_then(|r| r.get("cwd").or_else(|| r.get("current_dir")))
                            })
                            .and_then(|v| v.as_str())
                            .map(PathBuf::from);
                    }
                }
            }
        }
    }

    if ctx.cwd.is_none() {
        ctx.cwd = std::env::current_dir().ok();
    }
    ctx
}

fn infer_entrypoint(args: &PanelArgs) -> Option<String> {
    if let Some(ref ep) = args.entrypoint {
        return Some(platform_entrypoint(ep));
    }
    if args.new_pane {
        return None;
    }
    let lower_scope = args.scope.trim().to_ascii_lowercase();
    let ep = match (lower_scope.as_str(), args.horizon) {
        (".", HorizonArg::All) if !args.compact => "project",
        (".", HorizonArg::Daily) => "daily",
        (".", HorizonArg::LongTerm) => "long-term",
        ("global" | "personal" | "global,personal", HorizonArg::All) => "reminders",
        ("all", HorizonArg::All) if !args.compact => "board",
        _ => return None,
    };
    Some(platform_entrypoint(ep))
}

fn platform_entrypoint(base: &str) -> String {
    if cfg!(windows) && !base.ends_with("-windows") {
        format!("{base}-windows")
    } else {
        base.to_string()
    }
}

pub fn build_plugin_pane_open_args(
    entrypoint: &str,
    placement: PanelPlacement,
    direction: SplitDirection,
    workspace_id: Option<&str>,
    target_pane: Option<&str>,
    cwd: Option<&str>,
    focus: bool,
) -> Vec<String> {
    let mut args = vec![
        "plugin".into(),
        "pane".into(),
        "open".into(),
        "--plugin".into(),
        "yatd".into(),
        "--entrypoint".into(),
        entrypoint.into(),
        "--placement".into(),
        placement.as_str().into(),
    ];
    match placement {
        PanelPlacement::Split | PanelPlacement::Zoomed => {
            if placement == PanelPlacement::Split {
                args.push("--direction".into());
                args.push(direction.as_str().into());
            }
            if let Some(tp) = target_pane {
                args.push("--target-pane".into());
                args.push(tp.into());
            }
        }
        PanelPlacement::Overlay | PanelPlacement::Tab => {
            if let Some(ws) = workspace_id {
                args.push("--workspace".into());
                args.push(ws.into());
            }
        }
    }
    if let Some(c) = cwd {
        args.push("--cwd".into());
        args.push(c.into());
    }
    args.push(if focus { "--focus" } else { "--no-focus" }.into());
    args
}

fn open_plugin_pane(
    bin: &str,
    entrypoint: &str,
    placement: PanelPlacement,
    direction: SplitDirection,
    ctx: &HerdrPaneContext,
    target_pane_override: Option<&str>,
    focus: bool,
) -> Result<Option<String>> {
    let tp = target_pane_override.or(ctx.pane_id.as_deref());
    let cwd_str = ctx.cwd.as_ref().map(|p| p.to_string_lossy().to_string());

    let cmd_args = build_plugin_pane_open_args(
        entrypoint,
        placement,
        direction,
        ctx.workspace_id.as_deref(),
        tp,
        cwd_str.as_deref(),
        focus,
    );

    let out = Command::new(bin)
        .args(&cmd_args)
        .output()
        .context("Running `herdr plugin pane open`")?;
    if !out.status.success() {
        return Err(anyhow!(
            "`herdr plugin pane open` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }

    Ok(extract_pane_id(&out.stdout, "pane").ok())
}

fn open_panel(args: PanelArgs) -> Result<()> {
    ensure_herdr_env()?;
    let bin = herdr_bin();
    let ctx = resolve_herdr_context(&bin);

    if let Some(ep) = infer_entrypoint(&args) {
        let opened = open_plugin_pane(
            &bin,
            &ep,
            args.placement,
            args.direction,
            &ctx,
            None,
            true,
        )?;
        println!(
            "Opened YATD `{ep}` panel{}",
            opened.map(|id| format!(" ({id})")).unwrap_or_default()
        );
        return Ok(());
    }

    // Fallback / --new-pane: spawn an arbitrary scoped raw Herdr split/tab running `yatd tui`.
    let cwd_dir = ctx.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let tui_cmd = build_tui_command(&args.scope, args.horizon, args.compact);
    let title = args.title.unwrap_or_else(|| format!("yatd:{}", args.scope));

    let pane_id = match args.placement {
        PanelPlacement::Tab => {
            let mut cmd = Command::new(&bin);
            cmd.args(["tab", "create", "--cwd"]).arg(&cwd_dir);
            if let Some(ref ws) = ctx.workspace_id {
                cmd.args(["--workspace", ws]);
            }
            let out = cmd.output().context("Running `herdr tab create`")?;
            if !out.status.success() {
                return Err(anyhow!(
                    "`herdr tab create` failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            extract_pane_id(&out.stdout, "root_pane")?
        }
        PanelPlacement::Split | PanelPlacement::Overlay | PanelPlacement::Zoomed => {
            let mut cmd = Command::new(&bin);
            cmd.args(["pane", "split", "--direction", args.direction.as_str(), "--cwd"])
                .arg(&cwd_dir);
            if let Some(ref pid) = ctx.pane_id {
                cmd.args(["--pane", pid]);
            }
            let out = cmd.output().context("Running `herdr pane split`")?;
            if !out.status.success() {
                return Err(anyhow!(
                    "`herdr pane split` failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            extract_pane_id(&out.stdout, "pane")?
        }
    };

    let _ = Command::new(&bin)
        .args(["pane", "rename", &pane_id, &title])
        .output();

    let run_out = Command::new(&bin)
        .args(["pane", "run", &pane_id, &tui_cmd])
        .output()
        .context("Running `herdr pane run`")?;
    if !run_out.status.success() {
        return Err(anyhow!(
            "`herdr pane run` failed: {}",
            String::from_utf8_lossy(&run_out.stderr)
        ));
    }

    println!("Opened YATD panel `{title}` in Herdr pane {pane_id}");
    Ok(())
}

fn open_panel_pair(args: PanelPairArgs) -> Result<()> {
    ensure_herdr_env()?;
    let bin = herdr_bin();
    let ctx = resolve_herdr_context(&bin);

    if args.scope == "." {
        let daily_ep = platform_entrypoint("daily");
        let lt_ep = platform_entrypoint("long-term");
        let daily_pane = open_plugin_pane(
            &bin,
            &daily_ep,
            PanelPlacement::Split,
            SplitDirection::Right,
            &ctx,
            None,
            true,
        )?;
        let lt_pane = open_plugin_pane(
            &bin,
            &lt_ep,
            PanelPlacement::Split,
            SplitDirection::Down,
            &ctx,
            daily_pane.as_deref(),
            false,
        )?;
        println!(
            "Opened Daily ({}) + Long-term ({}) YATD panels.",
            daily_pane.unwrap_or_else(|| "daily".into()),
            lt_pane.unwrap_or_else(|| "long-term".into())
        );
        return Ok(());
    }

    let cwd_dir = ctx.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let mut cmd1 = Command::new(&bin);
    cmd1.args(["pane", "split", "--direction", "right", "--cwd"])
        .arg(&cwd_dir);
    if let Some(ref pid) = ctx.pane_id {
        cmd1.args(["--pane", pid]);
    }
    let out1 = cmd1.output().context("Splitting pane for Daily")?;
    if !out1.status.success() {
        return Err(anyhow!(
            "`herdr pane split` failed: {}",
            String::from_utf8_lossy(&out1.stderr)
        ));
    }
    let daily_pane = extract_pane_id(&out1.stdout, "pane")?;
    let _ = Command::new(&bin)
        .args(["pane", "rename", &daily_pane, "yatd:daily"])
        .output();
    let daily_cmd = build_tui_command(&args.scope, HorizonArg::Daily, true);
    let _ = Command::new(&bin)
        .args(["pane", "run", &daily_pane, &daily_cmd])
        .output();

    let out2 = Command::new(&bin)
        .args(["pane", "split", "--pane", &daily_pane, "--direction", "down", "--cwd"])
        .arg(&cwd_dir)
        .output()
        .context("Splitting pane for Long-term")?;
    if !out2.status.success() {
        return Err(anyhow!(
            "`herdr pane split` (long-term) failed: {}",
            String::from_utf8_lossy(&out2.stderr)
        ));
    }
    let lt_pane = extract_pane_id(&out2.stdout, "pane")?;
    let _ = Command::new(&bin)
        .args(["pane", "rename", &lt_pane, "yatd:long-term"])
        .output();
    let lt_cmd = build_tui_command(&args.scope, HorizonArg::LongTerm, true);
    let _ = Command::new(&bin)
        .args(["pane", "run", &lt_pane, &lt_cmd])
        .output();

    println!("Opened Daily ({daily_pane}) + Long-term ({lt_pane}) YATD panels.");
    Ok(())
}

pub fn extract_pane_id(stdout: &[u8], key: &str) -> Result<String> {
    let val: Value = serde_json::from_slice(stdout)
        .with_context(|| format!("Parsing JSON from herdr: {}", String::from_utf8_lossy(stdout)))?;
    val.get("result")
        .and_then(|r| {
            r.get("plugin_pane")
                .and_then(|pp| pp.get("pane"))
                .and_then(|p| p.get("pane_id").or_else(|| p.get("id")))
                .or_else(|| {
                    r.get(key)
                        .and_then(|p| p.get("pane_id").or_else(|| p.get("id")).or(Some(p)))
                })
                .or_else(|| r.get("pane_id"))
        })
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .ok_or_else(|| anyhow!("Missing pane_id in herdr response: {val}"))
}

async fn quick_capture(args: QuickCaptureArgs) -> Result<()> {
    let client = DaemonClient::default_dir();
    client.ensure_running().await?;

    let snapshot = match client.request(&RpcRequest::Snapshot).await? {
        RpcMessage::Ok {
            snapshot: Some(s), ..
        } => s,
        _ => return Err(anyhow!("Could not load snapshot from daemon")),
    };

    println!("YATD Quick Capture (tokens: @10:00  ^14:30  !h  +lt  #g  #p  >ID  ?blocked)");
    print!("> ");
    io::stdout().flush()?;

    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let day_start = snapshot.settings.day_start_hour.unwrap_or(4);
    let today = Planner::new(day_start).today_date(Utc::now());
    let mut draft = QuickAdd::parse(trimmed, today, &snapshot.settings.projects)
        .ok_or_else(|| anyhow!("Task title cannot be empty"))?;

    if draft.project_id.is_none() {
        if let Some(ref scope_hint) = args.scope {
            if let Some(p) = snapshot
                .settings
                .projects
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(scope_hint))
            {
                draft.project_id = Some(p.data_source_id.clone());
            }
        }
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
            .find(|p| p.kind == yatd_core::ProjectKind::Global)
            .or_else(|| snapshot.settings.projects.first())
            .map(|p| p.data_source_id.clone());
    }

    match client.request(&RpcRequest::CreateTask { task: draft }).await? {
        RpcMessage::Ok { task: Some(t), .. } => {
            println!("Added [{}] {}", t.display_id(), t.title);
        }
        RpcMessage::Err { error } => return Err(anyhow!(error)),
        _ => {}
    }
    Ok(())
}

/// Best-effort non-blocking report of pane task count to Herdr sidebar metadata.
pub fn report_pane_metadata_best_effort(scope_label: &str, open_count: usize, attention_count: usize) {
    if std::env::var("HERDR_ENV").ok().as_deref() != Some("1") {
        return;
    }
    let Some(pane_id) = first_nonempty_env(&["HERDR_PANE_ID", "HERDR_PLUGIN_PANE_ID"]) else {
        return;
    };
    let bin = herdr_bin();
    let summary = if attention_count > 0 {
        format!("{scope_label}: {open_count} open ({attention_count}!)")
    } else {
        format!("{scope_label}: {open_count} open")
    };
    let token_arg = format!("yatd={summary}");
    std::thread::spawn(move || {
        let _ = Command::new(&bin)
            .args([
                "pane",
                "report-metadata",
                "--source",
                "yatd",
                "--token",
                &token_arg,
                &pane_id,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}
