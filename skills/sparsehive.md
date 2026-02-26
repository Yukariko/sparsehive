---
name: sparsehive
description: AI 에이전트 세션 매니저 - 대규모 저장소에서 필요한 파일만 노출된 격리 작업 환경을 생성/관리
aliases:
  - sparse
  - session
argument-hint: "<command> [args]"
triggers:
  - sparsehive
  - sparse session
  - 세션 생성
  - 파일 격리
  - worktree
tags:
  - git
  - session
  - agent
  - worktree
---

# sparsehive — AI 에이전트 세션 매니저

대규모 git 저장소에서 **필요한 파일만 노출된 독립 작업 디렉터리**를 만든다.
git worktree + sparse-checkout 기반. 에이전트가 컨텍스트 오염 없이 병렬 작업 가능.

## 언제 사용하는가

- 큰 저장소에서 특정 파일만 보고 작업해야 할 때
- 여러 에이전트가 같은 저장소에서 독립적으로 병렬 작업할 때
- 작업 단위별로 격리된 환경이 필요할 때

## 전제조건

`sparsehive` 바이너리가 PATH에 있어야 한다. 없으면 사용자에게 설치를 안내한다:
```bash
# 확인
which sparsehive
# 설치 (소스 빌드)
cargo install --path <sparsehive-repo>
```

## $ARGUMENTS 파싱

첫 번째 토큰이 command이다. 없으면 `workflow`로 간주한다.

| command | 설명 |
|---------|------|
| `start` | 세션 생성 + 파일 추가 + cd |
| `add` | 파일 추가 |
| `remove` | 파일 제거 |
| `status` | 상태 확인 |
| `sync` | 세션→원본 반영 |
| `update` | 원본→세션 반영 |
| `end` | 세션 종료/삭제 |
| `workflow` | 전체 라이프사이클 (기본값) |

---

## Commands

### start — 세션 생성

```bash
sparsehive create --name <name> [--base <branch>] [--files <f1>,<f2>] --json
# 응답: {"session_id":"...","session_dir":"..."}
```

생성 후 반드시 세션 디렉터리로 이동한다:
```bash
cd <session_dir>
```
이후 모든 명령에서 session_id가 자동 인식된다.

### add / remove — 파일 관리

```bash
sparsehive add <paths...> --json        # {"added":["src/","README.md"]}
sparsehive remove <paths...> --json     # {"removed":["README.md"]}
```

tracked 파일은 sparse-checkout으로 노출, untracked 파일은 복사본 생성.
세션 디렉터리 밖에서는 `--session-id <id>`를 붙인다.

대량 교체:
```bash
sparsehive import --file paths.txt --json   # 파일 목록으로 전체 교체
echo "src/" | sparsehive import --file - --json  # stdin
sparsehive export --json                    # 현재 목록 내보내기
```

### status — 상태 확인

```bash
sparsehive status --json
```
```json
{
  "session_id": "...",
  "status": "active",
  "files_exposed": 5,
  "copies": 1,
  "uncommitted_changes": false,
  "ahead_of_base": 2,
  "behind_base": 0,
  "session_dir": "..."
}
```

판단 기준:
- `uncommitted_changes: true` → 커밋 필요
- `ahead_of_base > 0` → sync 가능
- `behind_base > 0` → update 권장

추가 조회:
```bash
sparsehive list --json    # 전체 세션 목록
sparsehive info --json    # 상세 정보 (패턴, 파일 목록)
sparsehive diff --json    # base branch와 변경사항
```

### sync — 세션→원본 반영

```bash
sparsehive sync --strategy merge --yes --json
# {"result":"merged","strategy":"merge"}
```

전략: `merge` (기본), `cherry-pick`, `patch`

### update — 원본→세션 반영

```bash
sparsehive update --strategy merge --yes --json
# {"result":"merged","strategy":"merge","commits_merged":3}
```

전략: `merge` (기본), `rebase`

### end — 세션 종료

```bash
# 안전 삭제 (미반영 변경 있으면 거부)
sparsehive destroy --json
# 강제 삭제
sparsehive destroy --force --json
# 비활성화만 (나중에 reopen 가능)
sparsehive close --json
```

삭제 후 원본 저장소로 복귀:
```bash
cd <repo_root>
```

---

## workflow — 전체 라이프사이클

$ARGUMENTS에 command가 없거나 `workflow`이면 다음 흐름을 자동 실행한다.

```
1. 작업 설명을 분석 → 세션 이름 + 필요 파일 결정
2. git ls-tree -r HEAD --name-only 로 관련 파일 탐색
3. sparsehive create --name <name> --files <files> --json
4. cd <session_dir>
5. (작업 수행: 편집, 테스트, 커밋)
6. sparsehive sync --strategy merge --yes --json
7. sparsehive destroy --json
8. cd <repo_root>
```

## 에러 처리

| exit code | 의미 | 대응 |
|-----------|------|------|
| 2 | git 미설치 | git >= 2.25 설치 안내 |
| 3 | git 저장소 아님 | 올바른 디렉터리로 이동 |
| 4 | 세션 없음 | `sparsehive list --json`으로 확인 |
| 5 | uncommitted 변경 | `git commit` 또는 `git stash` |
| 6 | 머지 충돌 | `git status`로 확인, 수동 해결 또는 `git merge --abort` |

## 주의사항

- 세션 디렉터리에서 `git checkout <branch>` 금지 (자동 인식 깨짐)
- 노출 파일은 50개 이하 권장 (sparse-checkout 이점 유지)
- `--json` 플래그를 항상 사용할 것 (안정적 파싱)
- `--yes` 플래그를 sync/update에 항상 사용할 것 (대화형 프롬프트 회피)
