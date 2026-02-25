use anyhow::{Context, Result};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph},
    Frame, Terminal,
};
use std::io;
use std::sync::mpsc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum CheckState {
    Unchecked,
    Checked,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum FileOrigin {
    Tracked,
    Untracked,
    Ignored,
}

/// A node stored in a flat arena (Vec<TreeNode>).
/// `children` holds indices into the arena.
#[derive(Debug, Clone)]
struct TreeNode {
    name: String,
    path: String,
    is_dir: bool,
    children: Vec<usize>,
    parent: Option<usize>,
    expanded: bool,
    selected: CheckState,
    origin: FileOrigin,
    modified: bool,
}

/// One visible row in the TUI list.
#[derive(Debug, Clone)]
struct FlatItem {
    arena_idx: usize,
    depth: usize,
    name: String,
    is_dir: bool,
    expanded: bool,
    selected: CheckState,
    origin: FileOrigin,
    modified: bool,
}

/// 백그라운드 스레드에서 로드한 데이터
struct LoadResult {
    tracked: Vec<String>,
    untracked: Vec<String>,
    ignored: Vec<String>,
    current_patterns: Vec<String>,
    existing_copies: Vec<String>,
    session_status: String,
}

struct App {
    arena: Vec<TreeNode>,
    root: usize,
    flat_items: Vec<FlatItem>,
    cursor: usize,
    scroll_offset: usize,
    search_mode: bool,
    search_query: String,
    pre_search_cursor: usize,
    should_quit: bool,
    session_id: String,
    loading: bool,
}

// ---------------------------------------------------------------------------
// Tree building
// ---------------------------------------------------------------------------

fn build_tree(paths: &[(String, FileOrigin)]) -> (Vec<TreeNode>, usize) {
    let mut arena: Vec<TreeNode> = Vec::new();

    // Root node
    let root_idx = 0;
    arena.push(TreeNode {
        name: ".".to_string(),
        path: String::new(),
        is_dir: true,
        children: Vec::new(),
        parent: None,
        expanded: true,
        selected: CheckState::Unchecked,
        origin: FileOrigin::Tracked,
        modified: false,
    });

    for (file_path, origin) in paths {
        // trailing slash 처리: 디렉터리 엔트리일 수 있음
        let is_dir_entry = file_path.ends_with('/');
        let file_path = file_path.trim_end_matches('/');
        if file_path.is_empty() {
            continue;
        }

        let parts: Vec<&str> = file_path.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let mut current = root_idx;

        for (i, part) in parts.iter().enumerate() {
            let is_last = i == parts.len() - 1;
            let is_dir = !is_last || is_dir_entry;

            // Build the full path for this component
            let node_path = parts[..=i].join("/");

            // Check if child already exists
            let existing = arena[current]
                .children
                .iter()
                .find(|&&idx| arena[idx].name == *part)
                .copied();

            if let Some(idx) = existing {
                // 기존 노드가 파일인데 디렉터리로 사용되는 경우 디렉터리로 승격
                if is_dir && !arena[idx].is_dir {
                    arena[idx].is_dir = true;
                }
                current = idx;
            } else {
                let idx = arena.len();
                arena.push(TreeNode {
                    name: part.to_string(),
                    path: node_path,
                    is_dir,
                    children: Vec::new(),
                    parent: Some(current),
                    expanded: false,
                    selected: CheckState::Unchecked,
                    origin: if is_last { *origin } else { FileOrigin::Tracked },
                    modified: false,
                });
                arena[current].children.push(idx);
                current = idx;
            }
        }
    }

    sort_tree(&mut arena, root_idx);
    (arena, root_idx)
}

fn sort_tree(arena: &mut Vec<TreeNode>, idx: usize) {
    // Sort children: directories first, then alphabetical
    let mut children = arena[idx].children.clone();
    children.sort_by(|&a, &b| {
        let a_dir = arena[a].is_dir;
        let b_dir = arena[b].is_dir;
        match (a_dir, b_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => arena[a].name.to_lowercase().cmp(&arena[b].name.to_lowercase()),
        }
    });
    arena[idx].children = children;

    let child_indices: Vec<usize> = arena[idx].children.clone();
    for child in child_indices {
        sort_tree(arena, child);
    }
}

// ---------------------------------------------------------------------------
// Marking current sparse-checkout patterns
// ---------------------------------------------------------------------------

fn mark_current_patterns(arena: &mut Vec<TreeNode>, root: usize, patterns: &[String]) {
    // If the only pattern is "!/*", nothing is selected
    if patterns.len() == 1 && patterns[0] == "!/*" {
        return;
    }
    if patterns.is_empty() {
        return;
    }

    // Compile glob patterns
    let compiled: Vec<glob::Pattern> = patterns
        .iter()
        .filter(|p| !p.starts_with('!'))
        .filter_map(|p| {
            if p.ends_with('/') {
                // Directory pattern: match everything under it
                glob::Pattern::new(&format!("{}**", p)).ok()
            } else {
                glob::Pattern::new(p).ok()
            }
        })
        .collect();

    // Mark leaf nodes
    mark_leaves(arena, root, &compiled);

    // Propagate up from leaves to update directory states
    propagate_check_state(arena, root);
}

/// 기존 복사 파일에 해당하는 노드를 Checked로 마킹한다.
fn mark_copied_files(arena: &mut Vec<TreeNode>, root: usize, copy_paths: &[String]) {
    if copy_paths.is_empty() {
        return;
    }
    let path_set: std::collections::HashSet<&str> =
        copy_paths.iter().map(|s| s.as_str()).collect();

    for (i, node) in arena.iter_mut().enumerate() {
        if i == root {
            continue;
        }
        if node.children.is_empty()
            && (node.origin == FileOrigin::Untracked || node.origin == FileOrigin::Ignored)
            && path_set.contains(node.path.as_str())
        {
            node.selected = CheckState::Checked;
        }
    }

    propagate_check_state(arena, root);
}

fn mark_leaves(arena: &mut Vec<TreeNode>, idx: usize, patterns: &[glob::Pattern]) {
    let children: Vec<usize> = arena[idx].children.clone();
    if children.is_empty() {
        // Leaf node (file)
        let path = arena[idx].path.clone();
        if patterns.iter().any(|p| p.matches(&path)) {
            arena[idx].selected = CheckState::Checked;
        }
    } else {
        for child in children {
            mark_leaves(arena, child, patterns);
        }
    }
}

/// Recompute the CheckState of every directory from the bottom up.
fn propagate_check_state(arena: &mut Vec<TreeNode>, idx: usize) -> CheckState {
    let children: Vec<usize> = arena[idx].children.clone();
    if children.is_empty() {
        return arena[idx].selected;
    }

    let mut all_checked = true;
    let mut any_checked = false;

    for child in &children {
        let child_state = propagate_check_state(arena, *child);
        match child_state {
            CheckState::Checked => any_checked = true,
            CheckState::Partial => {
                any_checked = true;
                all_checked = false;
            }
            CheckState::Unchecked => all_checked = false,
        }
    }

    arena[idx].selected = if all_checked && any_checked {
        CheckState::Checked
    } else if any_checked {
        CheckState::Partial
    } else {
        CheckState::Unchecked
    };

    arena[idx].selected
}

// ---------------------------------------------------------------------------
// Modified/staged 파일 마킹
// ---------------------------------------------------------------------------

/// git status --short 출력에서 수정/스테이지된 파일 경로 추출
fn parse_status(status: &str) -> Vec<String> {
    status
        .lines()
        .filter_map(|l| l.get(3..))
        .map(|s| {
            let path = s.trim();
            // 리네임 처리: "old -> new"
            match path.rsplit_once(" -> ") {
                Some((_old, new)) => new.to_string(),
                None => path.to_string(),
            }
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// 수정된 파일에 modified 플래그 설정
fn mark_modified_files(arena: &mut [TreeNode], root: usize, modified_paths: &[String]) {
    if modified_paths.is_empty() {
        return;
    }
    let path_set: std::collections::HashSet<&str> =
        modified_paths.iter().map(|s| s.as_str()).collect();

    for (i, node) in arena.iter_mut().enumerate() {
        if i == root {
            continue;
        }
        if !node.is_dir && path_set.contains(node.path.as_str()) {
            node.modified = true;
        }
    }
}

// ---------------------------------------------------------------------------
// Flat list for rendering
// ---------------------------------------------------------------------------

fn build_flat_list(arena: &[TreeNode], root: usize, search_query: &str) -> Vec<FlatItem> {
    let mut items = Vec::new();

    if search_query.is_empty() {
        // Normal mode: respect expand/collapse
        let children = &arena[root].children;
        for &child in children {
            flatten_node(arena, child, 0, &mut items);
        }
    } else {
        // Search mode: show all matching nodes with ancestors expanded
        let query_lower = search_query.to_lowercase();
        let mut matching_indices: Vec<usize> = Vec::new();

        // Find all nodes matching the query
        for (i, node) in arena.iter().enumerate() {
            if i == root {
                continue;
            }
            if node.path.to_lowercase().contains(&query_lower) {
                matching_indices.push(i);
            }
        }

        // 직접 매칭된 디렉터리 식별 (하위를 자동 확장하지 않기 위함)
        let direct_match_dirs: std::collections::HashSet<usize> = matching_indices
            .iter()
            .filter(|&&idx| arena[idx].is_dir)
            .copied()
            .collect();

        // Collect ancestors of matching nodes
        let mut visible: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for &idx in &matching_indices {
            visible.insert(idx);
            let mut cur = idx;
            while let Some(p) = arena[cur].parent {
                if p == root {
                    break;
                }
                visible.insert(p);
                cur = p;
            }
        }

        // Build flat list showing only visible nodes
        let children = &arena[root].children;
        for &child in children {
            flatten_node_filtered(arena, child, 0, &mut items, &visible, &direct_match_dirs);
        }
    }

    items
}

fn flatten_node(arena: &[TreeNode], idx: usize, depth: usize, items: &mut Vec<FlatItem>) {
    let node = &arena[idx];
    items.push(FlatItem {
        arena_idx: idx,
        depth,
        name: node.name.clone(),
        is_dir: node.is_dir,
        expanded: node.expanded,
        selected: node.selected,
        origin: node.origin,
        modified: node.modified,
    });

    if node.is_dir && node.expanded {
        for &child in &node.children {
            flatten_node(arena, child, depth + 1, items);
        }
    }
}

fn flatten_node_filtered(
    arena: &[TreeNode],
    idx: usize,
    depth: usize,
    items: &mut Vec<FlatItem>,
    visible: &std::collections::HashSet<usize>,
    direct_match_dirs: &std::collections::HashSet<usize>,
) {
    if !visible.contains(&idx) {
        return;
    }
    let node = &arena[idx];

    // 직접 매칭된 디렉터리는 접힌 상태로 표시 (하위를 자동 확장하지 않음)
    // 조상 디렉터리(매칭 자식의 경로)는 확장 상태로 표시
    let show_expanded = node.is_dir && !direct_match_dirs.contains(&idx);

    items.push(FlatItem {
        arena_idx: idx,
        depth,
        name: node.name.clone(),
        is_dir: node.is_dir,
        expanded: show_expanded,
        selected: node.selected,
        origin: node.origin,
        modified: node.modified,
    });

    if node.is_dir && show_expanded {
        for &child in &node.children {
            flatten_node_filtered(arena, child, depth + 1, items, visible, direct_match_dirs);
        }
    }
}

// ---------------------------------------------------------------------------
// Selection logic
// ---------------------------------------------------------------------------

fn toggle_selection(arena: &mut Vec<TreeNode>, idx: usize, root: usize) {
    let current = arena[idx].selected;
    let new_state = match current {
        CheckState::Checked => CheckState::Unchecked,
        _ => CheckState::Checked,
    };

    // Set this node and all descendants
    set_recursive(arena, idx, new_state);

    // Propagate up from root
    propagate_check_state(arena, root);
}

fn set_recursive(arena: &mut Vec<TreeNode>, idx: usize, state: CheckState) {
    // modified 파일은 선택 해제 불가 (데이터 손실 방지)
    if state == CheckState::Unchecked && arena[idx].modified {
        return;
    }
    arena[idx].selected = state;
    let children: Vec<usize> = arena[idx].children.clone();
    for child in children {
        set_recursive(arena, child, state);
    }
}

// ---------------------------------------------------------------------------
// Collect patterns for sparse-checkout
// ---------------------------------------------------------------------------

/// 선택된 노드를 sparse-checkout 패턴과 복사 경로로 분리한다.
fn collect_patterns_and_copies(
    arena: &[TreeNode],
    root: usize,
) -> (Vec<String>, Vec<String>) {
    let mut patterns = Vec::new();
    let mut copy_paths = Vec::new();
    collect_inner(arena, root, &mut patterns, &mut copy_paths);

    if patterns.is_empty() {
        patterns.push("!/*".to_string());
    }

    (patterns, copy_paths)
}

fn collect_inner(
    arena: &[TreeNode],
    idx: usize,
    patterns: &mut Vec<String>,
    copy_paths: &mut Vec<String>,
) {
    let node = &arena[idx];

    if node.selected == CheckState::Unchecked {
        return;
    }

    if node.is_dir && node.selected == CheckState::Checked && !node.path.is_empty() {
        collect_dir_leaves(arena, idx, patterns, copy_paths);
        return;
    }

    let children = &node.children;
    if children.is_empty() {
        if node.selected == CheckState::Checked {
            match node.origin {
                FileOrigin::Tracked => patterns.push(node.path.clone()),
                FileOrigin::Untracked | FileOrigin::Ignored => {
                    copy_paths.push(node.path.clone());
                }
            }
        }
    } else {
        for &child in children {
            collect_inner(arena, child, patterns, copy_paths);
        }
    }
}

fn collect_dir_leaves(
    arena: &[TreeNode],
    idx: usize,
    patterns: &mut Vec<String>,
    copy_paths: &mut Vec<String>,
) {
    let has_non_tracked = has_non_tracked_leaves(arena, idx);

    if !has_non_tracked {
        patterns.push(format!("{}/", arena[idx].path));
    } else {
        collect_leaves_individually(arena, idx, patterns, copy_paths);
    }
}

fn has_non_tracked_leaves(arena: &[TreeNode], idx: usize) -> bool {
    let node = &arena[idx];
    if node.children.is_empty() {
        return node.origin != FileOrigin::Tracked;
    }
    node.children.iter().any(|&c| has_non_tracked_leaves(arena, c))
}

fn collect_leaves_individually(
    arena: &[TreeNode],
    idx: usize,
    patterns: &mut Vec<String>,
    copy_paths: &mut Vec<String>,
) {
    let node = &arena[idx];
    if node.children.is_empty() {
        match node.origin {
            FileOrigin::Tracked => patterns.push(node.path.clone()),
            FileOrigin::Untracked | FileOrigin::Ignored => {
                copy_paths.push(node.path.clone());
            }
        }
    } else {
        for &child in &node.children {
            collect_leaves_individually(arena, child, patterns, copy_paths);
        }
    }
}

// ---------------------------------------------------------------------------
// Terminal setup/restore
// ---------------------------------------------------------------------------

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode().context("터미널 raw 모드 활성화 실패")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).context("대체 화면 진입 실패")?;
    let backend = CrosstermBackend::new(stdout);
    let terminal = Terminal::new(backend).context("터미널 생성 실패")?;
    Ok(terminal)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    disable_raw_mode().context("터미널 raw 모드 비활성화 실패")?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen).context("대체 화면 복귀 실패")?;
    terminal.show_cursor().context("커서 표시 실패")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// UI rendering
// ---------------------------------------------------------------------------

fn ui(frame: &mut Frame, app: &App) {
    // 로딩 중일 때 로딩 화면 표시
    if app.loading {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" sparsehive select: {} ", app.session_id));
        let loading = Paragraph::new("\n  파일 목록 로딩 중...").block(block);
        frame.render_widget(loading, frame.area());
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(frame.area());

    // Main tree area
    let title = format!(" sparsehive select: {} ", app.session_id);
    let block = Block::default().borders(Borders::ALL).title(title);
    let inner = block.inner(chunks[0]);
    frame.render_widget(block, chunks[0]);

    let visible_height = inner.height as usize;
    let total = app.flat_items.len();

    // Build list items
    let items: Vec<ListItem> = app
        .flat_items
        .iter()
        .enumerate()
        .skip(app.scroll_offset)
        .take(visible_height)
        .map(|(i, item)| {
            let indent = "  ".repeat(item.depth);

            let arrow = if item.is_dir {
                if item.expanded {
                    "\u{25be} "
                } else {
                    "\u{25b8} "
                }
            } else {
                "  "
            };

            let check = match item.selected {
                CheckState::Checked => "[\u{2713}]",
                CheckState::Partial => "[~]",
                CheckState::Unchecked => "[ ]",
            };

            let display_name = if item.is_dir {
                format!("{}/", item.name)
            } else {
                let mut name = item.name.clone();
                match item.origin {
                    FileOrigin::Tracked => {
                        if item.modified {
                            name = format!("{} [M]", name);
                        }
                    }
                    FileOrigin::Untracked => name = format!("{} [U]", name),
                    FileOrigin::Ignored => name = format!("{} [I]", name),
                }
                name
            };

            let text = format!("{}{}{} {}", indent, arrow, check, display_name);

            let style = if i == app.cursor {
                Style::default()
                    .bg(Color::DarkGray)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else if item.is_dir {
                Style::default().fg(Color::Blue)
            } else {
                match (item.origin, item.modified) {
                    (FileOrigin::Tracked, true) => Style::default().fg(Color::Green),
                    (FileOrigin::Tracked, false) => Style::default(),
                    (FileOrigin::Untracked, _) => Style::default().fg(Color::Yellow),
                    (FileOrigin::Ignored, _) => Style::default().fg(Color::DarkGray),
                }
            };

            ListItem::new(Line::from(Span::styled(text, style)))
        })
        .collect();

    let list = List::new(items);
    frame.render_widget(list, inner);

    // Status bar
    let status_text = if app.search_mode {
        format!(
            "\u{ac80}\u{c0c9}: {}_ ",
            app.search_query
        )
    } else {
        let pos = if total > 0 {
            format!("[{}/{}]", app.cursor + 1, total)
        } else {
            "[0/0]".to_string()
        };
        format!(
            " {pos}  \u{2191}\u{2193}/jk:\u{c774}\u{b3d9}  \u{2190}\u{2192}/Enter:\u{c5f4}\u{ae30}/\u{b2eb}\u{ae30}  Space:\u{c120}\u{d0dd}  /:\u{ac80}\u{c0c9}  q:\u{c885}\u{b8cc} "
        )
    };

    let status = Paragraph::new(Line::from(Span::styled(
        status_text,
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    frame.render_widget(status, chunks[1]);
}

// ---------------------------------------------------------------------------
// Event handling
// ---------------------------------------------------------------------------

fn handle_events(app: &mut App) -> Result<bool> {
    if !event::poll(Duration::from_millis(100))? {
        return Ok(false);
    }

    if let Event::Key(key) = event::read()? {
        // Only handle key press events (not release/repeat on some platforms)
        if key.kind != KeyEventKind::Press {
            return Ok(false);
        }

        // 로딩 중에는 q/Esc로만 종료 가능
        if app.loading {
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => {
                    app.should_quit = true;
                    return Ok(true);
                }
                _ => return Ok(false),
            }
        }

        if app.search_mode {
            return handle_search_key(app, key.code);
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                app.should_quit = true;
                return Ok(true);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if app.cursor > 0 {
                    app.cursor -= 1;
                    adjust_scroll(app);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !app.flat_items.is_empty() && app.cursor < app.flat_items.len() - 1 {
                    app.cursor += 1;
                    adjust_scroll(app);
                }
            }
            KeyCode::Char(' ') => {
                if !app.flat_items.is_empty() {
                    let arena_idx = app.flat_items[app.cursor].arena_idx;
                    toggle_selection(&mut app.arena, arena_idx, app.root);
                    refresh_flat_list(app);
                }
            }
            KeyCode::Enter => {
                if !app.flat_items.is_empty() {
                    let arena_idx = app.flat_items[app.cursor].arena_idx;
                    if app.arena[arena_idx].is_dir {
                        app.arena[arena_idx].expanded = !app.arena[arena_idx].expanded;
                        refresh_flat_list(app);
                    }
                }
            }
            KeyCode::Left => {
                // 열린 디렉터리 → 접기, 그 외 → 부모 디렉터리로 이동
                // 최상위(root 직속) 항목에서는 더 올라갈 곳이 없으므로 무시
                if !app.flat_items.is_empty() {
                    let arena_idx = app.flat_items[app.cursor].arena_idx;
                    if app.arena[arena_idx].is_dir && app.arena[arena_idx].expanded {
                        app.arena[arena_idx].expanded = false;
                        refresh_flat_list(app);
                    } else if let Some(parent) = app.arena[arena_idx].parent {
                        if parent != app.root {
                            if let Some(pos) = app.flat_items.iter().position(|item| item.arena_idx == parent) {
                                app.cursor = pos;
                                adjust_scroll(app);
                            }
                        }
                    }
                }
            }
            KeyCode::Right => {
                // 접힌 디렉터리 → 열기, 열린 디렉터리 → 첫 번째 자식으로 이동
                // 파일 노드에서는 무시 (디렉터리 열기/닫기 전용)
                if !app.flat_items.is_empty() {
                    let arena_idx = app.flat_items[app.cursor].arena_idx;
                    if app.arena[arena_idx].is_dir {
                        if !app.arena[arena_idx].expanded {
                            app.arena[arena_idx].expanded = true;
                            refresh_flat_list(app);
                        } else if app.cursor + 1 < app.flat_items.len() {
                            app.cursor += 1;
                            adjust_scroll(app);
                        }
                    }
                }
            }
            KeyCode::Char('/') => {
                app.search_mode = true;
                app.search_query.clear();
                app.pre_search_cursor = app.cursor;
            }
            _ => {}
        }
    }

    Ok(false)
}

fn handle_search_key(app: &mut App, code: KeyCode) -> Result<bool> {
    match code {
        KeyCode::Esc => {
            // Cancel search: restore cursor to pre-search position
            app.search_mode = false;
            app.search_query.clear();
            refresh_flat_list(app);
            app.cursor = app.pre_search_cursor.min(
                app.flat_items.len().saturating_sub(1),
            );
            adjust_scroll(app);
        }
        KeyCode::Enter => {
            // Exit search mode and return to original view (item 6)
            app.search_mode = false;
            app.search_query.clear();
            refresh_flat_list(app);
            if !app.flat_items.is_empty() && app.cursor >= app.flat_items.len() {
                app.cursor = app.flat_items.len() - 1;
            }
        }
        KeyCode::Backspace => {
            app.search_query.pop();
            refresh_flat_list(app);
            app.cursor = 0;
            app.scroll_offset = 0;
        }
        KeyCode::Up => {
            if app.cursor > 0 {
                app.cursor -= 1;
                adjust_scroll(app);
            }
        }
        KeyCode::Down => {
            if !app.flat_items.is_empty() && app.cursor < app.flat_items.len() - 1 {
                app.cursor += 1;
                adjust_scroll(app);
            }
        }
        KeyCode::Char(' ') => {
            if !app.flat_items.is_empty() {
                let arena_idx = app.flat_items[app.cursor].arena_idx;
                toggle_selection(&mut app.arena, arena_idx, app.root);
                refresh_flat_list(app);
            }
        }
        KeyCode::Char(c) => {
            app.search_query.push(c);
            refresh_flat_list(app);
            app.cursor = 0;
            app.scroll_offset = 0;
        }
        _ => {}
    }
    Ok(false)
}

fn adjust_scroll(app: &mut App) {
    // We'll use a rough visible height of 20 if we don't know the terminal size.
    // In practice the rendering clips, but we keep scroll_offset reasonable.
    let visible = 30_usize; // approximate
    if app.cursor < app.scroll_offset {
        app.scroll_offset = app.cursor;
    } else if app.cursor >= app.scroll_offset + visible {
        app.scroll_offset = app.cursor - visible + 1;
    }
}

fn refresh_flat_list(app: &mut App) {
    app.flat_items = build_flat_list(&app.arena, app.root, &app.search_query);
    // Clamp cursor
    if !app.flat_items.is_empty() && app.cursor >= app.flat_items.len() {
        app.cursor = app.flat_items.len() - 1;
    }
}

// ---------------------------------------------------------------------------
// 백그라운드 로딩 후 트리 초기화
// ---------------------------------------------------------------------------

fn initialize_tree(app: &mut App, data: LoadResult) {
    let mut all_files: Vec<(String, FileOrigin)> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for f in data.tracked {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Tracked));
        }
    }
    for f in data.untracked {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Untracked));
        }
    }
    for f in data.ignored {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Ignored));
        }
    }

    if all_files.is_empty() {
        app.loading = false;
        return;
    }

    let (mut arena, root) = build_tree(&all_files);

    // 기존 sparse-checkout 패턴으로 tracked 파일 마킹
    mark_current_patterns(&mut arena, root, &data.current_patterns);

    // 기존 복사 파일로 untracked/ignored 파일 마킹
    mark_copied_files(&mut arena, root, &data.existing_copies);

    // 세션 worktree의 modified/staged 파일 마킹
    let modified_files = parse_status(&data.session_status);
    mark_modified_files(&mut arena, root, &modified_files);

    // 디렉터리는 모두 접힌 상태 유지 (item 3)
    // (build_tree에서 expanded: false로 초기화하므로 추가 작업 불필요)

    let flat_items = build_flat_list(&arena, root, "");

    app.arena = arena;
    app.root = root;
    app.flat_items = flat_items;
    app.loading = false;
}

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

pub fn select(session_id: &str) -> Result<()> {
    let (git, _repo_name, session) = crate::session::get_active_session(session_id)?;

    // 백그라운드 파일 로딩 (item 4)
    let repo_path = git.repo_path().to_path_buf();
    let session_dir = session.session_dir.clone();

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let bg_git = crate::git::Git::new(&repo_path);

        // ls-files --cached로 staged-but-uncommitted 파일도 포함 (item 5)
        let tracked = bg_git.ls_cached().unwrap_or_default();
        let untracked = bg_git.ls_untracked().unwrap_or_default();
        let ignored = bg_git.ls_ignored().unwrap_or_default();
        let current_patterns = bg_git
            .sparse_checkout_list(&session_dir)
            .unwrap_or_default();
        let existing_copies =
            crate::copies::find_copies(&session_dir).unwrap_or_default();
        // 세션 worktree의 수정 상태 (item 2)
        let session_status = bg_git.status_short(&session_dir).unwrap_or_default();

        let _ = tx.send(LoadResult {
            tracked,
            untracked,
            ignored,
            current_patterns,
            existing_copies,
            session_status,
        });
    });

    let mut app = App {
        arena: Vec::new(),
        root: 0,
        flat_items: Vec::new(),
        cursor: 0,
        scroll_offset: 0,
        search_mode: false,
        search_query: String::new(),
        pre_search_cursor: 0,
        should_quit: false,
        session_id: session_id.to_string(),
        loading: true,
    };

    // Setup terminal
    let mut terminal = setup_terminal()?;

    // Main loop
    let result = run_loop(&mut terminal, &mut app, rx);

    // Always restore terminal
    let restore_result = restore_terminal(&mut terminal);

    // If the main loop failed, return that error; otherwise check restore
    result?;
    restore_result?;

    // 종료 시 항상 적용 (item 1)
    if !app.arena.is_empty() {
        let (patterns, copy_paths) = collect_patterns_and_copies(&app.arena, app.root);

        // 선택 항목이 없으면 적용하지 않음
        if patterns.len() == 1 && patterns[0] == "!/*" && copy_paths.is_empty() {
            println!("선택된 항목이 없습니다. 변경사항을 적용하지 않습니다.");
            return Ok(());
        }

        // 안전성 검사: 수정된 파일이 패턴에서 빠지면 거부
        crate::sparse::check_untracked_safety(&git, &session, &patterns)?;

        // 1. tracked 파일: sparse-checkout 적용
        git.sparse_checkout_set(&session.session_dir, &patterns)?;

        // 2. untracked/ignored 파일: 복사
        crate::copies::create_copies(
            &session.repo_path,
            &session.session_dir,
            &copy_paths,
        )?;

        // 3. 선택 해제된 복사 파일 제거
        crate::copies::remove_stale_copies(
            &session.session_dir,
            &copy_paths,
        )?;

        // 4. 원본 저장소 수정 내용을 세션에 반영 (item 2)
        crate::sparse::copy_repo_modifications(&git, &session)?;

        // 결과 출력
        let total = patterns.iter().filter(|p| p.as_str() != "!/*").count() + copy_paths.len();
        println!("적용 완료 ({total}개 항목):");
        for p in &patterns {
            if p != "!/*" {
                println!("  {p}");
            }
        }
        for p in &copy_paths {
            println!("  {p} [copy]");
        }
    }

    Ok(())
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    rx: mpsc::Receiver<LoadResult>,
) -> Result<()> {
    loop {
        // 백그라운드 로딩 완료 확인
        if app.loading {
            match rx.try_recv() {
                Ok(data) => initialize_tree(app, data),
                Err(mpsc::TryRecvError::Disconnected) => {
                    // 백그라운드 스레드가 비정상 종료됨
                    app.loading = false;
                }
                Err(mpsc::TryRecvError::Empty) => {} // 아직 로딩 중
            }
        }

        terminal.draw(|frame| ui(frame, app))?;

        let should_exit = handle_events(app)?;
        if should_exit || app.should_quit {
            break;
        }
    }
    Ok(())
}
