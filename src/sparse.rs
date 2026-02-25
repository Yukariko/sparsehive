use anyhow::{bail, Result};
use std::fs;

use crate::error::SparsehiveError;
use crate::session;

pub fn add(session_id: &str, paths: &[String]) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // 파일 origin 분류를 위한 tracked 파일 목록
    let tracked_files: std::collections::HashSet<String> =
        git.ls_tree("HEAD")?.into_iter().collect();

    // 입력 경로를 tracked / non-tracked로 분류
    let mut tracked_paths = Vec::new();
    let mut symlink_paths = Vec::new();

    for p in paths {
        if p.ends_with('/') || tracked_files.contains(p) {
            tracked_paths.push(p.clone());
        } else {
            symlink_paths.push(p.clone());
        }
    }

    // tracked 패턴 추가 (기존 로직)
    if !tracked_paths.is_empty() {
        let mut patterns = git.sparse_checkout_list(&sess.session_dir)?;
        patterns.retain(|p| p != "!/*");
        for p in &tracked_paths {
            if !patterns.contains(p) {
                patterns.push(p.clone());
            }
        }
        check_untracked_safety(&git, &sess, &patterns)?;
        git.sparse_checkout_set(&sess.session_dir, &patterns)?;
    }

    // non-tracked 파일 symlink 생성
    if !symlink_paths.is_empty() {
        crate::symlink::create_symlinks(
            &sess.repo_path,
            &sess.session_dir,
            &symlink_paths,
        )?;
    }

    println!("노출 목록에 추가 완료:");
    for p in paths {
        println!("  + {p}");
    }
    Ok(())
}

pub fn remove(session_id: &str, paths: &[String]) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // 입력 경로를 sparse-checkout 패턴 / symlink로 분류
    let mut sparse_removals = Vec::new();
    let mut symlink_removals = Vec::new();

    for p in paths {
        let session_path = sess.session_dir.join(p);
        if session_path.symlink_metadata().map_or(false, |m| m.file_type().is_symlink()) {
            symlink_removals.push(p.clone());
        } else {
            sparse_removals.push(p.clone());
        }
    }

    let mut any_removed = false;

    // sparse-checkout 패턴 제거 (기존 로직)
    if !sparse_removals.is_empty() {
        let mut patterns = git.sparse_checkout_list(&sess.session_dir)?;
        let before_len = patterns.len();
        patterns.retain(|p| !sparse_removals.contains(p));
        if patterns.len() < before_len {
            any_removed = true;
            if patterns.is_empty() {
                patterns.push("!/*".to_string());
            }
            check_untracked_safety(&git, &sess, &patterns)?;
            git.sparse_checkout_set(&sess.session_dir, &patterns)?;
        }
    }

    // symlink 제거
    for p in &symlink_removals {
        let target = sess.session_dir.join(p);
        if target.symlink_metadata().map_or(false, |m| m.file_type().is_symlink()) {
            std::fs::remove_file(&target)?;
            crate::symlink::cleanup_empty_parents(&target, &sess.session_dir);
            any_removed = true;
        }
    }

    if !any_removed {
        println!("제거할 패턴이 현재 노출 목록에 없습니다.");
        return Ok(());
    }

    println!("노출 목록에서 제거 완료:");
    for p in paths {
        println!("  - {p}");
    }
    Ok(())
}

pub fn apply(session_id: &str, file: &str) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    let content = fs::read_to_string(file)?;
    let all_patterns: Vec<String> = content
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

    if all_patterns.is_empty() {
        bail!("파일에 유효한 패턴이 없습니다: {file}");
    }

    // tracked / non-tracked 분류
    let tracked_files: std::collections::HashSet<String> =
        git.ls_tree("HEAD")?.into_iter().collect();

    let mut sparse_patterns = Vec::new();
    let mut symlink_paths = Vec::new();

    for p in &all_patterns {
        if p.ends_with('/') || tracked_files.contains(p) || p.starts_with('!') {
            sparse_patterns.push(p.clone());
        } else {
            symlink_paths.push(p.clone());
        }
    }

    // sparse-checkout 적용
    if !sparse_patterns.is_empty() {
        check_untracked_safety(&git, &sess, &sparse_patterns)?;
        git.sparse_checkout_set(&sess.session_dir, &sparse_patterns)?;
    }

    // symlink 생성
    if !symlink_paths.is_empty() {
        crate::symlink::create_symlinks(
            &sess.repo_path,
            &sess.session_dir,
            &symlink_paths,
        )?;
    }

    // 기존 stale symlink 제거 (apply는 전체 교체 동작)
    crate::symlink::remove_stale_symlinks(&sess.session_dir, &symlink_paths)?;

    let total = sparse_patterns.len() + symlink_paths.len();
    println!("파일 목록 적용 완료 ({total} 패턴):");
    for p in &sparse_patterns {
        println!("  {p}");
    }
    for p in &symlink_paths {
        println!("  {p} [symlink]");
    }
    Ok(())
}

/// 패턴 재적용 전 untracked/modified 파일이 패턴에 포함되지 않으면 거부
pub(crate) fn check_untracked_safety(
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
        .map(|l| l[3..].trim())
        .filter(|l| !l.is_empty())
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
