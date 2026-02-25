use std::fmt;

/// sparsehive 전용 에러 타입. 각 variant는 명세된 종료 코드에 대응한다.
#[derive(Debug)]
pub enum SparsehiveError {
    /// 종료 코드 2: git 미설치 / 버전 부족
    GitNotInstalled(String),
    /// 종료 코드 3: git 저장소가 아닌 경로
    NotAGitRepo(String),
    /// 종료 코드 4: 세션을 찾을 수 없음
    SessionNotFound(String),
    /// 종료 코드 5: 미반영 변경사항으로 인한 중단
    UncommittedChanges(String),
    /// 종료 코드 6: merge 충돌
    MergeConflict(String),
    /// 종료 코드 1: 일반 에러
    General(String),
}

impl SparsehiveError {
    /// 명세에 따른 종료 코드를 반환한다.
    pub fn exit_code(&self) -> i32 {
        match self {
            SparsehiveError::GitNotInstalled(_) => 2,
            SparsehiveError::NotAGitRepo(_) => 3,
            SparsehiveError::SessionNotFound(_) => 4,
            SparsehiveError::UncommittedChanges(_) => 5,
            SparsehiveError::MergeConflict(_) => 6,
            SparsehiveError::General(_) => 1,
        }
    }
}

impl fmt::Display for SparsehiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SparsehiveError::GitNotInstalled(msg) => write!(f, "{msg}"),
            SparsehiveError::NotAGitRepo(msg) => write!(f, "{msg}"),
            SparsehiveError::SessionNotFound(msg) => write!(f, "{msg}"),
            SparsehiveError::UncommittedChanges(msg) => write!(f, "{msg}"),
            SparsehiveError::MergeConflict(msg) => write!(f, "{msg}"),
            SparsehiveError::General(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SparsehiveError {}

impl From<anyhow::Error> for SparsehiveError {
    fn from(e: anyhow::Error) -> Self {
        // anyhow 체인에서 owned SparsehiveError를 꺼내고, 없으면 General로 감싼다.
        match e.downcast::<SparsehiveError>() {
            Ok(spe) => spe,
            Err(e) => SparsehiveError::General(e.to_string()),
        }
    }
}
