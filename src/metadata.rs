use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Active,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub session_id: String,
    pub branch: String,
    pub session_dir: PathBuf,
    pub created_at: DateTime<Utc>,
    pub status: SessionStatus,
    pub base_branch: String,
    pub repo_path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RepoMetadata {
    pub sessions: Vec<SessionMeta>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    /// 원본 저장소 절대경로 → repo-name 매핑
    pub repos: HashMap<String, String>,
}

fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let dir = path.parent().context("유효하지 않은 파일 경로")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .context("임시 파일 생성 실패")?;
    tmp.write_all(content.as_bytes())
        .context("임시 파일 쓰기 실패")?;
    tmp.flush()?;
    tmp.persist(path)
        .context("파일 원자적 교체 실패")?;
    Ok(())
}

fn data_dir() -> Result<PathBuf> {
    let base = if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        PathBuf::from(xdg)
    } else if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(".local/share")
    } else {
        dirs::home_dir()
            .context("홈 디렉터리를 찾을 수 없습니다.")?
            .join(".local/share")
    };
    Ok(base.join("sparsehive"))
}

fn registry_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("registry.json"))
}

pub fn load_registry() -> Result<Registry> {
    let path = registry_path()?;
    if !path.exists() {
        return Ok(Registry::default());
    }
    let content = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&content)?)
}

pub fn save_registry(registry: &Registry) -> Result<()> {
    let path = registry_path()?;
    let content = serde_json::to_string_pretty(registry)?;
    atomic_write(&path, &content)?;
    Ok(())
}

pub fn resolve_repo_name(repo_path: &Path) -> Result<String> {
    let registry = load_registry()?;
    let key = repo_path.to_str()
        .context("저장소 경로가 유효한 UTF-8이 아닙니다")?
        .to_string();
    match registry.repos.get(&key) {
        Some(name) => Ok(name.clone()),
        None => bail!(
            "저장소가 등록되어 있지 않습니다: {}\n`sparsehive create`로 세션을 생성하면 자동 등록됩니다.",
            key
        ),
    }
}

pub fn register_repo(repo_path: &Path) -> Result<String> {
    let mut registry = load_registry()?;
    let key = repo_path.to_str()
        .context("저장소 경로가 유효한 UTF-8이 아닙니다")?
        .to_string();

    if let Some(name) = registry.repos.get(&key) {
        return Ok(name.clone());
    }

    let basename = repo_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());

    // 중복 시 접미사 추가
    let existing_names: Vec<&String> = registry.repos.values().collect();
    let name = if existing_names.contains(&&basename) {
        let mut i = 2;
        loop {
            if i > 10000 {
                bail!("저장소 이름 생성 실패: 동일 이름의 저장소가 너무 많습니다");
            }
            let candidate = format!("{basename}-{i}");
            if !existing_names.contains(&&candidate) {
                break candidate;
            }
            i += 1;
        }
    } else {
        basename
    };

    registry.repos.insert(key, name.clone());
    save_registry(&registry)?;
    Ok(name)
}

pub fn repo_metadata_dir(repo_name: &str) -> Result<PathBuf> {
    if repo_name.contains('/') || repo_name.contains('\\') || repo_name.contains("..") {
        bail!("유효하지 않은 저장소 이름: {repo_name}");
    }
    Ok(data_dir()?.join(repo_name))
}

fn metadata_path(repo_name: &str) -> Result<PathBuf> {
    Ok(repo_metadata_dir(repo_name)?.join("metadata.json"))
}

pub fn load_metadata(repo_name: &str) -> Result<RepoMetadata> {
    let path = metadata_path(repo_name)?;
    if !path.exists() {
        return Ok(RepoMetadata::default());
    }
    let content = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&content)?)
}

pub fn save_metadata(repo_name: &str, metadata: &RepoMetadata) -> Result<()> {
    let path = metadata_path(repo_name)?;
    let content = serde_json::to_string_pretty(metadata)?;
    atomic_write(&path, &content)?;
    Ok(())
}

pub fn find_session<'a>(metadata: &'a RepoMetadata, session_id: &str) -> Option<&'a SessionMeta> {
    metadata
        .sessions
        .iter()
        .find(|s| s.session_id == session_id)
}

pub fn find_session_mut<'a>(
    metadata: &'a mut RepoMetadata,
    session_id: &str,
) -> Option<&'a mut SessionMeta> {
    metadata
        .sessions
        .iter_mut()
        .find(|s| s.session_id == session_id)
}
