use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use clap::{Subcommand, ValueEnum};

pub const EMBEDDED_SKILL_MD: &str = include_str!("../../../skills/yatd/SKILL.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SkillTarget {
    Agents,
    Claude,
    Codex,
    Grok,
    Antigravity,
    AntigravityCli,
    AntigravityIde,
    All,
}

#[derive(Subcommand, Debug)]
pub enum SkillCommand {
    /// Print the embedded YATD agent SKILL.md
    Print,
    /// Install the YATD SKILL.md for local coding agents
    Install {
        /// Target agent skill directory preset
        #[arg(long, value_enum, default_value_t = SkillTarget::Agents)]
        target: SkillTarget,
        /// Custom directory to write SKILL.md into (overrides --target)
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Overwrite an existing modified SKILL.md
        #[arg(long)]
        force: bool,
    },
    /// Show installation status across agent skill directories
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    AlreadyUpToDate,
    SkippedModified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillStatus {
    Missing,
    Installed,
    Outdated,
}

pub fn run_skill_command(cmd: SkillCommand) -> Result<()> {
    match cmd {
        SkillCommand::Print => {
            print!("{EMBEDDED_SKILL_MD}");
            Ok(())
        }
        SkillCommand::Install { target, dir, force } => {
            if let Some(custom_dir) = dir {
                let path = custom_dir.join("SKILL.md");
                match install_to_path(&path, EMBEDDED_SKILL_MD, force)? {
                    InstallOutcome::Installed => println!("Installed {}", path.display()),
                    InstallOutcome::AlreadyUpToDate => println!("Up to date: {}", path.display()),
                    InstallOutcome::SkippedModified => {
                        return Err(anyhow!(
                            "Existing {} differs from embedded SKILL.md (pass --force to overwrite)",
                            path.display()
                        ));
                    }
                }
                return Ok(());
            }

            let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not determine home directory"))?;
            let paths = resolve_target_paths(&home, target);
            let mut any_conflict = false;
            for (label, path) in paths {
                match install_to_path(&path, EMBEDDED_SKILL_MD, force)? {
                    InstallOutcome::Installed => println!("Installed [{label}] {}", path.display()),
                    InstallOutcome::AlreadyUpToDate => {
                        println!("Up to date [{label}] {}", path.display())
                    }
                    InstallOutcome::SkippedModified => {
                        eprintln!(
                            "Skipped [{label}] {}: modified locally (pass --force to overwrite)",
                            path.display()
                        );
                        any_conflict = true;
                    }
                }
            }
            if any_conflict {
                return Err(anyhow!("Some skill targets had local modifications; re-run with --force to overwrite"));
            }
            Ok(())
        }
        SkillCommand::Status => {
            let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not determine home directory"))?;
            for (label, path) in all_preset_paths(&home) {
                let status = check_status(&path, EMBEDDED_SKILL_MD);
                let tag = match status {
                    SkillStatus::Installed => "installed",
                    SkillStatus::Outdated => "outdated/modified",
                    SkillStatus::Missing => "missing",
                };
                println!("{label:<16} {tag:<18} {}", path.display());
            }
            Ok(())
        }
    }
}

pub fn all_preset_paths(home: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("agents", home.join(".agents/skills/yatd/SKILL.md")),
        ("claude", home.join(".claude/skills/yatd/SKILL.md")),
        ("codex", home.join(".codex/skills/yatd/SKILL.md")),
        ("grok", home.join(".grok/skills/yatd/SKILL.md")),
        ("antigravity", home.join(".gemini/antigravity/skills/yatd/SKILL.md")),
        ("antigravity-cli", home.join(".gemini/antigravity-cli/skills/yatd/SKILL.md")),
        ("antigravity-ide", home.join(".gemini/antigravity-ide/skills/yatd/SKILL.md")),
    ]
}

pub fn resolve_target_paths(home: &Path, target: SkillTarget) -> Vec<(&'static str, PathBuf)> {
    match target {
        SkillTarget::Agents => vec![("agents", home.join(".agents/skills/yatd/SKILL.md"))],
        SkillTarget::Claude => vec![("claude", home.join(".claude/skills/yatd/SKILL.md"))],
        SkillTarget::Codex => vec![("codex", home.join(".codex/skills/yatd/SKILL.md"))],
        SkillTarget::Grok => vec![("grok", home.join(".grok/skills/yatd/SKILL.md"))],
        SkillTarget::Antigravity => {
            vec![("antigravity", home.join(".gemini/antigravity/skills/yatd/SKILL.md"))]
        }
        SkillTarget::AntigravityCli => {
            vec![("antigravity-cli", home.join(".gemini/antigravity-cli/skills/yatd/SKILL.md"))]
        }
        SkillTarget::AntigravityIde => {
            vec![("antigravity-ide", home.join(".gemini/antigravity-ide/skills/yatd/SKILL.md"))]
        }
        SkillTarget::All => {
            let mut out = vec![
                ("agents", home.join(".agents/skills/yatd/SKILL.md")),
                ("claude", home.join(".claude/skills/yatd/SKILL.md")),
            ];
            if home.join(".codex").exists() {
                out.push(("codex", home.join(".codex/skills/yatd/SKILL.md")));
            }
            if home.join(".grok").exists() {
                out.push(("grok", home.join(".grok/skills/yatd/SKILL.md")));
            }
            if home.join(".gemini/antigravity").exists() {
                out.push(("antigravity", home.join(".gemini/antigravity/skills/yatd/SKILL.md")));
            }
            if home.join(".gemini/antigravity-cli").exists() {
                out.push((
                    "antigravity-cli",
                    home.join(".gemini/antigravity-cli/skills/yatd/SKILL.md"),
                ));
            }
            if home.join(".gemini/antigravity-ide").exists() {
                out.push((
                    "antigravity-ide",
                    home.join(".gemini/antigravity-ide/skills/yatd/SKILL.md"),
                ));
            }
            out
        }
    }
}

pub fn install_to_path(path: &Path, content: &str, force: bool) -> Result<InstallOutcome> {
    if path.exists() {
        let existing = fs::read_to_string(path)
            .with_context(|| format!("Reading existing {}", path.display()))?;
        if existing == content {
            return Ok(InstallOutcome::AlreadyUpToDate);
        }
        if !force {
            return Ok(InstallOutcome::SkippedModified);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating directory {}", parent.display()))?;
    }
    fs::write(path, content).with_context(|| format!("Writing {}", path.display()))?;
    Ok(InstallOutcome::Installed)
}

pub fn check_status(path: &Path, content: &str) -> SkillStatus {
    if !path.exists() {
        return SkillStatus::Missing;
    }
    match fs::read_to_string(path) {
        Ok(existing) if existing == content => SkillStatus::Installed,
        _ => SkillStatus::Outdated,
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn embedded_skill_has_required_frontmatter() {
        assert!(EMBEDDED_SKILL_MD.starts_with("---\n"));
        assert!(EMBEDDED_SKILL_MD.contains("name: yatd\n"));
        assert!(EMBEDDED_SKILL_MD.contains("yatd rm"));
        assert!(EMBEDDED_SKILL_MD.contains("--wait"));
    }

    #[test]
    fn skill_install_is_idempotent_and_protects_modified_files() {
        let base = std::env::temp_dir().join(format!("yatd-skill-test-{}", Uuid::new_v4()));
        let target = base.join("skills/yatd/SKILL.md");

        assert_eq!(check_status(&target, EMBEDDED_SKILL_MD), SkillStatus::Missing);
        assert_eq!(
            install_to_path(&target, EMBEDDED_SKILL_MD, false).unwrap(),
            InstallOutcome::Installed
        );
        assert_eq!(check_status(&target, EMBEDDED_SKILL_MD), SkillStatus::Installed);

        // Second install without changes is a no-op
        assert_eq!(
            install_to_path(&target, EMBEDDED_SKILL_MD, false).unwrap(),
            InstallOutcome::AlreadyUpToDate
        );

        // Local modification is protected unless force=true
        fs::write(&target, "custom modified skill").unwrap();
        assert_eq!(check_status(&target, EMBEDDED_SKILL_MD), SkillStatus::Outdated);
        assert_eq!(
            install_to_path(&target, EMBEDDED_SKILL_MD, false).unwrap(),
            InstallOutcome::SkippedModified
        );
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "custom modified skill"
        );

        // force=true overwrites cleanly
        assert_eq!(
            install_to_path(&target, EMBEDDED_SKILL_MD, true).unwrap(),
            InstallOutcome::Installed
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), EMBEDDED_SKILL_MD);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_target_all_includes_existing_optional_agent_dirs() {
        let home = std::env::temp_dir().join(format!("yatd-skill-home-{}", Uuid::new_v4()));
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::create_dir_all(home.join(".grok")).unwrap();
        fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
        fs::create_dir_all(home.join(".gemini/antigravity-ide")).unwrap();

        let targets = resolve_target_paths(&home, SkillTarget::All);
        let labels: Vec<&str> = targets.iter().map(|(l, _)| *l).collect();
        assert!(labels.contains(&"agents"));
        assert!(labels.contains(&"claude"));
        assert!(labels.contains(&"codex"));
        assert!(labels.contains(&"grok"));
        assert!(!labels.contains(&"antigravity"));
        assert!(labels.contains(&"antigravity-cli"));
        assert!(labels.contains(&"antigravity-ide"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn resolve_antigravity_cli_ide_and_grok_targets_directly() {
        let home = PathBuf::from("/tmp/yatd-skill-home-direct");
        assert_eq!(
            resolve_target_paths(&home, SkillTarget::Grok),
            vec![("grok", home.join(".grok/skills/yatd/SKILL.md"))]
        );
        assert_eq!(
            resolve_target_paths(&home, SkillTarget::AntigravityCli),
            vec![(
                "antigravity-cli",
                home.join(".gemini/antigravity-cli/skills/yatd/SKILL.md")
            )]
        );
        assert_eq!(
            resolve_target_paths(&home, SkillTarget::AntigravityIde),
            vec![(
                "antigravity-ide",
                home.join(".gemini/antigravity-ide/skills/yatd/SKILL.md")
            )]
        );

        let all_labels: Vec<&str> = all_preset_paths(&home).into_iter().map(|(l, _)| l).collect();
        assert_eq!(
            all_labels,
            vec![
                "agents",
                "claude",
                "codex",
                "grok",
                "antigravity",
                "antigravity-cli",
                "antigravity-ide",
            ]
        );
    }
}
