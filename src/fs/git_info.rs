use std::fs;
use std::path::{Path, PathBuf};

/// Ultra-fast (< 0.05 ms) Git branch detection by reading `.git/HEAD` directly.
/// Never spawns `git.exe`, supports normal repos, detached HEAD, and `.git` worktree pointer files.
pub fn detect_git_branch(dir: &Path) -> Option<String> {
    let mut cur = dir;
    for _ in 0..14 {
        let dot_git = cur.join(".git");
        if let Ok(meta) = fs::symlink_metadata(&dot_git) {
            let head_path = if meta.is_dir() {
                dot_git.join("HEAD")
            } else if meta.is_file() {
                // Submodule or git worktree: `.git` contains `gitdir: <path>`
                let text = fs::read_to_string(&dot_git).ok()?;
                let raw = text.trim().strip_prefix("gitdir:")?.trim();
                let resolved = PathBuf::from(raw);
                let gitdir = if resolved.is_absolute() {
                    resolved
                } else {
                    cur.join(resolved)
                };
                gitdir.join("HEAD")
            } else {
                return None;
            };

            let head = fs::read_to_string(head_path).ok()?;
            return parse_git_head(&head);
        }
        cur = cur.parent()?;
    }
    None
}

fn parse_git_head(content: &str) -> Option<String> {
    let trimmed = content.trim();
    if let Some(r) = trimmed.strip_prefix("ref:") {
        let r = r.trim();
        let branch = r
            .strip_prefix("refs/heads/")
            .or_else(|| r.strip_prefix("refs/tags/"))
            .unwrap_or(r);
        if !branch.is_empty() {
            return Some(branch.to_string());
        }
    } else if trimmed.len() >= 7 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("@{}", &trimmed[..7]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_git_head() {
        assert_eq!(parse_git_head("ref: refs/heads/main\n").as_deref(), Some("main"));
        assert_eq!(
            parse_git_head("ref: refs/heads/feature/ui\r\n").as_deref(),
            Some("feature/ui")
        );
        assert_eq!(
            parse_git_head("a1b2c3d4e5f6789012345678901234567890abcd\n").as_deref(),
            Some("@a1b2c3d")
        );
    }
}
