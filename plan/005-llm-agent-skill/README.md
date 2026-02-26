# plan/005: LLM 에이전트용 sparsehive 개선

## 목표

LLM 에이전트가 sparsehive를 프로그래밍 방식으로 사용할 수 있도록 CLI를 개선한다.

---

## 1. 현재 LLM이 사용 불가능한 기능

| 문제 | 위치 | 설명 |
|------|------|------|
| TUI `select`는 대화형 | `src/tui.rs` | ratatui 기반 TUI로, LLM이 키 입력을 보낼 수 없음 |
| `sync`/`update`가 확인 프롬프트 요구 | `src/sync_cmd.rs:8-14` | `confirm("... y/N")`으로 stdin 입력을 기다림 |
| `open`은 셸 실행 | `src/session.rs:325-349` | 대화형 셸을 띄우므로 LLM에게 무의미 |

## 2. 사용 가능하지만 불편한 기능

| 문제 | 설명 |
|------|------|
| 출력이 사람 중심 | `info --json` 외에는 모든 출력이 한국어 텍스트. 파싱 어려움 |
| `add`가 glob 패턴 미지원 | `src/sparse.rs:18-23`에서 tracked 파일 존재 여부로만 분류. `src/*.rs` 같은 패턴 확장 불가 |
| `apply`가 stdin 미지원 | `--file` 옵션으로 파일 경로만 받음. 파이프 불가 |
| 세션 생성과 파일 추가가 별도 단계 | 항상 `create` → `add`/`import` 두 단계 필요 |

참고: 파일 탐색은 LLM이 `git ls-tree`, `git ls-files --others` 등을 직접 실행할 수 있으므로 별도 명령이 불필요하다.

## 3. 필요한 기능

### 우선순위: 높음 (필수)

#### A. `--yes` / `-y` 플래그

```
sparsehive sync --strategy merge --yes
sparsehive update --strategy rebase --yes
```

LLM은 대화형 프롬프트에 응답할 수 없으므로 `--yes` 없이는 `sync`/`update`를 사용할 방법이 없다. 대체 불가능한 기능.

`confirm()` 호출이 있는 4곳:

| 명령 | 전략 | 위치 |
|------|------|------|
| `sync` | merge | `sync_cmd.rs:36` |
| `sync` | cherry-pick | `sync_cmd.rs:58` |
| `update` | merge | `sync_cmd.rs:114` |
| `update` | rebase | `sync_cmd.rs:136` |

`sync --strategy patch`는 파일 생성만 하므로 확인 없이 바로 실행된다.

처리 방식:
1. `cli.rs`의 `Sync`/`Update` variant에 `#[arg(long, short = 'y')] yes: bool` 추가
2. `sync_cmd.rs`의 `sync()`/`update()` 시그니처에 `yes: bool` 파라미터 추가
3. 각 `confirm()` 호출 앞에 `!yes &&` 조건 추가

```rust
// 변경 전
if !confirm("세션 브랜치를 원본 브랜치에 머지합니다. 계속하시겠습니까?")? {

// 변경 후
if !yes && !confirm("세션 브랜치를 원본 브랜치에 머지합니다. 계속하시겠습니까?")? {
```

기존 안전장치(uncommitted 변경 차단)는 `--yes`로도 우회하지 않는다. `--yes`는 오직 확인 프롬프트만 건너뛴다.

#### B. 전 명령 `--json` 지원

```
sparsehive create --name foo --json   # {"session_id":"foo","session_dir":"..."}
sparsehive add foo src/ --json        # {"added":["src/"],"patterns":["src/"]}
sparsehive list --json                # [{"session_id":"...","status":"active",...}]
```

LLM이 출력을 안정적으로 파싱할 수 있음. 현재는 `info --json`만 지원. 한국어 텍스트 파싱은 불안정하고 출력 형식이 바뀌면 깨진다.

구현: 각 명령 함수에 `json: bool` 파라미터 추가, 결과를 serde_json으로 직렬화.

### 우선순위: 중간 (유용)

#### C. `sparsehive status` 명령

```
sparsehive status [session_id] --json
```

```json
{
  "session_id": "my-session",
  "status": "active",
  "files_exposed": 5,
  "uncommitted_changes": true,
  "behind_base": 3,
  "ahead_of_base": 1
}
```

세션 상태를 한눈에 파악. LLM이 `sync`/`update`/`commit` 필요 여부를 자동 판단.

#### D. `create --files` / `create --file` 옵션

```
sparsehive create --name foo --files src/main.rs,src/lib.rs
sparsehive create --name foo --file patterns.txt
```

세션 생성과 파일 추가를 원 스텝으로. LLM의 도구 호출 횟수를 줄임.

#### E. `add`에 glob 패턴 확장

```
sparsehive add my-session "src/**/*.rs"
```

현재 `src/`(디렉터리)는 되지만, `*.rs` 같은 패턴은 sparse-checkout에 전달만 되고 실제 파일 매칭 검증이 없음.

### 우선순위: 낮음 (편의)

#### F. `apply` → `import`/`export` 리네이밍

`apply`를 `import`로 이름 변경하고, 반대 동작인 `export`를 추가한다. v0.1.0이므로 하위 호환 부담 없음.

```
# import: 파일 목록으로 세션에 전체 교체 적용 (기존 apply)
sparsehive import --file patterns.txt

# export: 현재 세션의 패턴을 파일 목록으로 내보내기
sparsehive export my-session > patterns.txt
```

`import`에 stdin 지원도 함께 추가:

```
echo -e "src/\nREADME.md" | sparsehive import --file -
```

#### H. `sparsehive diff`

```
sparsehive diff [session_id] --json
```

세션과 base branch 간 변경사항을 구조화된 형식으로 출력.

## 4. 구현 난이도 및 영향도

| 기능 | 난이도 | LLM 영향도 | 비고 |
|------|--------|-----------|------|
| `--yes` 플래그 | 낮음 | 높음 | `sync_cmd.rs`에 플래그 1개 추가. 대체 불가 |
| 전 명령 `--json` | 중간 | 높음 | 각 명령에 분기 추가 |
| `status` 명령 | 중간 | 중간 | `info`의 확장 |
| `create --files` | 낮음 | 중간 | 기존 `create` + `add` 조합 |
| `add` glob 확장 | 중간 | 중간 | `git.rs`의 `ls_tree` 결과와 glob 매칭 |
| `apply`→`import`/`export` | 낮음 | 낮음 | 리네이밍 + stdin 지원 + export 추가 |
| `diff` | 낮음 | 낮음 | 기존 `git.diff_range` 래핑 |

## 5. LLM 에이전트 워크플로우 (개선 후)

```
1. git ls-tree -r HEAD --name-only         # 기본 도구로 파일 탐색
2. sparsehive create --name task-123 --json # 세션 생성
3. sparsehive add task-123 src/main.rs --json # 파일 노출
4. (세션 디렉터리에서 작업 수행)
5. sparsehive info task-123 --json          # 상태 확인
6. sparsehive sync --yes                    # 자동 반영
7. sparsehive destroy task-123              # 정리
```

## 6. 구현 순서 제안

1단계: `--yes` 플래그 (최소 노력으로 LLM sync/update 사용 가능)
2단계: 전 명령 `--json` (구조화 출력)
3단계: `status`, `create --files` (편의 기능)
4단계: 나머지 (필요에 따라)
