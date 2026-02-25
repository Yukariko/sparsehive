use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "sparsehive", about = "AI agent session manager with git worktree + sparse-checkout")]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 세션 생성
    Create {
        /// 세션 이름 (미지정 시 자동 생성)
        #[arg(long)]
        name: Option<String>,
        /// base branch (미지정 시 HEAD)
        #[arg(long)]
        base: Option<String>,
    },
    /// 세션 목록 조회
    List,
    /// 세션 닫기 (비활성화)
    Close {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
    },
    /// 닫힌 세션 재개
    Reopen {
        /// 세션 ID
        session_id: String,
    },
    /// 세션 삭제
    Destroy {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 미반영 변경사항이 있어도 강제 삭제
        #[arg(long)]
        force: bool,
    },
    /// TUI로 파일 선택
    Select {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
    },
    /// CLI로 파일 추가
    Add {
        /// 세션 ID
        session_id: String,
        /// 추가할 경로/패턴
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// CLI로 파일 제거
    Remove {
        /// 세션 ID
        session_id: String,
        /// 제거할 경로/패턴
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// 파일 목록으로 일괄 적용
    Apply {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 경로 목록 파일
        #[arg(long)]
        file: String,
    },
    /// 세션 정보 조회
    Info {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// JSON 형식 출력
        #[arg(long)]
        json: bool,
    },
    /// 세션 디렉터리에서 셸 열기
    Open {
        /// 세션 ID
        session_id: String,
    },
    /// 세션→원본 변경사항 반영
    Sync {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 반영 전략
        #[arg(long, default_value = "merge")]
        strategy: SyncStrategy,
    },
    /// 원본→세션 변경사항 반영
    Update {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 반영 전략
        #[arg(long, default_value = "merge")]
        strategy: UpdateStrategy,
    },
}

#[derive(Clone, clap::ValueEnum)]
pub enum SyncStrategy {
    Merge,
    CherryPick,
    Patch,
}

#[derive(Clone, clap::ValueEnum)]
pub enum UpdateStrategy {
    Merge,
    Rebase,
}

fn resolve_session_id(session_id: Option<&str>) -> Result<String> {
    if let Some(id) = session_id {
        return Ok(id.to_string());
    }
    crate::session::detect_session_from_cwd()
}

impl Cli {
    pub fn parse_args() -> Self {
        <Self as Parser>::parse()
    }

    pub fn run(&self) -> Result<()> {
        match &self.command {
            Command::Create { name, base } => {
                crate::session::create(name.as_deref(), base.as_deref())
            }
            Command::List => crate::session::list(),
            Command::Close { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::close(&id)
            }
            Command::Reopen { session_id } => crate::session::reopen(session_id),
            Command::Destroy { session_id, force } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::destroy(&id, *force)
            }
            Command::Select { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::tui::select(&id)
            }
            Command::Add { session_id, paths } => {
                crate::sparse::add(session_id, paths)
            }
            Command::Remove { session_id, paths } => {
                crate::sparse::remove(session_id, paths)
            }
            Command::Apply { session_id, file } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sparse::apply(&id, file)
            }
            Command::Info { session_id, json } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::info(&id, *json)
            }
            Command::Open { session_id } => crate::session::open(session_id),
            Command::Sync {
                session_id,
                strategy,
            } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sync_cmd::sync(&id, strategy)
            }
            Command::Update {
                session_id,
                strategy,
            } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sync_cmd::update(&id, strategy)
            }
        }
    }
}
