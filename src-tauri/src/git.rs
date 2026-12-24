//! Which git branch a project is on. Reads git's own files, so it doesn't start git and is quick
//! enough to ask every second.

use std::fs;
use std::path::{Path, PathBuf};

/// The branch checked out in `dir`, or in the closest folder above it that has a repository. Between
/// branches (a tag, a commit, a rebase) it's the short commit. None when there's no git.
pub fn branch(dir: &Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    let git = dir.ancestors().find_map(git_folder)?;
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(at) = head.strip_prefix("ref:") {
        let name = at.trim();
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        // Repositories in git's newer "reftable" format keep a placeholder here.
        return (!name.is_empty() && name != ".invalid").then(|| name.to_string());
    }
    let commit = head.len() >= 40 && head.bytes().all(|b| b.is_ascii_hexdigit());
    commit.then(|| head[..7].to_string())
}

/// `.git` is a folder, or in a worktree or submodule a file that says where the folder is.
fn git_folder(dir: &Path) -> Option<PathBuf> {
    let git = dir.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let text = fs::read_to_string(&git).ok()?;
    Some(dir.join(text.trim().strip_prefix("gitdir:")?.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("localhostel-git-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_the_branch_from_the_folder_or_one_above() {
        let top = folder("branch");
        fs::create_dir_all(top.join(".git")).unwrap();
        fs::create_dir_all(top.join("web/app")).unwrap();
        fs::write(top.join(".git/HEAD"), "ref: refs/heads/feature/new-look\n").unwrap();
        assert_eq!(branch(&top).as_deref(), Some("feature/new-look"));
        assert_eq!(
            branch(&top.join("web/app")).as_deref(),
            Some("feature/new-look")
        );
        assert_eq!(branch(&top.join("gone")), None);
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn follows_a_worktree() {
        let top = folder("worktree");
        fs::create_dir_all(top.join("main/.git/worktrees/side")).unwrap();
        fs::create_dir_all(top.join("side")).unwrap();
        fs::write(top.join("main/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            top.join("main/.git/worktrees/side/HEAD"),
            "ref: refs/heads/side\n",
        )
        .unwrap();
        fs::write(
            top.join("side/.git"),
            "gitdir: ../main/.git/worktrees/side\n",
        )
        .unwrap();
        assert_eq!(branch(&top.join("side")).as_deref(), Some("side"));
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn shows_a_short_commit_between_branches_and_nothing_for_a_broken_head() {
        let top = folder("detached");
        fs::create_dir_all(top.join(".git")).unwrap();
        let head = top.join(".git/HEAD");
        fs::write(&head, "81de46e0123456789abcdef0123456789abcdef0\n").unwrap();
        assert_eq!(branch(&top).as_deref(), Some("81de46e"));
        for broken in ["", "ref: refs/heads/.invalid\n", "nonsense\n"] {
            fs::write(&head, broken).unwrap();
            assert_eq!(branch(&top), None, "{broken:?}");
        }
        fs::remove_dir_all(top).unwrap();
    }
}
