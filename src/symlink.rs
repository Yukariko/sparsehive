use anyhow::{bail, Context, Result};
use std::path::Path;

/// 상대 경로가 안전한지 검증한다 (path traversal 방지).
fn validate_rel_path(rel_path: &str) -> Result<()> {
    let path = std::path::Path::new(rel_path);
    for component in path.components() {
        if let std::path::Component::ParentDir = component {
            bail!("허용되지 않는 경로입니다 ('..' 포함): {rel_path}");
        }
    }
    if path.is_absolute() {
        bail!("절대 경로는 허용되지 않습니다: {rel_path}");
    }
    Ok(())
}

/// 선택된 untracked/ignored 파일에 대한 symlink를 세션 디렉터리에 생성한다.
pub fn create_symlinks(
    repo_path: &Path,
    session_dir: &Path,
    paths: &[String],
) -> Result<()> {
    for rel_path in paths {
        // path traversal 방지
        validate_rel_path(rel_path)?;

        let source = repo_path.join(rel_path);
        let target = session_dir.join(rel_path);

        if !source.exists() {
            eprintln!("경고: 원본 파일이 존재하지 않습니다, 건너뜀: {}", source.display());
            continue;
        }

        // target에 이미 파일이나 symlink가 존재하면 건너뜀
        if target.exists() || target.symlink_metadata().is_ok() {
            continue;
        }

        // 중간 디렉터리 생성
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("디렉터리 생성 실패: {}", parent.display()))?;
        }

        #[cfg(unix)]
        std::os::unix::fs::symlink(&source, &target)
            .with_context(|| format!(
                "symlink 생성 실패: {} -> {}",
                target.display(),
                source.display()
            ))?;

        #[cfg(not(unix))]
        {
            bail!("symlink 생성은 Unix 환경에서만 지원됩니다.");
        }
    }

    Ok(())
}

/// 세션 디렉터리에서 keep_paths에 포함되지 않은 symlink를 제거한다.
pub fn remove_stale_symlinks(
    session_dir: &Path,
    keep_paths: &[String],
) -> Result<()> {
    let existing = find_symlinks(session_dir)?;
    let keep_set: std::collections::HashSet<&str> =
        keep_paths.iter().map(|s| s.as_str()).collect();

    for rel_path in &existing {
        if !keep_set.contains(rel_path.as_str()) {
            let target = session_dir.join(rel_path);
            // 삭제 전 symlink 여부 재확인 (TOCTOU 방어)
            if target.symlink_metadata().map_or(false, |m| m.file_type().is_symlink()) {
                std::fs::remove_file(&target)
                    .with_context(|| format!("symlink 삭제 실패: {}", target.display()))?;

                cleanup_empty_parents(&target, session_dir);
            }
        }
    }

    Ok(())
}

/// 세션 디렉터리에서 모든 symlink의 상대 경로를 반환한다.
pub fn find_symlinks(session_dir: &Path) -> Result<Vec<String>> {
    let mut result = Vec::new();
    if !session_dir.exists() {
        return Ok(result);
    }
    walk_symlinks(session_dir, session_dir, &mut result)?;
    Ok(result)
}

/// 빈 부모 디렉터리를 session_dir까지 거슬러 올라가며 삭제한다.
pub fn cleanup_empty_parents(path: &Path, stop_at: &Path) {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == stop_at {
            break;
        }
        match std::fs::read_dir(dir) {
            Ok(mut entries) => {
                if entries.next().is_none() {
                    let _ = std::fs::remove_dir(dir);
                } else {
                    break;
                }
            }
            Err(_) => break,
        }
        current = dir.parent();
    }
}

fn walk_symlinks(
    base: &Path,
    current: &Path,
    result: &mut Vec<String>,
) -> Result<()> {
    let entries = match std::fs::read_dir(current) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("경고: 디렉터리 읽기 실패 {}: {e}", current.display());
            return Ok(());
        }
    };

    for entry in entries {
        let entry = entry?;
        let path = entry.path();

        if path.file_name().is_some_and(|n| n == ".git") {
            continue;
        }

        let metadata = match path.symlink_metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };

        if metadata.file_type().is_symlink() {
            if let Ok(rel) = path.strip_prefix(base) {
                result.push(rel.to_string_lossy().to_string());
            }
        } else if metadata.is_dir() {
            walk_symlinks(base, &path, result)?;
        }
    }

    Ok(())
}
