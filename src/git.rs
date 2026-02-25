use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::SparsehiveError;

pub struct Git {
    repo_path: PathBuf,
}

impl Git {
    pub fn new(repo_path: &Path) -> Self {
        Self {
            repo_path: repo_path.to_path_buf(),
        }
    }

    pub fn from_current_dir() -> Result<Self> {
        let root = Self::find_repo_root(&std::env::current_dir()?)?;
        Ok(Self::new(&root))
    }

    pub fn repo_path(&self) -> &Path {
        &self.repo_path
    }

    /// git 저장소의 루트 경로를 찾는다.
    /// worktree 내부에서 실행된 경우에도 원본 저장소의 루트를 반환한다.
    pub fn find_repo_root(from: &Path) -> Result<PathBuf> {
        // 먼저 --git-common-dir로 공유 .git 디렉터리를 확인하여
        // worktree인 경우 원본 저장소를 찾는다.
        let common_dir_output = Command::new("git")
            .args(["rev-parse", "--git-common-dir"])
            .current_dir(from)
            .output()
            .map_err(|e| SparsehiveError::GitNotInstalled(
                format!("git 실행 실패. git이 설치되어 있는지 확인하세요. ({e})")
            ))?;

        if common_dir_output.status.success() {
            let common_dir = String::from_utf8(common_dir_output.stdout)?.trim().to_string();
            let common_path = if std::path::Path::new(&common_dir).is_absolute() {
                PathBuf::from(&common_dir)
            } else {
                from.join(&common_dir)
            };

            // common dir이 .git/worktrees/... 가 아닌 .git 자체를 가리키면
            // 그 부모가 원본 저장소 루트
            if let Ok(canonical) = common_path.canonicalize() {
                if canonical.file_name().is_some_and(|n| n == ".git") {
                    if let Some(parent) = canonical.parent() {
                        return Ok(parent.to_path_buf());
                    }
                }
            }
        }

        // fallback: --show-toplevel (일반 저장소이거나 위 방법이 실패한 경우)
        let output = Command::new("git")
            .args(["rev-parse", "--show-toplevel"])
            .current_dir(from)
            .output()
            .map_err(|e| SparsehiveError::GitNotInstalled(
                format!("git 실행 실패. git이 설치되어 있는지 확인하세요. ({e})")
            ))?;
        if !output.status.success() {
            return Err(SparsehiveError::NotAGitRepo(
                "현재 디렉터리가 git 저장소가 아닙니다.".to_string()
            ).into());
        }
        let path = String::from_utf8(output.stdout)?.trim().to_string();
        Ok(PathBuf::from(path))
    }

    pub fn head_commit_short(&self) -> Result<String> {
        let output = self.run(&["rev-parse", "--short=8", "HEAD"])?;
        Ok(output.trim().to_string())
    }

    pub fn head_branch(&self) -> Result<String> {
        let output = self.run(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        Ok(output.trim().to_string())
    }

    pub fn worktree_add(&self, path: &Path, branch: &str) -> Result<()> {
        self.run(&[
            "worktree",
            "add",
            "-b",
            branch,
            &path.to_string_lossy(),
        ])?;
        Ok(())
    }

    pub fn worktree_remove(&self, path: &Path, force: bool) -> Result<()> {
        let path_str = path.to_string_lossy().to_string();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&path_str);
        self.run(&args)?;
        Ok(())
    }

    pub fn branch_delete(&self, branch: &str, force: bool) -> Result<()> {
        let flag = if force { "-D" } else { "-d" };
        self.run(&["branch", flag, branch])?;
        Ok(())
    }

    pub fn sparse_checkout_init_no_cone(&self, worktree_path: &Path) -> Result<()> {
        Self::run_at(worktree_path, &["sparse-checkout", "init", "--no-cone"])?;
        Ok(())
    }

    pub fn sparse_checkout_set(&self, worktree_path: &Path, patterns: &[String]) -> Result<()> {
        let mut args = vec!["sparse-checkout", "set", "--no-cone"];
        let pattern_refs: Vec<&str> = patterns.iter().map(|s| s.as_str()).collect();
        args.extend(pattern_refs);
        Self::run_at(worktree_path, &args)?;
        Ok(())
    }

    pub fn sparse_checkout_list(&self, worktree_path: &Path) -> Result<Vec<String>> {
        let output = Self::run_at(worktree_path, &["sparse-checkout", "list"])?;
        Ok(output.lines().map(|l| l.to_string()).collect())
    }

    pub fn status_short(&self, worktree_path: &Path) -> Result<String> {
        Self::run_at(worktree_path, &["status", "--short"])
    }

    pub fn diff_stat(&self, worktree_path: &Path) -> Result<String> {
        Self::run_at(worktree_path, &["diff", "--stat"])
    }

    pub fn has_uncommitted_changes(&self, worktree_path: &Path) -> Result<bool> {
        let status = self.status_short(worktree_path)?;
        Ok(!status.trim().is_empty())
    }

    pub fn check_git_version() -> Result<()> {
        let output = Command::new("git")
            .arg("--version")
            .output()
            .map_err(|e| SparsehiveError::GitNotInstalled(
                format!("git이 설치되어 있지 않습니다. ({e})")
            ))?;
        let version_str = String::from_utf8(output.stdout)?;
        // Parse "git version X.Y.Z"
        let parts: Vec<&str> = version_str.split_whitespace().collect();
        if parts.len() < 3 {
            bail!("git 버전을 파싱할 수 없습니다: {version_str}");
        }
        let segments: Vec<&str> = parts[2].split('.').collect();
        if segments.len() < 2 {
            bail!("git 버전 형식을 인식할 수 없습니다: {}", parts[2]);
        }
        let major: u32 = segments[0].parse()
            .map_err(|_| anyhow::anyhow!("git major 버전 파싱 실패: {}", segments[0]))?;
        let minor: u32 = segments[1].parse()
            .map_err(|_| anyhow::anyhow!("git minor 버전 파싱 실패: {}", segments[1]))?;
        if major < 2 || (major == 2 && minor < 25) {
            return Err(SparsehiveError::GitNotInstalled(
                format!("git 2.25 이상이 필요합니다. 현재 버전: {}", parts[2])
            ).into());
        }
        Ok(())
    }

    pub fn merge(&self, worktree_path: &Path, branch: &str) -> Result<()> {
        Self::run_at(worktree_path, &["merge", branch])?;
        Ok(())
    }

    pub fn cherry_pick(&self, commit: &str) -> Result<()> {
        self.run(&["cherry-pick", commit])?;
        Ok(())
    }

    pub fn rebase(&self, worktree_path: &Path, base: &str) -> Result<()> {
        Self::run_at(worktree_path, &["rebase", base])?;
        Ok(())
    }

    pub fn rev_list(&self, range: &str) -> Result<Vec<String>> {
        let output = self.run(&["rev-list", "--reverse", range])?;
        Ok(output.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect())
    }

    pub fn diff_range(&self, range: &str) -> Result<String> {
        self.run(&["diff", range])
    }

    pub fn diff_range_stat(&self, range: &str) -> Result<String> {
        self.run(&["diff", "--stat", range])
    }

    pub fn has_unsynced_commits(&self, base_branch: &str, session_branch: &str) -> Result<bool> {
        let range = format!("{}..{}", base_branch, session_branch);
        let commits = self.rev_list(&range)?;
        Ok(!commits.is_empty())
    }

    pub fn ls_tree(&self, treeish: &str) -> Result<Vec<String>> {
        let output = self.run(&["ls-tree", "-r", "--name-only", treeish])?;
        Ok(output.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect())
    }

    /// 원본 저장소의 인덱스에 있는 모든 파일 목록 반환 (committed + staged)
    pub fn ls_cached(&self) -> Result<Vec<String>> {
        let output = self.run(&["ls-files", "--cached"])?;
        Ok(output.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect())
    }

    /// 원본 저장소에서 untracked 파일 목록 반환 (gitignore에 해당하지 않는 것만)
    pub fn ls_untracked(&self) -> Result<Vec<String>> {
        let output = self.run(&["ls-files", "--others", "--exclude-standard"])?;
        Ok(output.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect())
    }

    /// 원본 저장소에서 수정된(unstaged/staged) 파일 경로 목록 반환
    pub fn modified_files(&self) -> Result<Vec<String>> {
        let output = self.run(&["diff", "--name-only", "HEAD"])?;
        Ok(output
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect())
    }

    /// sparse checkout worktree에서 실제 체크아웃된 파일 목록 반환
    pub fn ls_checked_out(&self, worktree_path: &Path) -> Result<Vec<String>> {
        let output = Self::run_at(worktree_path, &["ls-files", "-t"])?;
        Ok(output
            .lines()
            .filter_map(|l| l.strip_prefix("H ").map(|s| s.to_string()))
            .collect())
    }

    /// 원본 저장소에서 .gitignore에 의해 무시된 파일 목록 반환
    pub fn ls_ignored(&self) -> Result<Vec<String>> {
        let output = self.run(&["ls-files", "--others", "--ignored", "--exclude-standard"])?;
        Ok(output.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect())
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        Self::run_at(&self.repo_path, args)
    }

    fn run_at(path: &Path, args: &[&str]) -> Result<String> {
        let output = Command::new("git")
            .args(args)
            .current_dir(path)
            .output()
            .with_context(|| format!("git {} 실행 실패", args.join(" ")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("git {} 실패: {}", args.join(" "), stderr.trim());
        }
        Ok(String::from_utf8(output.stdout)?)
    }
}
