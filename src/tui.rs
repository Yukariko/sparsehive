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
}

struct App {
    arena: Vec<TreeNode>,
    root: usize,
    flat_items: Vec<FlatItem>,
    cursor: usize,
    scroll_offset: usize,
    search_mode: bool,
    search_query: String,
    should_apply: bool,
    should_quit: bool,
    session_id: String,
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
    });

    for (file_path, origin) in paths {
        let parts: Vec<&str> = file_path.split('/').collect();
        let mut current = root_idx;

        for (i, part) in parts.iter().enumerate() {
            let is_last = i == parts.len() - 1;
            let is_dir = !is_last;

            // Build the full path for this component
            let node_path = parts[..=i].join("/");

            // Check if child already exists
            let existing = arena[current]
                .children
                .iter()
                .find(|&&idx| arena[idx].name == *part)
                .copied();

            if let Some(idx) = existing {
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

/// 기존 symlink에 해당하는 노드를 Checked로 마킹한다.
fn mark_symlinked_files(arena: &mut Vec<TreeNode>, root: usize, symlink_paths: &[String]) {
    if symlink_paths.is_empty() {
        return;
    }
    let path_set: std::collections::HashSet<&str> =
        symlink_paths.iter().map(|s| s.as_str()).collect();

    for i in 0..arena.len() {
        if i == root {
            continue;
        }
        if arena[i].children.is_empty()
            && (arena[i].origin == FileOrigin::Untracked || arena[i].origin == FileOrigin::Ignored)
            && path_set.contains(arena[i].path.as_str())
        {
            arena[i].selected = CheckState::Checked;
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

        // Build flat list showing only visible nodes, all expanded
        let children = &arena[root].children;
        for &child in children {
            flatten_node_filtered(arena, child, 0, &mut items, &visible);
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
) {
    if !visible.contains(&idx) {
        return;
    }
    let node = &arena[idx];
    items.push(FlatItem {
        arena_idx: idx,
        depth,
        name: node.name.clone(),
        is_dir: node.is_dir,
        expanded: true, // Always show expanded in search
        selected: node.selected,
        origin: node.origin,
    });

    if node.is_dir {
        for &child in &node.children {
            flatten_node_filtered(arena, child, depth + 1, items, visible);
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
    arena[idx].selected = state;
    let children: Vec<usize> = arena[idx].children.clone();
    for child in children {
        set_recursive(arena, child, state);
    }
}

// ---------------------------------------------------------------------------
// Collect patterns for sparse-checkout
// ---------------------------------------------------------------------------

/// 선택된 노드를 sparse-checkout 패턴과 symlink 경로로 분리한다.
fn collect_patterns_and_symlinks(
    arena: &[TreeNode],
    root: usize,
) -> (Vec<String>, Vec<String>) {
    let mut patterns = Vec::new();
    let mut symlink_paths = Vec::new();
    collect_inner(arena, root, &mut patterns, &mut symlink_paths);

    if patterns.is_empty() {
        patterns.push("!/*".to_string());
    }

    (patterns, symlink_paths)
}

fn collect_inner(
    arena: &[TreeNode],
    idx: usize,
    patterns: &mut Vec<String>,
    symlink_paths: &mut Vec<String>,
) {
    let node = &arena[idx];

    if node.selected == CheckState::Unchecked {
        return;
    }

    if node.is_dir && node.selected == CheckState::Checked && !node.path.is_empty() {
        collect_dir_leaves(arena, idx, patterns, symlink_paths);
        return;
    }

    let children = &node.children;
    if children.is_empty() {
        if node.selected == CheckState::Checked {
            match node.origin {
                FileOrigin::Tracked => patterns.push(node.path.clone()),
                FileOrigin::Untracked | FileOrigin::Ignored => {
                    symlink_paths.push(node.path.clone());
                }
            }
        }
    } else {
        for &child in children {
            collect_inner(arena, child, patterns, symlink_paths);
        }
    }
}

fn collect_dir_leaves(
    arena: &[TreeNode],
    idx: usize,
    patterns: &mut Vec<String>,
    symlink_paths: &mut Vec<String>,
) {
    let has_non_tracked = has_non_tracked_leaves(arena, idx);

    if !has_non_tracked {
        patterns.push(format!("{}/", arena[idx].path));
    } else {
        collect_leaves_individually(arena, idx, patterns, symlink_paths);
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
    symlink_paths: &mut Vec<String>,
) {
    let node = &arena[idx];
    if node.children.is_empty() {
        match node.origin {
            FileOrigin::Tracked => patterns.push(node.path.clone()),
            FileOrigin::Untracked | FileOrigin::Ignored => {
                symlink_paths.push(node.path.clone());
            }
        }
    } else {
        for &child in &node.children {
            collect_leaves_individually(arena, child, patterns, symlink_paths);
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
                match item.origin {
                    FileOrigin::Tracked => item.name.clone(),
                    FileOrigin::Untracked => format!("{} [U]", item.name),
                    FileOrigin::Ignored => format!("{} [I]", item.name),
                }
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
                match item.origin {
                    FileOrigin::Tracked => Style::default(),
                    FileOrigin::Untracked => Style::default().fg(Color::Yellow),
                    FileOrigin::Ignored => Style::default().fg(Color::DarkGray),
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
            " {pos}  \u{2191}\u{2193}/jk:\u{c774}\u{b3d9}  Space:\u{c120}\u{d0dd}  Enter:\u{c5f4}\u{ae30}/\u{b2eb}\u{ae30}  /:\u{ac80}\u{c0c9}  a:\u{c801}\u{c6a9}  q:\u{ce58}\u{c18c} "
        )
    };

    let status = Paragraph::new(Line::from(Span::styled(
        status_text,
        Style::default().bg(Color::Blue).fg(Color::White),
    )));
    frame.render_widget(status, chunks[1]);
}

// ---------------------------------------------------------------------------
// Event handling
// ---------------------------------------------------------------------------

fn handle_events(app: &mut App) -> Result<bool> {
    if !event::poll(Duration::from_millis(250))? {
        return Ok(false);
    }

    if let Event::Key(key) = event::read()? {
        // Only handle key press events (not release/repeat on some platforms)
        if key.kind != KeyEventKind::Press {
            return Ok(false);
        }

        if app.search_mode {
            return handle_search_key(app, key.code);
        }

        match key.code {
            KeyCode::Char('q') => {
                app.should_quit = true;
                return Ok(true);
            }
            KeyCode::Esc => {
                app.should_quit = true;
                return Ok(true);
            }
            KeyCode::Char('a') => {
                app.should_apply = true;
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
            KeyCode::Char('/') => {
                app.search_mode = true;
                app.search_query.clear();
            }
            _ => {}
        }
    }

    Ok(false)
}

fn handle_search_key(app: &mut App, code: KeyCode) -> Result<bool> {
    match code {
        KeyCode::Esc => {
            app.search_mode = false;
            app.search_query.clear();
            refresh_flat_list(app);
            // Reset cursor bounds
            if !app.flat_items.is_empty() && app.cursor >= app.flat_items.len() {
                app.cursor = app.flat_items.len() - 1;
            }
        }
        KeyCode::Enter => {
            // Keep filter, exit search mode
            app.search_mode = false;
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
// Public entry point
// ---------------------------------------------------------------------------

pub fn select(session_id: &str) -> Result<()> {
    let (git, _repo_name, session) = crate::session::get_active_session(session_id)?;

    // 1. 세 가지 파일 목록 수집
    let tracked = git.ls_tree("HEAD")?;
    let untracked = git.ls_untracked()?;
    let ignored = git.ls_ignored()?;

    // 2. origin 태깅 및 중복 제거하여 병합
    let mut all_files: Vec<(String, FileOrigin)> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for f in tracked {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Tracked));
        }
    }
    for f in untracked {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Untracked));
        }
    }
    for f in ignored {
        if seen.insert(f.clone()) {
            all_files.push((f, FileOrigin::Ignored));
        }
    }

    if all_files.is_empty() {
        println!("저장소에 파일이 없습니다.");
        return Ok(());
    }

    // 3. 트리 구축
    let (mut arena, root) = build_tree(&all_files);

    // 4. 기존 sparse-checkout 패턴으로 tracked 파일 마킹
    let current_patterns = git.sparse_checkout_list(&session.session_dir).unwrap_or_default();
    mark_current_patterns(&mut arena, root, &current_patterns);

    // 5. 기존 symlink로 untracked/ignored 파일 마킹
    let existing_symlinks = crate::symlink::find_symlinks(&session.session_dir)?;
    mark_symlinked_files(&mut arena, root, &existing_symlinks);

    // Expand root's direct children (top-level dirs) for better initial view
    for &child in &arena[root].children.clone() {
        if arena[child].is_dir {
            arena[child].expanded = true;
        }
    }

    // Build initial flat list
    let flat_items = build_flat_list(&arena, root, "");

    let mut app = App {
        arena,
        root,
        flat_items,
        cursor: 0,
        scroll_offset: 0,
        search_mode: false,
        search_query: String::new(),
        should_apply: false,
        should_quit: false,
        session_id: session_id.to_string(),
    };

    // Setup terminal
    let mut terminal = setup_terminal()?;

    // Main loop
    let result = run_loop(&mut terminal, &mut app);

    // Always restore terminal
    let restore_result = restore_terminal(&mut terminal);

    // If the main loop failed, return that error; otherwise check restore
    result?;
    restore_result?;

    // Apply if user confirmed
    if app.should_apply {
        let (patterns, symlink_paths) = collect_patterns_and_symlinks(&app.arena, app.root);

        // 1. tracked 파일: sparse-checkout 적용
        git.sparse_checkout_set(&session.session_dir, &patterns)?;

        // 2. untracked/ignored 파일: symlink 생성
        crate::symlink::create_symlinks(
            &session.repo_path,
            &session.session_dir,
            &symlink_paths,
        )?;

        // 3. 선택 해제된 symlink 제거
        crate::symlink::remove_stale_symlinks(
            &session.session_dir,
            &symlink_paths,
        )?;

        // 결과 출력
        let total = patterns.iter().filter(|p| p.as_str() != "!/*").count() + symlink_paths.len();
        println!("적용 완료 ({total}개 항목):");
        for p in &patterns {
            if p != "!/*" {
                println!("  {p}");
            }
        }
        for p in &symlink_paths {
            println!("  {p} [symlink]");
        }
    } else {
        println!("취소되었습니다.");
    }

    Ok(())
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
) -> Result<()> {
    loop {
        terminal.draw(|frame| ui(frame, app))?;

        let should_exit = handle_events(app)?;
        if should_exit || app.should_quit || app.should_apply {
            break;
        }
    }
    Ok(())
}
