use std::path::{Path, PathBuf};
use std::process::Command;

use crate::models::{Project, ProjectKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoContext {
    pub root: PathBuf,
    pub repo_name: String,
    pub remote_slug: Option<String>,
}

/// Inspects the git repository containing `cwd`, if any.
pub fn detect_repo(cwd: &Path) -> Option<RepoContext> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root_str.is_empty() {
        return None;
    }
    let root = PathBuf::from(&root_str);
    let repo_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());

    let remote_out = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok();

    let remote_slug = remote_out.and_then(|o| {
        if !o.status.success() {
            return None;
        }
        let raw = String::from_utf8_lossy(&o.stdout);
        normalize_remote(&raw)
    });

    Some(RepoContext {
        root,
        repo_name,
        remote_slug,
    })
}

/// Normalizes SSH (`git@github.com:user/repo.git`) or HTTPS (`https://github.com/user/repo.git`)
/// into `host/path` without `.git` suffix so macOS and Windows match identically.
pub fn normalize_remote(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .unwrap_or(trimmed);

    // Strip optional user@ prefix (e.g. git@)
    let after_user = match without_scheme.split_once('@') {
        Some((_, rest)) => rest,
        None => without_scheme,
    };

    // Convert SCP-style `host:owner/repo` -> `host/owner/repo`
    let normalized = if !after_user.contains('/') || after_user.find(':').map(|c| c < after_user.find('/').unwrap_or(usize::MAX)).unwrap_or(false) {
        // Check if host:port/path vs host:owner/repo
        if let Some((host, rest)) = after_user.split_once(':') {
            if rest.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && rest.contains('/') {
                after_user.replacen(':', "/", 1)
            } else {
                format!("{host}/{rest}")
            }
        } else {
            after_user.to_string()
        }
    } else {
        after_user.to_string()
    };

    let cleaned = normalized
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_ascii_lowercase();

    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Resolves which `Project` corresponds to `repo`.
/// Priority: exact `git_remotes` match -> `short_key` == `repo_name` -> `name` == `repo_name`.
pub fn match_project_for_repo<'a>(repo: &RepoContext, projects: &'a [Project]) -> Option<&'a Project> {
    if let Some(ref slug) = repo.remote_slug {
        if let Some(p) = projects.iter().find(|p| {
            p.kind == ProjectKind::Project
                && p.git_remotes.iter().any(|r| {
                    r.eq_ignore_ascii_case(slug)
                        || normalize_remote(r).as_deref() == Some(slug.as_str())
                })
        }) {
            return Some(p);
        }
    }

    let rname = repo.repo_name.to_ascii_lowercase();
    projects
        .iter()
        .find(|p| p.kind == ProjectKind::Project && p.short_key.as_deref().map(|k| k.eq_ignore_ascii_case(&rname)).unwrap_or(false))
        .or_else(|| {
            projects
                .iter()
                .find(|p| p.kind == ProjectKind::Project && p.name.eq_ignore_ascii_case(&rname))
        })
}
