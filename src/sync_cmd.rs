use anyhow::{bail, Result};
use std::process::Command;

use crate::cli::{SyncStrategy, UpdateStrategy};
use crate::session;

pub fn sync(session_id: &str, strategy: &SyncStrategy) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // uncommitted 변경 확인
    if git.has_uncommitted_changes(&sess.session_dir)? {
        bail!(
            "세션에 uncommitted 변경사항이 있습니다.\n\
             먼저 커밋하거나 정리한 후 다시 시도하세요."
        );
    }

    match strategy {
        SyncStrategy::Merge => {
            println!("세션 브랜치를 원본 브랜치에 머지합니다...");
            let output = Command::new("git")
                .args(["merge", &sess.branch])
                .current_dir(git.repo_path())
                .status()?;
            if !output.success() {
                bail!("머지 실패. 충돌을 수동으로 해결하세요.");
            }
            println!("머지 완료.");
        }
        SyncStrategy::CherryPick => {
            println!("세션 브랜치의 커밋을 체리픽합니다...");
            // 세션 브랜치에서 base 이후의 커밋 목록
            let log_range = format!("{}..{}", sess.base_branch, sess.branch);
            let output = Command::new("git")
                .args(["rev-list", "--reverse", &log_range])
                .current_dir(git.repo_path())
                .output()?;
            let commits = String::from_utf8(output.stdout)?;
            let commits: Vec<&str> = commits.lines().collect();

            if commits.is_empty() {
                println!("체리픽할 커밋이 없습니다.");
                return Ok(());
            }

            for commit in &commits {
                let status = Command::new("git")
                    .args(["cherry-pick", commit])
                    .current_dir(git.repo_path())
                    .status()?;
                if !status.success() {
                    bail!("체리픽 실패 (커밋: {commit}). 충돌을 수동으로 해결하세요.");
                }
            }
            println!("체리픽 완료 ({} 커밋).", commits.len());
        }
        SyncStrategy::Patch => {
            println!("패치 파일을 생성합니다...");
            let diff_range = format!("{}..{}", sess.base_branch, sess.branch);
            let output = Command::new("git")
                .args(["diff", &diff_range])
                .current_dir(git.repo_path())
                .output()?;
            let patch = String::from_utf8(output.stdout)?;
            if patch.trim().is_empty() {
                println!("변경사항이 없습니다.");
            } else {
                let patch_file = format!("{}.patch", sess.session_id);
                std::fs::write(&patch_file, &patch)?;
                println!("패치 파일 생성 완료: {patch_file}");
            }
        }
    }
    Ok(())
}

pub fn update(session_id: &str, strategy: &UpdateStrategy) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // uncommitted 변경 확인
    if git.has_uncommitted_changes(&sess.session_dir)? {
        bail!(
            "세션에 uncommitted 변경사항이 있습니다.\n\
             먼저 커밋 또는 스태시한 후 다시 시도하세요."
        );
    }

    match strategy {
        UpdateStrategy::Merge => {
            println!(
                "base branch({})를 세션 브랜치에 머지합니다...",
                sess.base_branch
            );
            let status = Command::new("git")
                .args(["merge", &sess.base_branch])
                .current_dir(&sess.session_dir)
                .status()?;
            if !status.success() {
                bail!("머지 실패. 충돌을 수동으로 해결하세요.");
            }
            println!("머지 완료.");
        }
        UpdateStrategy::Rebase => {
            println!(
                "세션 브랜치를 base branch({}) 위에 rebase합니다...",
                sess.base_branch
            );
            let status = Command::new("git")
                .args(["rebase", &sess.base_branch])
                .current_dir(&sess.session_dir)
                .status()?;
            if !status.success() {
                bail!("rebase 실패. 충돌을 수동으로 해결하세요.");
            }
            println!("rebase 완료.");
        }
    }
    Ok(())
}
