# Sparse Hive — 구현 명세서

## 개요

AI agent 세션별로 원본 작업 공간(git 저장소)에서 목적에 필요한 파일만 선택적으로 노출하는 CLI 도구.
`git worktree` + `git sparse-checkout`을 활용하여 격리된 작업 환경을 제공한다.

---

## 핵심 개념

| 용어 | 설명 |
|------|------|
| **원본 저장소** | 사용자의 실제 git 작업 공간 (메인 worktree) |
| **세션** | AI agent 하나가 작업하는 단위. 고유한 worktree 브랜치와 디렉터리를 가진다 |
| **세션 디렉터리** | `git worktree add`로 생성된 격리된 작업 디렉터리 |
| **노출 목록** | sparse-checkout에 적용할 파일/디렉터리 패턴 목록 |

> 설계 결정 과정과 선택지는 [DECISIONS.md](./DECISIONS.md) 참조.

---

## 기능 요구사항

### 1. 세션 생명주기 관리

#### 1.1 세션 생성 (`sparsehive create`)

- 원본 저장소 경로를 기준으로 `git worktree add`를 실행하여 새 브랜치와 세션 디렉터리를 생성한다.
- `repo-name`은 레지스트리(`~/.local/share/sparsehive/registry.json`)로 관리한다. 원본 저장소의 절대경로를 키로, 사용자 친화적 이름(디렉터리 basename, 중복 시 자동 접미사)을 값으로 저장한다. 최초 `create` 시 자동 등록되며, 저장소 경로가 변경되면 레지스트리를 수동 업데이트할 수 있다.
- 세션 디렉터리 위치: `~/.local/share/sparsehive/<repo-name>/<session-id>/`.
- 세션 ID: 사용자가 `--name`으로 지정하거나, 미지정 시 자동 생성. 형식: `<base커밋해시앞8자>-<uuid앞8자>` (예: `a1b2c3d4-e5f6a7b8`).
- 브랜치 이름 규칙: `sparsehive/<session-id>`.
- base branch: `--base` 옵션으로 지정하거나, 미지정 시 HEAD (현재 체크아웃된 브랜치).
- 생성 직후 non-cone mode로 sparse-checkout을 활성화한다 (`git sparse-checkout init --no-cone`).
- 초기 상태에서는 아무 파일도 노출하지 않는다(빈 상태).

**빈 상태 구현**: non-cone mode에서 제외 패턴을 사용한다 (`git sparse-checkout set --no-cone '!/*'`).

**세션 메타데이터 저장**:
- 생성 시 메타데이터를 기록한다: 세션 ID, 브랜치, 경로, 생성 시각, 상태, base branch, 원본 저장소 경로.
- 저장 위치: `~/.local/share/sparsehive/<repo-name>/metadata.json`.
- 형식: JSON.
- 원본 저장소에는 어떤 파일도 생성하지 않는다.

#### 1.2 세션 목록 조회 (`sparsehive list`)

- 현재 원본 저장소에 연결된 모든 세션을 표시한다.
- 표시 정보: 세션 ID, 브랜치 이름, 세션 디렉터리 경로, 생성 시각, 노출된 파일 수, 상태.
- 상태: 활성(active) / 닫힘(closed). 삭제된 세션은 목록에 표시하지 않는다.
- `git worktree list`의 정보와 저장된 메타데이터를 결합하여 출력한다.

#### 1.3 세션 닫기 (`sparsehive close <session-id>`)

- 세션 상태를 활성→닫힘으로 전환한다.
- worktree와 브랜치는 유지되며, 메타데이터의 상태만 변경한다.
- 닫힌 세션에 대해 `add/remove/apply/sync/update` 명령을 실행하면 에러를 출력한다.

#### 1.4 세션 재개 (`sparsehive reopen <session-id>`)

- 닫힌 세션을 다시 활성 상태로 전환한다.
- 메타데이터의 상태만 변경한다.

#### 1.5 세션 삭제 (`sparsehive destroy <session-id>`)

- `git worktree remove`로 세션 디렉터리를 제거하고, 연결된 브랜치(`sparsehive/<session-id>`)를 삭제한다.
- 미반영된 변경사항(uncommitted 또는 원본에 sync되지 않은 커밋)이 있으면 경고를 출력하고 `--force` 플래그 없이는 삭제를 중단한다.
- 메타데이터에서도 해당 세션 정보를 제거한다.

---

### 2. 파일 노출 선택

> non-cone mode를 사용하므로 디렉터리, 개별 파일, glob 패턴, 제외 패턴을 모두 지원한다.

#### 2.1 TUI 모드 (`sparsehive select <session-id>`)

- 원본 저장소의 전체 파일 트리를 트리 뷰로 보여준다.
- 사용자가 방향키/스페이스바로 파일 또는 디렉터리를 토글하여 선택한다.
- 디렉터리 선택 시 하위 전체가 포함된다.
- 검색/필터 기능을 제공한다(파일명 검색, glob 패턴 필터).
- 선택 완료 시 `git sparse-checkout set`에 선택된 경로들을 적용한다.
- 이미 선택된 항목은 체크 상태로 표시하여 현재 노출 상태를 확인할 수 있다.

#### 2.2 CLI 모드 (`sparsehive add/remove`)

- `sparsehive add <session-id> <path>...` — 노출 목록에 경로를 추가한다.
- `sparsehive remove <session-id> <path>...` — 노출 목록에서 경로를 제거한다.
- non-cone mode이므로 디렉터리 경로, 개별 파일 경로, glob 패턴을 모두 직접 sparse-checkout에 전달 가능 (예: `src/auth/`, `src/utils/token.ts`, `src/**/*.ts`, `*.md`).

#### 2.3 파일 기반 선택 (`sparsehive apply <session-id> --file <list-file>`)

- 텍스트 파일에 한 줄에 하나씩 경로/패턴을 기술하여 일괄 적용한다.
- 파일 형식 예시:
  ```
  # 주석은 무시
  src/core/
  src/utils/helper.ts
  *.config.js
  !tests/              # !로 시작하면 제외
  ```

---

### 3. AI Agent 작업 환경

#### 3.1 세션 디렉터리 내 동작

- 세션 디렉터리 안에서 `ls`, `find`, `grep`, `fzf`, `tree` 등의 도구를 사용하면 노출된 파일만 결과에 나타난다.
- AI agent는 세션 디렉터리 내에서 자유롭게 파일을 읽기/수정/생성할 수 있다.
- 새로 생성한 파일은 sparse-checkout 패턴에 없더라도 working tree에 물리적으로 존재하므로 `git add`, `git commit` 등 정상 동작한다. 별도의 자동 패턴 추가는 하지 않는다.
- 단, `sparsehive add/remove/apply` 실행 시 sparse-checkout 패턴을 재적용하게 되는데, 이때 패턴에 포함되지 않는 기존 파일이 사라질 수 있다. 이를 방지하기 위해 패턴 재적용 전 untracked/modified 파일을 확인하고, 패턴에 포함되지 않는 파일이 있으면 실행을 거부하고 안내한다.

#### 3.2 세션 디렉터리 열기 (`sparsehive open <session-id>`)

- 세션 디렉터리(`~/.local/share/sparsehive/<repo-name>/<session-id>/`)에서 새 셸을 실행한다.
- 세션 디렉터리가 `~/.local/share/sparsehive/` 하위에 있어 경로가 길어지므로, 사용자가 직접 `cd`하지 않아도 되도록 제공하는 편의 명령이다.
- `$SHELL` 환경변수에 지정된 셸을 사용한다.

#### 3.3 세션 정보 제공 (`sparsehive info <session-id>`)

- 출력 정보:
  - 세션 디렉터리 절대 경로
  - 현재 노출된 파일/디렉터리 목록
  - 변경된 파일 목록 (git diff 요약)
  - 세션 브랜치 이름, base branch, 생성 시각
- AI agent가 세션 컨텍스트를 파악하는 데 활용할 수 있다.
- `--json` 플래그로 JSON 형식 출력을 지원하면 프로그래밍적 활용이 가능하다.

---

### 4. 변경사항 반영

#### 4.1 원본 저장소로 반영 (`sparsehive sync <session-id>`)

- 세션 브랜치의 변경사항을 원본 저장소의 현재 브랜치에 머지 또는 체리픽한다.
- 반영 전 diff를 보여주고 사용자 확인을 받는다.
- uncommitted 변경이나 untracked 파일이 있으면 sync를 거부하고, 먼저 커밋 또는 정리를 안내한다.
- 충돌 발생 시 충돌 내용을 출력하고 수동 해결을 안내한다.

#### 4.2 반영 전략 선택

- `--merge` — 세션 브랜치를 원본 브랜치에 머지한다(기본값).
- `--cherry-pick` — 세션 브랜치의 커밋을 개별적으로 체리픽한다.
- `--patch` — 변경사항을 패치 파일로 출력만 한다(직접 적용은 하지 않음).

#### 4.3 원본 변경사항을 세션에 반영 (`sparsehive update <session-id>`)

base branch가 업데이트된 경우, 그 변경사항을 세션 브랜치에 가져온다.

- `--merge` — base branch를 세션 브랜치에 머지한다(기본값).
- `--rebase` — 세션 브랜치의 커밋을 base branch 위에 rebase한다.
- sparse-checkout 설정은 worktree 단위(`<.git>/worktrees/<name>/info/sparse-checkout`)에 저장되므로, merge/rebase와 무관하게 유지된다.
- 충돌 발생 시 충돌 내용을 출력하고 수동 해결을 안내한다.
- uncommitted 변경이 있으면 실행을 거부하고 먼저 커밋 또는 스태시를 안내한다.

---

## 비기능 요구사항

### 기술 스택

- 언어: Rust
- TUI: ratatui
- CLI 파싱: clap
- git 조작: `git` CLI 직접 호출 (서브프로세스)

### 의존성

- git 2.25 이상 (sparse-checkout 지원 최소 버전, non-cone mode 사용)

### 제약사항

- 원본 저장소가 git으로 관리되고 있어야 한다.
- bare repository는 지원하지 않는다 (worktree 기반이므로 일반 저장소 필요).
- 세션 디렉터리 내에서 `git checkout` 등으로 브랜치를 직접 변경하는 것은 금지하지는 않으나 권장하지 않는다.

### 에러 처리

- git이 설치되어 있지 않거나 버전이 낮으면 명확한 에러 메시지를 출력한다.
- 원본 저장소가 아닌 경로에서 실행하면 가장 가까운 git root를 탐색하거나, 없으면 에러를 출력한다.
- 이미 삭제된 세션에 대한 명령은 적절한 에러 메시지를 반환한다.

### CLI 종료 코드

| 코드 | 의미 |
|------|------|
| 0 | 성공 |
| 1 | 일반 에러 |
| 2 | git 미설치 / 버전 부족 |
| 3 | git 저장소가 아닌 경로 |
| 4 | 세션을 찾을 수 없음 |
| 5 | 미반영 변경사항으로 인한 중단 |
| 6 | merge 충돌 |

### 프로젝트 구조

```
sparsehive/
├── Cargo.toml
├── src/
│   ├── main.rs        # CLI 진입점
│   ├── cli/           # 명령어 파싱 및 라우팅 (clap)
│   ├── session/       # 세션 생명주기 (create, list, close, reopen, destroy)
│   ├── sparse/        # sparse-checkout 조작 (non-cone mode)
│   ├── sync/          # 변경사항 반영 (merge, cherry-pick, patch, update)
│   ├── tui/           # TUI 파일 선택 인터페이스 (ratatui)
│   ├── git/           # git CLI 래퍼 (서브프로세스 호출)
│   └── metadata/      # 세션 메타데이터 관리 (JSON)
├── tests/
├── README.md
└── README_CLAUDE.md
```

---

## CLI 명령어 요약

```
sparsehive create [--name <name>] [--base <branch>]           # 세션 생성
sparsehive list                                                # 세션 목록 조회
sparsehive close <session-id>                                  # 세션 닫기 (비활성화)
sparsehive reopen <session-id>                                 # 닫힌 세션 재개
sparsehive destroy <session-id> [--force]                      # 세션 삭제
sparsehive select <session-id>                                 # TUI로 파일 선택
sparsehive add <session-id> <path>...                          # CLI로 파일 추가
sparsehive remove <session-id> <path>...                       # CLI로 파일 제거
sparsehive apply <session-id> --file <list-file>               # 파일 목록으로 일괄 적용
sparsehive info <session-id> [--json]                          # 세션 정보 조회
sparsehive open <session-id>                                   # 세션 디렉터리에서 셸 열기
sparsehive sync <session-id> [--merge|--cherry-pick|--patch]   # 세션→원본 변경사항 반영
sparsehive update <session-id> [--merge|--rebase]              # 원본→세션 변경사항 반영
```

---

## 사용 시나리오 예시

```bash
# 1. 원본 저장소에서 세션 생성
cd ~/my-project
sparsehive create --name "fix-auth-bug"

# 2. TUI로 필요한 파일 선택
sparsehive select fix-auth-bug

# 3. 또는 CLI로 직접 파일 추가
sparsehive add fix-auth-bug src/auth/ src/utils/token.ts tests/auth/

# 4. AI agent에게 세션 디렉터리 경로를 전달
sparsehive info fix-auth-bug
# → 세션 디렉터리: ~/.local/share/sparsehive/my-project/fix-auth-bug/

# 5. 세션 디렉터리에서 셸 열기 (편의 기능)
sparsehive open fix-auth-bug
# → 해당 디렉터리에서 새 셸이 열림. AI agent도 여기서 실행.

# 6. AI agent가 세션 디렉터리에서 작업 수행
# (세션 디렉터리 안에서는 선택한 파일만 보임)

# 7. 원본 브랜치가 업데이트된 경우 세션에 반영
sparsehive update fix-auth-bug

# 8. 작업 완료 후 원본 저장소에 반영
sparsehive sync fix-auth-bug

# 9. 세션 닫기 (나중에 재개 가능) 또는 삭제
sparsehive close fix-auth-bug
# sparsehive reopen fix-auth-bug  # 재개 시
sparsehive destroy fix-auth-bug   # 완전 삭제 시
```
