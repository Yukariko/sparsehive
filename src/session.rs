use anyhow::{bail, Context, Result};
use chrono::Utc;

use crate::error::SparsehiveError;
use crate::git::Git;
use crate::metadata::{
    self, RepoMetadata, SessionMeta, SessionStatus,
};

pub fn create(name: Option<&str>, base: Option<&str>) -> Result<()> {
    Git::check_git_version()?;
    let git = Git::from_current_dir()?;
    let repo_path = git.repo_path().to_path_buf();

    let repo_name = metadata::register_repo(&repo_path)?;
    let mut meta = metadata::load_metadata(&repo_name)?;

    let commit_hash = git.head_commit_short()?;
    let uuid_short = &uuid::Uuid::new_v4().to_string()[..8];

    let session_id = match name {
        Some(n) => n.to_string(),
        None => format!("{commit_hash}-{uuid_short}"),
    };

    if session_id.is_empty()
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
        || session_id.starts_with('.')
    {
        bail!("유효하지 않은 세션 ID입니다 (경로 구분자, '..', '.'으로 시작하는 이름은 사용 불가): {session_id}");
    }

    // 중복 확인
    if metadata::find_session(&meta, &session_id).is_some() {
        bail!("이미 존재하는 세션 ID입니다: {session_id}");
    }

    let base_branch = match base {
        Some(b) => {
            let b = b.to_string();
            if b.starts_with('-') {
                bail!("브랜치 이름이 '-'로 시작할 수 없습니다: {b}");
            }
            b
        }
        None => git.head_branch()?,
    };

    let session_dir = metadata::repo_metadata_dir(&repo_name)?.join(&session_id);
    let branch_name = format!("sparsehive/{session_id}");

    // worktree 생성
    std::fs::create_dir_all(session_dir.parent().context("유효하지 않은 경로")?)?;
    git.worktree_add(&session_dir, &branch_name)?;

    // sparse-checkout 초기화 (non-cone, 빈 상태)
    git.sparse_checkout_init_no_cone(&session_dir)?;
    git.sparse_checkout_set(&session_dir, &["!/*".to_string()])?;

    // .sparsehive-copies 매니페스트를 worktree의 info/exclude에 등록
    // worktree에서는 .git이 파일이므로 git rev-parse --git-dir로 실제 경로를 찾는다
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(&session_dir)
        .output()
    {
        if output.status.success() {
            let git_dir_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let git_dir = std::path::PathBuf::from(&git_dir_str);
            let git_dir = if git_dir.is_absolute() {
                git_dir
            } else {
                session_dir.join(git_dir)
            };
            let exclude_path = git_dir.join("info").join("exclude");
            if let Some(parent) = exclude_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut exclude_content = std::fs::read_to_string(&exclude_path).unwrap_or_default();
            if !exclude_content.contains(".sparsehive-copies") {
                if !exclude_content.ends_with('\n') && !exclude_content.is_empty() {
                    exclude_content.push('\n');
                }
                exclude_content.push_str(".sparsehive-copies\n");
                let _ = std::fs::write(&exclude_path, exclude_content);
            }
        }
    }

    // 메타데이터 저장
    let session = SessionMeta {
        session_id: session_id.clone(),
        branch: branch_name,
        session_dir: session_dir.clone(),
        created_at: Utc::now(),
        status: SessionStatus::Active,
        base_branch,
        repo_path: repo_path.clone(),
    };
    meta.sessions.push(session);
    metadata::save_metadata(&repo_name, &meta)?;

    println!("세션 생성 완료: {session_id}");
    println!("세션 디렉터리: {}", session_dir.display());
    Ok(())
}

pub fn list() -> Result<()> {
    Git::check_git_version()?;
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let meta = metadata::load_metadata(&repo_name)?;

    if meta.sessions.is_empty() {
        println!("등록된 세션이 없습니다.");
        return Ok(());
    }

    println!(
        "{:<20} {:<12} {:<30} {:<20} {:<8} 디렉터리",
        "세션 ID", "상태", "브랜치", "생성 시각", "파일 수"
    );
    println!("{}", "-".repeat(110));

    for s in &meta.sessions {
        let status = match s.status {
            SessionStatus::Active => "active",
            SessionStatus::Closed => "closed",
        };
        let created = s.created_at.format("%Y-%m-%d %H:%M");
        let file_count = match git.sparse_checkout_list(&s.session_dir) {
            Ok(patterns) => {
                let count = patterns.iter().filter(|p| p.as_str() != "!/*").count();
                count.to_string()
            }
            Err(_) => "-".to_string(),
        };
        println!(
            "{:<20} {:<12} {:<30} {:<20} {:<8} {}",
            s.session_id,
            status,
            s.branch,
            created,
            file_count,
            s.session_dir.display()
        );
    }
    Ok(())
}

pub fn close(session_id: &str) -> Result<()> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let mut meta = metadata::load_metadata(&repo_name)?;

    let session = metadata::find_session_mut(&mut meta, session_id);
    match session {
        None => return Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => {
            if s.status == SessionStatus::Closed {
                bail!("이미 닫힌 세션입니다: {session_id}");
            }
            s.status = SessionStatus::Closed;
        }
    }

    metadata::save_metadata(&repo_name, &meta)?;
    println!("세션 닫기 완료: {session_id}");
    Ok(())
}

pub fn reopen(session_id: &str) -> Result<()> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let mut meta = metadata::load_metadata(&repo_name)?;

    let session = metadata::find_session_mut(&mut meta, session_id);
    match session {
        None => return Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => {
            if s.status == SessionStatus::Active {
                bail!("이미 활성 상태인 세션입니다: {session_id}");
            }
            s.status = SessionStatus::Active;
        }
    }

    metadata::save_metadata(&repo_name, &meta)?;
    println!("세션 재개 완료: {session_id}");
    Ok(())
}

pub fn destroy(session_id: &str, force: bool) -> Result<()> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let mut meta = metadata::load_metadata(&repo_name)?;

    let session = metadata::find_session(&meta, session_id);
    let session = match session {
        None => return Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => s.clone(),
    };

    // 미반영 변경사항 확인
    if !force {
        if git.has_uncommitted_changes(&session.session_dir)? {
            return Err(SparsehiveError::UncommittedChanges(
                "세션에 uncommitted 변경사항이 있습니다.\n\
                 강제 삭제하려면 --force 플래그를 사용하세요.".to_string()
            ).into());
        }
        if git.has_unsynced_commits(&session.base_branch, &session.branch)? {
            return Err(SparsehiveError::UncommittedChanges(
                "세션에 원본 브랜치에 반영되지 않은 커밋이 있습니다.\n\
                 먼저 `sparsehive sync`로 반영하거나 --force 플래그로 강제 삭제하세요.".to_string()
            ).into());
        }
    }

    // worktree 제거
    git.worktree_remove(&session.session_dir, force)?;

    // 브랜치 삭제
    if let Err(e) = git.branch_delete(&session.branch, force) {
        eprintln!("브랜치 삭제 경고: {e}");
    }

    // 메타데이터에서 제거
    meta.sessions.retain(|s| s.session_id != session_id);
    metadata::save_metadata(&repo_name, &meta)?;

    println!("세션 삭제 완료: {session_id}");
    Ok(())
}

pub fn info(session_id: &str, json: bool) -> Result<()> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let meta = metadata::load_metadata(&repo_name)?;

    let session = metadata::find_session(&meta, session_id);
    let session = match session {
        None => return Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => s,
    };

    if json {
        let patterns = git.sparse_checkout_list(&session.session_dir).unwrap_or_default();
        let files = git.ls_checked_out(&session.session_dir).unwrap_or_default();
        let copies = crate::copies::find_copies(&session.session_dir).unwrap_or_default();
        let diff = git.diff_stat(&session.session_dir).unwrap_or_default();
        let mut value = serde_json::to_value(session)?;
        if let serde_json::Value::Object(ref mut map) = value {
            map.insert("patterns".to_string(), serde_json::json!(patterns));
            map.insert("files".to_string(), serde_json::json!(files));
            map.insert("copies".to_string(), serde_json::json!(copies));
            map.insert("diff_stat".to_string(), serde_json::json!(diff.trim()));
        }
        println!("{}", serde_json::to_string_pretty(&value)?);
        return Ok(());
    }

    println!("세션 ID:       {}", session.session_id);
    println!("브랜치:        {}", session.branch);
    println!("상태:          {:?}", session.status);
    println!("Base branch:   {}", session.base_branch);
    println!("생성 시각:     {}", session.created_at.format("%Y-%m-%d %H:%M:%S"));
    println!("디렉터리:      {}", session.session_dir.display());

    // 노출된 파일 목록
    match git.sparse_checkout_list(&session.session_dir) {
        Ok(patterns) => {
            println!("\n노출 패턴:");
            for p in &patterns {
                println!("  {p}");
            }
        }
        Err(_) => println!("\n노출 패턴: (조회 실패)"),
    }

    // 개별 파일 목록 (item 8)
    match git.ls_checked_out(&session.session_dir) {
        Ok(files) if !files.is_empty() => {
            println!("\n노출 파일 ({} 개):", files.len());
            for f in &files {
                println!("  {f}");
            }
        }
        _ => {}
    }

    // 복사된 파일 목록
    match crate::copies::find_copies(&session.session_dir) {
        Ok(copies) if !copies.is_empty() => {
            println!("\n복사된 파일 ({} 개):", copies.len());
            for c in &copies {
                println!("  {c}");
            }
        }
        _ => {}
    }

    // 변경된 파일
    match git.diff_stat(&session.session_dir) {
        Ok(diff) if !diff.trim().is_empty() => {
            println!("\n변경사항:");
            println!("{diff}");
        }
        _ => println!("\n변경사항: 없음"),
    }

    Ok(())
}

pub fn open(session_id: &str) -> Result<()> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let meta = metadata::load_metadata(&repo_name)?;

    let session = metadata::find_session(&meta, session_id);
    let session = match session {
        None => return Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => s,
    };

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());

    println!("세션 디렉터리에서 셸을 실행합니다: {}", session.session_dir.display());
    let status = std::process::Command::new(&shell)
        .current_dir(&session.session_dir)
        .status()?;

    if !status.success() {
        bail!("셸이 비정상 종료되었습니다.");
    }
    Ok(())
}

fn require_active(meta: &RepoMetadata, session_id: &str) -> Result<SessionMeta> {
    let session = metadata::find_session(meta, session_id);
    match session {
        None => Err(SparsehiveError::SessionNotFound(
            format!("세션을 찾을 수 없습니다: {session_id}")
        ).into()),
        Some(s) => {
            if s.status == SessionStatus::Closed {
                bail!("닫힌 세션입니다. 먼저 `sparsehive reopen {session_id}`로 재개하세요.");
            }
            Ok(s.clone())
        }
    }
}

pub fn get_active_session(session_id: &str) -> Result<(Git, String, SessionMeta)> {
    let git = Git::from_current_dir()?;
    let repo_name = metadata::resolve_repo_name(git.repo_path())?;
    let meta = metadata::load_metadata(&repo_name)?;
    let session = require_active(&meta, session_id)?;
    Ok((git, repo_name, session))
}

/// 현재 디렉터리가 sparsehive 세션 워크트리인 경우 세션 ID를 자동 감지한다.
pub fn detect_session_from_cwd() -> Result<String> {
    let cwd = std::env::current_dir()?;
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(&cwd)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let branch = String::from_utf8(out.stdout)?.trim().to_string();
            if let Some(id) = branch.strip_prefix("sparsehive/") {
                return Ok(id.to_string());
            }
            if branch == "HEAD" {
                anyhow::bail!(
                    "현재 detached HEAD 상태입니다. 세션 ID를 직접 지정하세요.\n\
                     사용법: sparsehive <command> <session-id>"
                );
            }
        }
        _ => {}
    }

    anyhow::bail!(
        "세션 ID를 지정하거나 세션 디렉터리에서 실행하세요.\n\
         사용법: sparsehive <command> [session-id]"
    )
}
