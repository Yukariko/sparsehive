use anyhow::{bail, Result};
use std::fs;

use crate::error::SparsehiveError;
use crate::session;

pub fn add(session_id: &str, paths: &[String]) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // 현재 패턴 가져오기
    let mut patterns = git.sparse_checkout_list(&sess.session_dir)?;

    // 빈 상태 패턴 제거
    patterns.retain(|p| p != "!/*");

    // 새 패턴 추가 (중복 제거)
    for p in paths {
        if !patterns.contains(p) {
            patterns.push(p.clone());
        }
    }

    // 패턴 재적용 전 안전 확인
    check_untracked_safety(&git, &sess, &patterns)?;

    git.sparse_checkout_set(&sess.session_dir, &patterns)?;

    println!("노출 목록에 추가 완료:");
    for p in paths {
        println!("  + {p}");
    }
    Ok(())
}

pub fn remove(session_id: &str, paths: &[String]) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    let mut patterns = git.sparse_checkout_list(&sess.session_dir)?;
    let before_len = patterns.len();

    patterns.retain(|p| !paths.contains(p));

    if patterns.len() == before_len {
        println!("제거할 패턴이 현재 노출 목록에 없습니다.");
        return Ok(());
    }

    // 빈 상태면 제외 패턴 추가
    if patterns.is_empty() {
        patterns.push("!/*".to_string());
    }

    check_untracked_safety(&git, &sess, &patterns)?;

    git.sparse_checkout_set(&sess.session_dir, &patterns)?;

    println!("노출 목록에서 제거 완료:");
    for p in paths {
        println!("  - {p}");
    }
    Ok(())
}

pub fn apply(session_id: &str, file: &str) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    let content = fs::read_to_string(file)?;
    let patterns: Vec<String> = content
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            // 인라인 주석 제거
            match l.find(" #") {
                Some(pos) => l[..pos].trim().to_string(),
                None => l.to_string(),
            }
        })
        .collect();

    if patterns.is_empty() {
        bail!("파일에 유효한 패턴이 없습니다: {file}");
    }

    check_untracked_safety(&git, &sess, &patterns)?;

    git.sparse_checkout_set(&sess.session_dir, &patterns)?;

    println!("파일 목록 적용 완료 ({} 패턴):", patterns.len());
    for p in &patterns {
        println!("  {p}");
    }
    Ok(())
}

/// 패턴 재적용 전 untracked/modified 파일이 패턴에 포함되지 않으면 거부
fn check_untracked_safety(
    git: &crate::git::Git,
    sess: &crate::metadata::SessionMeta,
    new_patterns: &[String],
) -> Result<()> {
    let status = git.status_short(&sess.session_dir)?;
    if status.trim().is_empty() {
        return Ok(());
    }

    // Extract file paths from status lines
    let changed_files: Vec<&str> = status
        .lines()
        .filter(|l| l.len() > 3)
        .filter(|l| {
            l.starts_with("??") || l.starts_with(" M") || l.starts_with("M ") || l.starts_with("A ")
        })
        .map(|l| l[3..].trim())
        .collect();

    if changed_files.is_empty() {
        return Ok(());
    }

    // Compile patterns (skip exclusion patterns starting with '!')
    let compiled: Vec<glob::Pattern> = new_patterns
        .iter()
        .filter_map(|p| {
            if p.starts_with('!') {
                return None;
            }
            // For directory patterns like "src/", match "src/**"
            let pat = if p.ends_with('/') {
                format!("{}**", p)
            } else {
                p.clone()
            };
            glob::Pattern::new(&pat).ok()
        })
        .collect();

    // Find files at risk (not matching any pattern)
    let at_risk: Vec<&str> = changed_files
        .into_iter()
        .filter(|file| {
            !compiled.iter().any(|pat| pat.matches(file))
        })
        .collect();

    if !at_risk.is_empty() {
        return Err(SparsehiveError::UncommittedChanges(format!(
            "패턴 재적용 시 다음 파일이 사라질 수 있습니다:\n{}\n\n\
             먼저 변경사항을 커밋하거나 정리한 후 다시 시도하세요.",
            at_risk.iter().map(|f| format!("  {f}")).collect::<Vec<_>>().join("\n")
        )).into());
    }

    Ok(())
}
