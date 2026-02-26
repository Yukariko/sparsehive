use anyhow::{bail, Result};
use std::fs;

use crate::error::SparsehiveError;
use crate::session;

pub fn add(session_id: &str, paths: &[String], json: bool) -> Result<()> {
    add_inner(session_id, paths)?;

    if json {
        let value = serde_json::json!({"added": paths});
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("노출 목록에 추가 완료:");
        for p in paths {
            println!("  + {p}");
        }
    }
    Ok(())
}

/// add 핵심 로직. 출력 없이 파일만 추가한다. create --files 에서 호출.
pub(crate) fn add_inner(session_id: &str, paths: &[String]) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // 경로 검증: 절대 경로 및 path traversal 방지
    for p in paths {
        validate_pattern_path(p)?;
    }

    // 파일 origin 분류를 위한 tracked 파일 목록
    let tracked_files: std::collections::HashSet<String> =
        git.ls_tree("HEAD")?.into_iter().collect();

    // 입력 경로를 tracked / non-tracked로 분류
    let mut tracked_paths = Vec::new();
    let mut copy_paths = Vec::new();

    for p in paths {
        if p.ends_with('/') || tracked_files.contains(p) {
            tracked_paths.push(p.clone());
        } else {
            copy_paths.push(p.clone());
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

    // non-tracked 파일 복사
    if !copy_paths.is_empty() {
        crate::copies::create_copies(
            &sess.repo_path,
            &sess.session_dir,
            &copy_paths,
        )?;
    }

    // Item 2: 원본 저장소 수정 내용을 세션에 반영
    copy_repo_modifications(&git, &sess)?;

    Ok(())
}

pub fn remove(session_id: &str, paths: &[String], json: bool) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    // 입력 경로를 sparse-checkout 패턴 / 복사 파일로 분류
    let mut sparse_removals = Vec::new();
    let mut copy_removals = Vec::new();

    let manifest = crate::copies::load_copies_manifest(&sess.session_dir)?;
    for p in paths {
        if manifest.iter().any(|m| m == p) {
            copy_removals.push(p.clone());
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

    // 복사 파일 제거
    if !copy_removals.is_empty() {
        for p in &copy_removals {
            let target = sess.session_dir.join(p);
            if target.exists() {
                std::fs::remove_file(&target)?;
                crate::copies::cleanup_empty_parents(&target, &sess.session_dir);
                any_removed = true;
            }
        }
        // 매니페스트 갱신
        let new_manifest: Vec<String> = manifest
            .into_iter()
            .filter(|p| !copy_removals.contains(p))
            .collect();
        crate::copies::save_copies_manifest(&sess.session_dir, &new_manifest)?;
    }

    if !any_removed {
        if json {
            println!("{}", serde_json::json!({"removed": []}));
        } else {
            println!("제거할 패턴이 현재 노출 목록에 없습니다.");
        }
        return Ok(());
    }

    if json {
        let value = serde_json::json!({"removed": paths});
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("노출 목록에서 제거 완료:");
        for p in paths {
            println!("  - {p}");
        }
    }
    Ok(())
}

pub fn import(session_id: &str, file: &str, json: bool) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    let content = if file == "-" {
        use std::io::Read;
        const MAX_STDIN_SIZE: u64 = 10 * 1024 * 1024; // 10 MB
        let mut buf = String::new();
        std::io::stdin().lock().take(MAX_STDIN_SIZE).read_to_string(&mut buf)?;
        if buf.len() as u64 >= MAX_STDIN_SIZE {
            bail!("stdin 입력이 최대 크기 (10 MB)를 초과했습니다.");
        }
        buf
    } else {
        fs::read_to_string(file)?
    };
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

    // 경로 검증: 절대 경로 및 path traversal 방지
    for p in &all_patterns {
        if !p.starts_with('!') {
            validate_pattern_path(p)?;
        }
    }

    // tracked / non-tracked 분류
    let tracked_files: std::collections::HashSet<String> =
        git.ls_tree("HEAD")?.into_iter().collect();

    let mut sparse_patterns = Vec::new();
    let mut copy_paths = Vec::new();

    for p in &all_patterns {
        if p.ends_with('/') || tracked_files.contains(p) || p.starts_with('!') {
            sparse_patterns.push(p.clone());
        } else {
            copy_paths.push(p.clone());
        }
    }

    // sparse-checkout 적용
    if !sparse_patterns.is_empty() {
        check_untracked_safety(&git, &sess, &sparse_patterns)?;
        git.sparse_checkout_set(&sess.session_dir, &sparse_patterns)?;
    }

    // 복사 파일 생성
    if !copy_paths.is_empty() {
        crate::copies::create_copies(
            &sess.repo_path,
            &sess.session_dir,
            &copy_paths,
        )?;
    }

    // 기존 stale 복사 파일 제거 (apply는 전체 교체 동작)
    crate::copies::remove_stale_copies(&sess.session_dir, &copy_paths)?;

    // Item 2: 원본 저장소 수정 내용을 세션에 반영
    copy_repo_modifications(&git, &sess)?;

    let total = sparse_patterns.len() + copy_paths.len();
    if json {
        let value = serde_json::json!({
            "patterns": sparse_patterns,
            "copies": copy_paths,
            "total": total,
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("파일 목록 적용 완료 ({total} 패턴):");
        for p in &sparse_patterns {
            println!("  {p}");
        }
        for p in &copy_paths {
            println!("  {p} [copy]");
        }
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

/// 원본 저장소에서 수정된(unstaged/staged) 파일의 내용을 세션 worktree에 복사한다.
/// 세션에서 이미 수정된 파일은 건너뛴다 (세션 변경 보존).
pub(crate) fn copy_repo_modifications(
    git: &crate::git::Git,
    sess: &crate::metadata::SessionMeta,
) -> Result<()> {
    let repo_modified = match git.modified_files() {
        Ok(files) => files,
        Err(_) => return Ok(()),
    };
    if repo_modified.is_empty() {
        return Ok(());
    }

    // 세션에서 이미 수정된 파일은 건너뜀
    let session_modified: std::collections::HashSet<String> =
        match git.status_short(&sess.session_dir) {
            Ok(status) => status
                .lines()
                .filter_map(|l| l.get(3..))
                .map(|s| {
                    let path = s.trim();
                    match path.rsplit_once(" -> ") {
                        Some((_old, new)) => new.to_string(),
                        None => path.to_string(),
                    }
                })
                .filter(|l| !l.is_empty())
                .collect(),
            Err(_) => return Ok(()),
        };

    let mut copied = Vec::new();
    for file in &repo_modified {
        if session_modified.contains(file) {
            continue;
        }
        let src = git.repo_path().join(file);
        let dst = sess.session_dir.join(file);
        // 원본에 파일이 있고, 세션에도 체크아웃된 경우에만 복사
        if src.is_file() && dst.is_file() {
            if let Err(e) = std::fs::copy(&src, &dst) {
                eprintln!("경고: 수정 파일 반영 실패 ({}): {}", file, e);
            } else {
                copied.push(file.clone());
            }
        }
    }

    if !copied.is_empty() {
        eprintln!("원본 수정 내용 반영 ({} 개):", copied.len());
        for f in &copied {
            eprintln!("  {f}");
        }
    }

    Ok(())
}

pub fn export(session_id: &str, json: bool) -> Result<()> {
    let (git, _repo_name, sess) = session::get_active_session(session_id)?;

    let patterns = git.sparse_checkout_list(&sess.session_dir)?;
    let copies = crate::copies::find_copies(&sess.session_dir)?;

    if json {
        let tracked: Vec<&String> = patterns.iter().filter(|p| p.as_str() != "!/*").collect();
        let value = serde_json::json!({
            "patterns": tracked,
            "copies": copies,
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        for p in &patterns {
            if p != "!/*" {
                println!("{p}");
            }
        }
        for c in &copies {
            println!("{c}");
        }
    }

    Ok(())
}

/// 패턴 경로에 절대 경로나 path traversal(`..`)이 포함되지 않았는지 검증
fn validate_pattern_path(path: &str) -> Result<()> {
    if path.starts_with('/') || path.contains("..") {
        bail!(
            "허용되지 않는 경로입니다 (절대 경로 또는 '..' 포함): {path}"
        );
    }
    Ok(())
}
