# 테스트 케이스 문서

## 개요

`tests/integration_test.rs`에 정의된 통합 테스트 목록.
각 테스트는 격리된 임시 git 저장소와 별도의 `XDG_DATA_HOME`을 사용하여 독립적으로 실행된다.

## 테스트 인프라

### TestEnv

| 항목 | 설명 |
|------|------|
| `repo_dir` | `TempDir` — 임시 git 저장소 (git init + 초기 커밋) |
| `data_dir` | `TempDir` — `XDG_DATA_HOME`으로 설정하여 메타데이터 격리 |
| `cmd()` | `assert_cmd::Command` — sparsehive 바이너리를 `repo_dir`에서 실행 |

초기 저장소 구조:
```
README.md
src/
  main.rs
  lib.rs
```

### 사용 크레이트

| 크레이트 | 용도 |
|----------|------|
| `assert_cmd` | 바이너리 실행 및 stdout/stderr/exit code 검증 |
| `predicates` | 출력 문자열 매칭 (`contains`) |
| `tempfile` | 임시 디렉터리 생성 |
| `serde_json` | JSON 출력 파싱 검증 |

---

## 테스트 케이스

### 1. `test_create_and_list`

**목적**: 세션 생성 후 목록에 표시되는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name test-session` | 성공, stdout에 "세션 생성 완료: test-session" |
| 2 | `list` | 성공, stdout에 "test-session" 포함 |

---

### 2. `test_create_duplicate_fails`

**목적**: 동일한 세션 ID로 중복 생성 시 실패하는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name dup` | 성공 |
| 2 | `create --name dup` | 실패 (exit code != 0) |

---

### 3. `test_close_and_reopen`

**목적**: 세션 닫기/재개 생명주기와 닫힌 세션에 대한 명령 차단 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name sess1` | 성공 |
| 2 | `close sess1` | 성공, "세션 닫기 완료" |
| 3 | `add sess1 src/` | 실패 (닫힌 세션에 대한 작업 차단) |
| 4 | `reopen sess1` | 성공, "세션 재개 완료" |

---

### 4. `test_add_and_remove_patterns`

**목적**: sparse-checkout 패턴 추가/제거 및 info 반영 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name sparse-test` | 성공 |
| 2 | `add sparse-test src/ README.md` | 성공, "노출 목록에 추가 완료" |
| 3 | `info sparse-test` | 성공, stdout에 "src/" 포함 |
| 4 | `remove sparse-test README.md` | 성공, "노출 목록에서 제거 완료" |

---

### 5. `test_info_json`

**목적**: `info --json` 출력이 유효한 JSON이며 필수 필드를 포함하는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name json-test` | 성공 |
| 2 | `info json-test --json` | 성공, JSON 파싱 가능 |

**JSON 검증 항목**:
- `session_id` == "json-test"
- `patterns`가 배열
- `diff_stat`이 문자열

---

### 6. `test_destroy_session`

**목적**: 세션 삭제 후 완전히 제거되는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name to-delete` | 성공 |
| 2 | `destroy to-delete` | 성공, "세션 삭제 완료" |
| 3 | `info to-delete` | 실패 (세션 없음) |

---

### 7. `test_invalid_session_id`

**목적**: 경로 탐색 공격이 될 수 있는 세션 ID를 거부하는지 확인.

| 입력 | 기대 결과 |
|------|-----------|
| `../evil` | 실패 (경로 구분자 포함) |
| `.hidden` | 실패 (`.`으로 시작) |
| `a/b` | 실패 (경로 구분자 포함) |

---

### 8. `test_nonexistent_session_fails`

**목적**: 존재하지 않는 세션 ID에 대한 명령이 적절한 에러를 반환하는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 0 | `create --name exists` | 성공 (저장소 등록용) |
| 1 | `info nonexistent` | 실패 |
| 2 | `close nonexistent` | 실패 |
| 3 | `destroy nonexistent` | 실패 |

---

### 9. `test_apply_from_file`

**목적**: 파일 목록을 통한 일괄 패턴 적용 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create --name apply-test` | 성공 |
| 2 | `patterns.txt` 파일 생성 | 내용: `# Comment`, `src/`, `README.md` |
| 3 | `apply apply-test --file patterns.txt` | 성공, "파일 목록 적용 완료" |

**파일 형식 검증**: 주석(`#`)이 무시되고 유효한 패턴만 적용됨.

---

### 10. `test_auto_generated_session_id`

**목적**: `--name` 없이 생성 시 자동 ID가 생성되고 목록에 표시되는지 확인.

| 단계 | 명령어 | 기대 결과 |
|------|--------|-----------|
| 1 | `create` | 성공, "세션 생성 완료:" 포함 |
| 2 | `list` | 성공 (자동 생성된 세션 표시) |

**자동 ID 형식**: `<커밋해시8자>-<uuid8자>` (예: `a1b2c3d4-e5f6a7b8`)

---

## 실행 방법

```bash
# 전체 테스트 실행
cargo test

# 특정 테스트만 실행
cargo test test_create_and_list

# 출력 포함 실행
cargo test -- --nocapture
```
