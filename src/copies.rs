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

/// 복사 대상 목록 매니페스트 파일 경로.
fn copies_manifest_path(session_dir: &Path) -> std::path::PathBuf {
    session_dir.join(".sparsehive-copies")
}

/// 매니페스트에서 복사된 파일 목록을 읽는다.
pub fn load_copies_manifest(session_dir: &Path) -> Result<Vec<String>> {
    let path = copies_manifest_path(session_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = std::fs::read_to_string(&path)
        .with_context(|| format!("복사 매니페스트 읽기 실패: {}", path.display()))?;
    Ok(content
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect())
}

/// 매니페스트에 복사된 파일 목록을 저장한다.
pub fn save_copies_manifest(session_dir: &Path, paths: &[String]) -> Result<()> {
    let path = copies_manifest_path(session_dir);
    if paths.is_empty() {
        if path.exists() {
            std::fs::remove_file(&path)
                .with_context(|| format!("복사 매니페스트 삭제 실패: {}", path.display()))?;
        }
        return Ok(());
    }
    let content = paths.join("\n") + "\n";
    std::fs::write(&path, content)
        .with_context(|| format!("복사 매니페스트 쓰기 실패: {}", path.display()))?;
    Ok(())
}

/// 선택된 untracked/ignored 파일을 세션 디렉터리에 복사한다.
pub fn create_copies(
    repo_path: &Path,
    session_dir: &Path,
    paths: &[String],
) -> Result<()> {
    for rel_path in paths {
        validate_rel_path(rel_path)?;

        let source = repo_path.join(rel_path);
        let target = session_dir.join(rel_path);

        if !source.exists() {
            eprintln!(
                "경고: 원본 파일이 존재하지 않습니다, 건너뜀: {}",
                source.display()
            );
            continue;
        }

        if target.exists() {
            continue;
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("디렉터리 생성 실패: {}", parent.display()))?;
        }

        std::fs::copy(&source, &target).with_context(|| {
            format!(
                "파일 복사 실패: {} -> {}",
                source.display(),
                target.display()
            )
        })?;
    }

    // 매니페스트 업데이트: 새 경로 추가
    let mut manifest = load_copies_manifest(session_dir)?;
    for p in paths {
        if !manifest.iter().any(|m| m == p) {
            manifest.push(p.clone());
        }
    }
    save_copies_manifest(session_dir, &manifest)?;

    Ok(())
}

/// 세션 디렉터리에서 keep_paths에 포함되지 않은 복사 파일을 제거한다.
pub fn remove_stale_copies(session_dir: &Path, keep_paths: &[String]) -> Result<()> {
    let existing = load_copies_manifest(session_dir)?;
    let keep_set: std::collections::HashSet<&str> =
        keep_paths.iter().map(|s| s.as_str()).collect();

    for rel_path in &existing {
        if !keep_set.contains(rel_path.as_str()) {
            let target = session_dir.join(rel_path);
            if target.exists() {
                std::fs::remove_file(&target)
                    .with_context(|| format!("복사 파일 삭제 실패: {}", target.display()))?;
                cleanup_empty_parents(&target, session_dir);
            }
        }
    }

    // 매니페스트를 실제 존재하는 keep 파일만으로 갱신
    let new_manifest: Vec<String> = keep_paths
        .iter()
        .filter(|p| session_dir.join(p).exists())
        .cloned()
        .collect();
    save_copies_manifest(session_dir, &new_manifest)?;

    Ok(())
}

/// 세션 디렉터리에서 복사된 모든 파일의 상대 경로를 반환한다.
pub fn find_copies(session_dir: &Path) -> Result<Vec<String>> {
    load_copies_manifest(session_dir)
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
