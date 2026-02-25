# TUI 설계 문서

`sparsehive select <session-id>` 명령의 터미널 UI 설계.

## 기술 스택

| 크레이트 | 버전 | 용도 |
|----------|------|------|
| ratatui | 0.29 | TUI 프레임워크 (위젯, 레이아웃, 렌더링) |
| crossterm | 0.28 | 크로스플랫폼 터미널 제어 (raw mode, 키 입력, 대체 화면) |
| glob | 0.3 | 기존 sparse-checkout 패턴 매칭 |

---

## 아키텍처

### 모듈 구조

```
src/tui.rs
├── Data types (CheckState, TreeNode, FlatItem, App)
├── Tree building (build_tree, sort_tree)
├── Pattern marking (mark_current_patterns, mark_leaves, propagate_check_state)
├── Flat list generation (build_flat_list, flatten_node, flatten_node_filtered)
├── Selection logic (toggle_selection, set_recursive)
├── Pattern collection (collect_patterns)
├── Terminal setup/restore (setup_terminal, restore_terminal)
├── UI rendering (ui)
├── Event handling (handle_events, handle_search_key)
└── Public entry point (select)
```

### 데이터 흐름

```
git ls-tree HEAD → 파일 경로 목록
       ↓
build_tree() → Arena<TreeNode> (flat Vec + 인덱스 참조)
       ↓
mark_current_patterns() → 기존 패턴에 맞는 노드 체크
       ↓
build_flat_list() → 화면에 보여줄 FlatItem 목록
       ↓
  ┌──────────────────────────────┐
  │        TUI Event Loop        │
  │  키 입력 → 상태 변경 → 재렌더  │
  └──────────────────────────────┘
       ↓ (a 키로 적용)
collect_patterns() → 선택된 패턴 수집
       ↓
git sparse-checkout set --no-cone → 적용
```

---

## 자료 구조

### Arena 기반 트리

재귀적 소유권 문제를 피하기 위해 **arena 패턴**을 사용한다.
모든 노드를 `Vec<TreeNode>`에 저장하고, 부모/자식 관계는 인덱스로 참조한다.

```rust
struct TreeNode {
    name: String,           // 파일/디렉터리 이름 (예: "main.rs")
    path: String,           // 전체 상대 경로 (예: "src/main.rs")
    is_dir: bool,
    children: Vec<usize>,   // arena 내 자식 인덱스
    parent: Option<usize>,  // arena 내 부모 인덱스
    expanded: bool,         // 디렉터리 펼침 상태
    selected: CheckState,   // 선택 상태
}
```

### 선택 상태 (CheckState)

```
Unchecked [ ]  ─── 선택되지 않음
Checked   [✓]  ─── 선택됨 (파일) / 전체 선택됨 (디렉터리)
Partial   [~]  ─── 일부 자식만 선택됨 (디렉터리 전용)
```

### FlatItem (렌더링용)

트리를 DFS로 순회하여 화면에 표시할 평탄한 목록을 생성한다.
expand/collapse, 검색 필터 변경 시 재생성된다.

```rust
struct FlatItem {
    arena_idx: usize,    // TreeNode 참조
    depth: usize,        // 들여쓰기 깊이
    name: String,
    is_dir: bool,
    expanded: bool,
    selected: CheckState,
}
```

---

## 화면 레이아웃

```
┌─ sparsehive select: fix-auth-bug ──────────────────────┐
│                                                         │
│  ▾ [✓] src/                                            │
│    ├── [✓] main.rs                                     │
│    ├── [ ] lib.rs                                      │
│    └── [~] utils/                                      │
│        ├── [✓] helper.rs                               │
│        └── [ ] config.rs                               │
│  ▸ [ ] tests/                                          │
│    [✓] README.md                                       │
│    [ ] Cargo.toml                                      │
│                                                         │
├─────────────────────────────────────────────────────────┤
│ [3/11]  ↑↓/jk:이동  Space:선택  Enter:열기/닫기  /:검색  a:적용  q:취소 │
└─────────────────────────────────────────────────────────┘
```

### 영역 구성

| 영역 | ratatui Constraint | 내용 |
|------|-------------------|------|
| 메인 | `Constraint::Min(3)` | 파일 트리 (Block + List 위젯) |
| 상태바 | `Constraint::Length(1)` | 위치 표시, 키 안내 / 검색 입력 |

### 시각 요소

| 기호 | 의미 |
|------|------|
| `▾` | 펼쳐진 디렉터리 |
| `▸` | 접힌 디렉터리 |
| `[✓]` | 선택됨 |
| `[ ]` | 미선택 |
| `[~]` | 부분 선택 (디렉터리) |

### 스타일

| 대상 | 스타일 |
|------|--------|
| 커서 행 | 배경: DarkGray, 전경: White, Bold |
| 디렉터리 | 전경: Blue |
| 일반 파일 | 기본 스타일 |
| 상태바 | 배경: Blue, 전경: White |

---

## 키 바인딩

### 일반 모드

| 키 | 동작 |
|----|------|
| `↑` / `k` | 커서 위로 이동 |
| `↓` / `j` | 커서 아래로 이동 |
| `Space` | 현재 항목 선택/해제 토글 |
| `Enter` | 디렉터리 펼치기/접기 |
| `/` | 검색 모드 진입 |
| `a` | 선택 적용 후 종료 |
| `q` / `Esc` | 적용하지 않고 종료 |

### 검색 모드

| 키 | 동작 |
|----|------|
| 문자 입력 | 검색어에 추가, 실시간 필터 |
| `Backspace` | 검색어 마지막 문자 삭제 |
| `Enter` | 검색 모드 종료 (필터 유지) |
| `Esc` | 검색 모드 종료 + 필터 초기화 |
| `↑` / `↓` | 필터된 목록에서 커서 이동 |
| `Space` | 필터된 목록에서 선택 토글 |

---

## 선택 로직

### 토글 규칙

```
파일 토글:
  Unchecked → Checked
  Checked → Unchecked

디렉터리 토글:
  Unchecked → Checked (하위 전체 재귀 선택)
  Partial → Checked (하위 전체 재귀 선택)
  Checked → Unchecked (하위 전체 재귀 해제)
```

### 상태 전파 (propagate_check_state)

토글 후 루트에서 바텀업으로 모든 디렉터리 상태를 재계산:

```
모든 자식 Checked     → 부모 Checked
일부 자식 Checked     → 부모 Partial
모든 자식 Unchecked   → 부모 Unchecked
```

---

## 검색/필터

검색 모드 활성화 시:
1. 모든 노드의 `path`를 검색어와 대소문자 무시 비교
2. 매칭된 노드 + 해당 노드의 모든 조상 노드를 visible 집합에 추가
3. visible 노드만 표시, 모든 디렉터리는 강제 펼침
4. 검색 중에도 Space로 선택 토글 가능

---

## 패턴 수집 (적용 시)

`a` 키로 적용할 때 효율적인 패턴을 생성한다:

```
트리 바텀업 순회:
  ├─ 디렉터리가 Checked → "dir/" 패턴 출력, 자식 건너뜀
  ├─ 디렉터리가 Partial → 자식으로 재귀
  ├─ 파일이 Checked → "path/to/file" 패턴 출력
  └─ Unchecked → 건너뜀

아무것도 선택 안 됨 → "!/*" (빈 상태)
```

예시:
```
src/ 전체 선택, README.md 선택 → ["src/", "README.md"]
src/main.rs만 선택 → ["src/main.rs"]
아무것도 미선택 → ["!/*"]
```

---

## 초기 상태 로딩

1. `git ls-tree -r --name-only HEAD`로 저장소 전체 파일 목록 획득
2. `build_tree()`로 arena 기반 트리 구축 (디렉터리 먼저, 알파벳순 정렬)
3. `git sparse-checkout list`로 현재 패턴 조회
4. `mark_current_patterns()`로 glob 매칭하여 기존 선택 상태 복원
5. 루트의 직접 자식 디렉터리는 기본 펼침 상태로 설정

---

## 터미널 안전성

- `setup_terminal()`: raw mode 활성화 + 대체 화면 진입
- `restore_terminal()`: raw mode 비활성화 + 대체 화면 복귀 + 커서 표시
- 메인 루프 에러 발생 시에도 `restore_terminal()`은 반드시 호출됨
- 이벤트 폴링 타임아웃: 250ms (UI 반응성 유지)

---

## 제한사항 및 향후 개선

| 항목 | 현재 상태 | 개선 방안 |
|------|-----------|-----------|
| 스크롤 | 근사치(30행) 기반 | 실제 터미널 높이 기반 계산 |
| 대용량 저장소 | 전체 트리 메모리 적재 | 지연 로딩 또는 가상 스크롤 |
| 마우스 지원 | 미지원 | crossterm MouseEvent 처리 추가 |
| 글로벌 선택/해제 | 미지원 | `A` 키로 전체 토글 추가 |
| 패턴 직접 입력 | 미지원 | glob 패턴 직접 입력 모드 추가 |
