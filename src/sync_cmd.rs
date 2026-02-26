use anyhow::Result;
use std::io::{self, BufRead, Write};

use crate::cli::{SyncStrategy, UpdateStrategy};
use crate::error::SparsehiveError;
use crate::session;

fn confirm(prompt: &str) -> Result<bool> {
    print!("{prompt} (y/N): ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().eq_ignore_ascii_case("y"))
}

pub fn sync(session_id: &str, strategy: &SyncStrategy, yes: bool, json: bool) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // uncommitted 변경 확인
    if git.has_uncommitted_changes(&sess.session_dir)? {
        return Err(SparsehiveError::UncommittedChanges(
            "세션에 uncommitted 변경사항이 있습니다.\n\
             먼저 커밋하거나 정리한 후 다시 시도하세요.".to_string()
        ).into());
    }

    match strategy {
        SyncStrategy::Merge => {
            let diff_range = format!("{}..{}", sess.base_branch, sess.branch);
            let stat = git.diff_range_stat(&diff_range)?;
            if stat.trim().is_empty() {
                if json {
                    println!("{}", serde_json::json!({"result": "no_changes"}));
                } else {
                    println!("변경사항이 없습니다.");
                }
                return Ok(());
            }
            if !json {
                println!("--- 변경 요약 ---\n{stat}");
            }
            if !yes && !confirm("세션 브랜치를 원본 브랜치에 머지합니다. 계속하시겠습니까?")? {
                println!("취소되었습니다.");
                return Ok(());
            }
            if !json {
                println!("세션 브랜치를 원본 브랜치에 머지합니다...");
            }
            git.merge(git.repo_path(), &sess.branch)
                .map_err(|e| SparsehiveError::MergeConflict(
                    format!("머지 실패. 충돌을 수동으로 해결하세요. ({e})")
                ))?;
            if json {
                println!("{}", serde_json::json!({"result": "merged", "strategy": "merge"}));
            } else {
                println!("머지 완료.");
            }
        }
        SyncStrategy::CherryPick => {
            let log_range = format!("{}..{}", sess.base_branch, sess.branch);
            let commits = git.rev_list(&log_range)?;

            if commits.is_empty() {
                if json {
                    println!("{}", serde_json::json!({"result": "no_changes"}));
                } else {
                    println!("체리픽할 커밋이 없습니다.");
                }
                return Ok(());
            }

            if !json {
                let stat = git.diff_range_stat(&log_range)?;
                println!("--- 변경 요약 ---\n{stat}");
            }
            if !yes && !confirm("세션 브랜치의 커밋을 체리픽합니다. 계속하시겠습니까?")? {
                println!("취소되었습니다.");
                return Ok(());
            }

            if !json {
                println!("세션 브랜치의 커밋을 체리픽합니다...");
            }
            for commit in &commits {
                git.cherry_pick(commit)
                    .map_err(|e| SparsehiveError::MergeConflict(
                        format!("체리픽 실패 (커밋: {commit}). 충돌을 수동으로 해결하세요. ({e})")
                    ))?;
            }
            if json {
                println!("{}", serde_json::json!({"result": "cherry_picked", "commits": commits.len()}));
            } else {
                println!("체리픽 완료 ({} 커밋).", commits.len());
            }
        }
        SyncStrategy::Patch => {
            let diff_range = format!("{}..{}", sess.base_branch, sess.branch);
            let patch = git.diff_range(&diff_range)?;
            if patch.trim().is_empty() {
                if json {
                    println!("{}", serde_json::json!({"result": "no_changes"}));
                } else {
                    println!("변경사항이 없습니다.");
                }
            } else {
                let patch_file = sess.session_dir.join(format!("{}.patch", sess.session_id));
                std::fs::write(&patch_file, &patch)?;
                if json {
                    println!("{}", serde_json::json!({"result": "patch_created", "path": patch_file.to_string_lossy()}));
                } else {
                    println!("패치 파일 생성 완료: {}", patch_file.display());
                }
            }
        }
    }
    Ok(())
}

pub fn update(session_id: &str, strategy: &UpdateStrategy, yes: bool, json: bool) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // uncommitted 변경 확인
    if git.has_uncommitted_changes(&sess.session_dir)? {
        return Err(SparsehiveError::UncommittedChanges(
            "세션에 uncommitted 변경사항이 있습니다.\n\
             먼저 커밋 또는 스태시한 후 다시 시도하세요.".to_string()
        ).into());
    }

    let behind_range = format!("{}..{}", sess.branch, sess.base_branch);
    let behind_commits = git.rev_list(&behind_range)?;
    let behind_count = behind_commits.len();

    if behind_count == 0 {
        if json {
            println!("{}", serde_json::json!({"result": "up_to_date"}));
        } else {
            println!("이미 최신 상태입니다.");
        }
        return Ok(());
    }

    match strategy {
        UpdateStrategy::Merge => {
            if !json {
                println!(
                    "base branch({})가 {} 커밋 앞서 있습니다.",
                    sess.base_branch, behind_count
                );
            }
            if !yes && !confirm(&format!(
                "base branch({})를 세션 브랜치에 머지합니다. 계속하시겠습니까?",
                sess.base_branch
            ))? {
                println!("취소되었습니다.");
                return Ok(());
            }
            if !json {
                println!(
                    "base branch({})를 세션 브랜치에 머지합니다...",
                    sess.base_branch
                );
            }
            git.merge(&sess.session_dir, &sess.base_branch)
                .map_err(|e| SparsehiveError::MergeConflict(
                    format!("머지 실패. 충돌을 수동으로 해결하세요. ({e})")
                ))?;
            if json {
                println!("{}", serde_json::json!({"result": "merged", "strategy": "merge", "commits_merged": behind_count}));
            } else {
                println!("머지 완료.");
            }
        }
        UpdateStrategy::Rebase => {
            if !json {
                println!(
                    "base branch({})가 {} 커밋 앞서 있습니다.",
                    sess.base_branch, behind_count
                );
            }
            if !yes && !confirm(&format!(
                "세션 브랜치를 base branch({}) 위에 rebase합니다. 계속하시겠습니까?",
                sess.base_branch
            ))? {
                println!("취소되었습니다.");
                return Ok(());
            }
            if !json {
                println!(
                    "세션 브랜치를 base branch({}) 위에 rebase합니다...",
                    sess.base_branch
                );
            }
            git.rebase(&sess.session_dir, &sess.base_branch)
                .map_err(|e| SparsehiveError::MergeConflict(
                    format!("rebase 실패. 충돌을 수동으로 해결하세요. ({e})")
                ))?;
            if json {
                println!("{}", serde_json::json!({"result": "rebased", "strategy": "rebase", "commits_rebased": behind_count}));
            } else {
                println!("rebase 완료.");
            }
        }
    }
    Ok(())
}
