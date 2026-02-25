# Sparse Hive Update

## 목표

현재는 git에 추가된(committed) 파일만 TUI에서 선택이 가능하다. 여기서 .gitignore에 있는 파일이나, untracked 파일도 선택이 가능하게 수정하고 싶다.

## 현재 동작

- `sparsehive select`의 TUI에서 파일 목록을 `git ls-tree -r --name-only HEAD`로 가져온다 (`tui.rs:657`, `git.rs:176`)
- 이 명령은 git에 커밋된(tracked) 파일만 반환한다
- 결과적으로 untracked 파일이나 .gitignore에 명시된 파일은 TUI 트리에 나타나지 않아 선택할 수 없다

## 변경 범위

### 1. 파일 목록 수집 확장

기존 `git ls-tree HEAD` 결과에 추가로 다음 파일들을 합쳐서 트리를 구성한다:

- **untracked 파일**: `git ls-files --others --exclude-standard` (git이 추적하지 않지만 .gitignore에도 해당하지 않는 파일)
- **.gitignore 대상 파일**: `git ls-files --others --ignored --exclude-standard` (.gitignore에 의해 무시된 파일)

세 목록을 합칠 때 중복을 제거하고, 하나의 트리로 병합한다.

### 2. Git 모듈 변경 (`git.rs`)

새로운 메서드 추가:

```rust
/// untracked 파일 목록 (gitignore에 해당하지 않는 것만)
pub fn ls_untracked(&self) -> Result<Vec<String>>
// 실행: git ls-files --others --exclude-standard

/// gitignore에 의해 무시된 파일 목록
pub fn ls_ignored(&self) -> Result<Vec<String>>
// 실행: git ls-files --others --ignored --exclude-standard
```

### 3. TUI 트리 노드 구분 (`tui.rs`)

파일 출처를 구분할 수 있도록 `TreeNode`에 상태 필드를 추가한다:

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
enum FileOrigin {
    Tracked,     // git ls-tree HEAD에서 온 파일
    Untracked,   // git이 추적하지 않는 파일
    Ignored,     // .gitignore에 의해 무시된 파일
}
```

TUI 렌더링 시 출처별로 시각적으로 구분한다:

| 출처 | 표시 스타일 |
|------|------------|
| Tracked | 기본 스타일 (현재와 동일) |
| Untracked | 전경색 Yellow 또는 접미사 `[U]` |
| Ignored | 전경색 DarkGray 또는 접미사 `[I]` |

### 4. sparse-checkout 적용 및 symlink 반영

sparse-checkout은 git tracked 파일에만 적용된다. untracked/ignored 파일은 sparse-checkout 패턴과 무관하게 worktree에 물리적으로 존재하지 않으므로, **심볼릭 링크** 방식으로 세션 디렉터리에 반영한다.

적용 시 동작:

- **tracked 파일**: 기존과 동일하게 `git sparse-checkout set`으로 패턴 적용
- **untracked/ignored 파일**: 원본 저장소의 해당 파일을 가리키는 symlink를 세션 디렉터리에 생성

symlink 생성 규칙:

1. 선택된 untracked/ignored 파일의 원본 절대경로를 구한다 (`<원본저장소>/<상대경로>`)
2. 세션 디렉터리에 동일한 상대경로로 symlink를 생성한다 (`<세션디렉터리>/<상대경로> → <원본저장소>/<상대경로>`)
3. 필요한 중간 디렉터리는 자동 생성한다
4. 이미 같은 경로에 실제 파일이 존재하면 symlink를 생성하지 않고 건너뛴다 (tracked 파일과 충돌 방지)

symlink 정리:

- `sparsehive select`에서 선택 해제된 untracked/ignored 파일의 symlink는 제거한다
- `sparsehive destroy` 시 세션 디렉터리 전체가 삭제되므로 별도 정리 불필요

### 5. 영향받는 파일

| 파일 | 변경 내용 |
|------|-----------|
| `src/git.rs` | `ls_untracked()`, `ls_ignored()` 메서드 추가 |
| `src/tui.rs` | `TreeNode`에 `FileOrigin` 추가, `select()`에서 세 목록 병합, 렌더링 스타일 분기, 적용 시 symlink 생성/제거 로직 |
| `src/sparse.rs` | `add`/`remove`/`apply`에서 untracked/ignored 파일 경로에 대한 symlink 처리 |
