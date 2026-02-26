use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "sparsehive", about = "AI agent session manager with git worktree + sparse-checkout")]
pub struct Cli {
    /// JSON 형식 출력
    #[arg(long, global = true)]
    json: bool,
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
        /// 생성 후 바로 추가할 파일 경로
        #[arg(long = "files", value_delimiter = ',')]
        files: Option<Vec<String>>,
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
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        #[arg(long)]
        session_id: Option<String>,
        /// 추가할 경로/패턴
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// CLI로 파일 제거
    Remove {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        #[arg(long)]
        session_id: Option<String>,
        /// 제거할 경로/패턴
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// 파일 목록으로 일괄 적용 (전체 교체)
    Import {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 경로 목록 파일 ("-"이면 stdin에서 읽기)
        #[arg(long)]
        file: String,
    },
    /// 현재 세션의 파일 목록 내보내기
    Export {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
    },
    /// 세션 정보 조회
    Info {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
    },
    /// 세션 상태 요약
    Status {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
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
        /// 확인 프롬프트 없이 바로 실행
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// 원본→세션 변경사항 반영
    Update {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
        /// 반영 전략
        #[arg(long, default_value = "merge")]
        strategy: UpdateStrategy,
        /// 확인 프롬프트 없이 바로 실행
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// 세션과 base branch 간 변경사항 조회
    Diff {
        /// 세션 ID (미지정 시 현재 세션 디렉터리에서 자동 인식)
        session_id: Option<String>,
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
            Command::Create { name, base, files } => {
                crate::session::create(name.as_deref(), base.as_deref(), files.as_deref(), self.json)
            }
            Command::List => crate::session::list(self.json),
            Command::Close { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::close(&id, self.json)
            }
            Command::Reopen { session_id } => crate::session::reopen(session_id, self.json),
            Command::Destroy { session_id, force } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::destroy(&id, *force, self.json)
            }
            Command::Select { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::tui::select(&id)
            }
            Command::Add { session_id, paths } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sparse::add(&id, paths, self.json)
            }
            Command::Remove { session_id, paths } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sparse::remove(&id, paths, self.json)
            }
            Command::Import { session_id, file } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sparse::import(&id, file, self.json)
            }
            Command::Export { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sparse::export(&id, self.json)
            }
            Command::Info { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::info(&id, self.json)
            }
            Command::Status { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::status(&id, self.json)
            }
            Command::Open { session_id } => crate::session::open(session_id),
            Command::Sync {
                session_id,
                strategy,
                yes,
            } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sync_cmd::sync(&id, strategy, *yes, self.json)
            }
            Command::Update {
                session_id,
                strategy,
                yes,
            } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::sync_cmd::update(&id, strategy, *yes, self.json)
            }
            Command::Diff { session_id } => {
                let id = resolve_session_id(session_id.as_deref())?;
                crate::session::diff(&id, self.json)
            }
        }
    }
}
