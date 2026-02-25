use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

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

    pub fn find_repo_root(from: &Path) -> Result<PathBuf> {
        let output = Command::new("git")
            .args(["rev-parse", "--show-toplevel"])
            .current_dir(from)
            .output()
            .context("git 실행 실패. git이 설치되어 있는지 확인하세요.")?;
        if !output.status.success() {
            bail!("현재 디렉터리가 git 저장소가 아닙니다.");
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
            .context("git이 설치되어 있지 않습니다.")?;
        let version_str = String::from_utf8(output.stdout)?;
        // Parse "git version X.Y.Z"
        let parts: Vec<&str> = version_str.trim().split_whitespace().collect();
        if parts.len() < 3 {
            bail!("git 버전을 파싱할 수 없습니다: {version_str}");
        }
        let version_parts: Vec<u32> = parts[2]
            .split('.')
            .filter_map(|p| p.parse().ok())
            .collect();
        if version_parts.len() < 2 || version_parts[0] < 2 || (version_parts[0] == 2 && version_parts[1] < 25) {
            bail!("git 2.25 이상이 필요합니다. 현재 버전: {}", parts[2]);
        }
        Ok(())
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
