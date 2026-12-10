use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionMode {
    #[default]
    Auto,
    Token,
    Ntn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AgentSyncScope {
    #[default]
    All,
    BoundProject,
}

impl AgentSyncScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentSyncScope::All => "all",
            AgentSyncScope::BoundProject => "bound-project",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "any" => Some(AgentSyncScope::All),
            "bound-project" | "bound" | "project" | "project-only" => {
                Some(AgentSyncScope::BoundProject)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalConfig {
    pub connection: ConnectionMode,
    pub token: Option<String>,
    pub ntn_path: Option<String>,
    pub root_page_id: Option<String>,
    pub poll_seconds: u64,
    pub day_start_hour: i32,
    pub machine_name: Option<String>,
    pub agent_sync_scope: AgentSyncScope,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            connection: ConnectionMode::Auto,
            token: None,
            ntn_path: None,
            root_page_id: None,
            poll_seconds: 20,
            day_start_hour: 4,
            machine_name: None,
            agent_sync_scope: AgentSyncScope::All,
        }
    }
}

impl LocalConfig {
    pub fn masked_token(&self) -> Option<String> {
        let tok = self.token.as_deref()?.trim();
        if tok.is_empty() {
            return None;
        }
        let chars: Vec<char> = tok.chars().collect();
        if chars.len() <= 12 {
            return Some("***".to_string());
        }
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        Some(format!("{head}...{tail}"))
    }
}

impl LocalConfig {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("config.toml");
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
        let cfg: Self = toml::from_str(&raw).with_context(|| format!("Parsing {}", path.display()))?;
        Ok(cfg)
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        let path = dir.join("config.toml");
        let raw = toml::to_string_pretty(self)?;
        let tmp = dir.join("config.toml.tmp");
        fs::write(&tmp, raw)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedAuth {
    Token(String),
    NtnCli(PathBuf),
}

pub fn config_dir() -> PathBuf {
    if let Ok(over) = std::env::var("YATD_CONFIG_DIR") {
        if !over.trim().is_empty() {
            return PathBuf::from(over);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".config"))
        .join("yatd")
}

pub fn data_dir() -> PathBuf {
    if let Ok(over) = std::env::var("YATD_DATA_DIR") {
        if !over.trim().is_empty() {
            return PathBuf::from(over);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".local/share"))
        .join("yatd")
}

pub fn runtime_dir() -> PathBuf {
    if let Ok(over) = std::env::var("YATD_RUNTIME_DIR") {
        if !over.trim().is_empty() {
            return PathBuf::from(over);
        }
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".yatd")
}

pub fn detect_hostname() -> Option<String> {
    let normalize = |raw: &str| -> Option<String> {
        let trimmed = raw.trim();
        let trimmed = trimmed
            .strip_suffix(".local")
            .or_else(|| trimmed.strip_suffix(".LOCAL"))
            .unwrap_or(trimmed)
            .trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };

    for key in ["HOSTNAME", "COMPUTERNAME"] {
        if let Ok(val) = std::env::var(key) {
            if let Some(name) = normalize(&val) {
                return Some(name);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    if let Ok(out) = Command::new("hostname").arg("-s").output() {
        if out.status.success() {
            if let Some(name) = normalize(&String::from_utf8_lossy(&out.stdout)) {
                return Some(name);
            }
        }
    }

    if let Ok(out) = Command::new("hostname").output() {
        if out.status.success() {
            if let Some(name) = normalize(&String::from_utf8_lossy(&out.stdout)) {
                return Some(name);
            }
        }
    }

    None
}

pub fn resolve_machine_name(cfg: &LocalConfig) -> Option<String> {
    if let Ok(val) = std::env::var("YATD_MACHINE") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(ref configured) = cfg.machine_name {
        let trimmed = configured.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    detect_hostname()
}

pub fn resolve_agent_sync_scope(cfg: &LocalConfig) -> AgentSyncScope {
    if let Ok(val) = std::env::var("YATD_AGENT_SYNC") {
        if let Some(scope) = AgentSyncScope::from_str_opt(&val) {
            return scope;
        }
    }
    cfg.agent_sync_scope
}

/// Resolves Notion credentials:
/// 1. `YATD_NOTION_TOKEN` env var
/// 2. `config.toml` `token`
/// 3. macOS Keychain (`com.shonenada.yatd` / `notion-token`, shared with YATD.app)
/// 4. `ntn` CLI binary (unless `connection == Token`)
pub fn resolve_auth(cfg: &LocalConfig) -> Option<ResolvedAuth> {
    if cfg.connection != ConnectionMode::Ntn {
        if let Ok(env_tok) = std::env::var("YATD_NOTION_TOKEN") {
            let trimmed = env_tok.trim();
            if !trimmed.is_empty() {
                return Some(ResolvedAuth::Token(trimmed.to_string()));
            }
        }
        if let Some(ref tok) = cfg.token {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                return Some(ResolvedAuth::Token(trimmed.to_string()));
            }
        }
        if let Some(kc_tok) = read_macos_keychain() {
            return Some(ResolvedAuth::Token(kc_tok));
        }
    }

    if cfg.connection != ConnectionMode::Token {
        if let Some(ntn) = locate_ntn(cfg.ntn_path.as_deref()) {
            return Some(ResolvedAuth::NtnCli(ntn));
        }
    }

    None
}

#[cfg(target_os = "macos")]
pub fn read_macos_keychain() -> Option<String> {
    let out = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "com.shonenada.yatd",
            "-a",
            "notion-token",
            "-w",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn read_macos_keychain() -> Option<String> {
    None
}

pub fn locate_ntn(preferred: Option<&str>) -> Option<PathBuf> {
    if let Some(pref) = preferred {
        let p = PathBuf::from(pref);
        if p.is_file() {
            return Some(p);
        }
    }
    let home = dirs::home_dir();
    let mut candidates = Vec::new();
    if let Some(ref h) = home {
        candidates.push(h.join(".local/bin/ntn"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/ntn"));
    candidates.push(PathBuf::from("/usr/local/bin/ntn"));
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(out) = Command::new("which").arg("ntn").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    let p = PathBuf::from(s);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("where").arg("ntn").output() {
            if out.status.success() {
                if let Some(first) = String::from_utf8_lossy(&out.stdout).lines().next() {
                    let p = PathBuf::from(first.trim());
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    None
}
