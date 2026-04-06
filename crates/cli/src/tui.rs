//! Terminal User Interface for `verigate watch`.
//!
//! Panels (tab order):
//!   [D]AG status · [G]ate results · [H]ITL queue · [A]rtifact browser · [L]og stream

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::{
    event::{self, Event, KeyCode, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState, Tabs,
        Wrap,
    },
    Frame, Terminal,
};
use verigate_core::{GateStatus, NodeExecutionStatus, RunId};
use verigate_engine::{GateRunState, PersistedHitlItem, ReviewDecision, RunSnapshot, SqliteRunStore};

// ── Tab index ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dag = 0,
    Gates = 1,
    Hitl = 2,
    Artifacts = 3,
    Log = 4,
}

impl Tab {
    fn next(self) -> Self {
        match self {
            Tab::Dag => Tab::Gates,
            Tab::Gates => Tab::Hitl,
            Tab::Hitl => Tab::Artifacts,
            Tab::Artifacts => Tab::Log,
            Tab::Log => Tab::Dag,
        }
    }
    fn prev(self) -> Self {
        match self {
            Tab::Dag => Tab::Log,
            Tab::Gates => Tab::Dag,
            Tab::Hitl => Tab::Gates,
            Tab::Artifacts => Tab::Hitl,
            Tab::Log => Tab::Artifacts,
        }
    }
    fn index(self) -> usize {
        self as usize
    }
    fn titles() -> &'static [&'static str] {
        &["DAG", "Gates", "HITL", "Artifacts", "Log"]
    }
}

// ── Application state ─────────────────────────────────────────────────────────

struct App {
    db_path: String,
    run_id: Option<String>,
    output_dir: PathBuf,

    active_tab: Tab,

    // Run data
    snapshot: Option<RunSnapshot>,
    hitl_items: Vec<PersistedHitlItem>,

    // List/table selection states
    dag_state: ListState,
    gate_state: TableState,
    hitl_state: ListState,
    artifact_list_state: ListState,

    // Artifact browser
    artifact_files: Vec<PathBuf>,
    artifact_content: Option<String>,
    artifact_scroll: u16,

    // Log stream
    log_lines: Vec<String>,
    log_scroll: u16,

    // HITL rationale input
    hitl_input_mode: bool,
    hitl_rationale: String,
    /// Pending decision held while collecting rationale
    hitl_pending_decision: Option<ReviewDecision>,

    // Status bar flash
    status_msg: Option<(String, Instant)>,

    last_refresh: Instant,
}

impl App {
    fn new(db_path: String, run_id: Option<String>, output_dir: PathBuf) -> Self {
        let mut dag_state = ListState::default();
        dag_state.select(Some(0));
        let mut hitl_state = ListState::default();
        hitl_state.select(Some(0));
        let mut artifact_list_state = ListState::default();
        artifact_list_state.select(Some(0));
        let mut gate_state = TableState::default();
        gate_state.select(Some(0));
        Self {
            db_path,
            run_id,
            output_dir,
            active_tab: Tab::Dag,
            snapshot: None,
            hitl_items: vec![],
            dag_state,
            gate_state,
            hitl_state,
            artifact_list_state,
            artifact_files: vec![],
            artifact_content: None,
            artifact_scroll: 0,
            log_lines: vec![],
            log_scroll: 0,
            hitl_input_mode: false,
            hitl_rationale: String::new(),
            hitl_pending_decision: None,
            status_msg: None,
            last_refresh: Instant::now() - Duration::from_secs(60),
        }
    }

    // ── Data refresh ──────────────────────────────────────────────────────────

    fn refresh(&mut self) {
        self.last_refresh = Instant::now();
        let store = match SqliteRunStore::open(&self.db_path) {
            Ok(s) => s,
            Err(_) => return,
        };

        // Resolve run_id
        let run_id = match &self.run_id {
            Some(id) => id.clone(),
            None => match store.latest_run_id() {
                Ok(Some(id)) => {
                    self.run_id = Some(id.clone());
                    id
                }
                _ => return,
            },
        };

        if let Ok(snap) = store.load_run_snapshot(&RunId(run_id.clone())) {
            self.snapshot = Some(snap);
        }
        if let Ok(items) = store.list_hitl_items(Some(&run_id)) {
            // Keep selection in range
            let old_len = self.hitl_items.len();
            self.hitl_items = items;
            if old_len == 0 && !self.hitl_items.is_empty() {
                self.hitl_state.select(Some(0));
            }
        }
        self.refresh_artifacts();
        self.refresh_log();
    }

    fn refresh_artifacts(&mut self) {
        let mut files: Vec<PathBuf> = Vec::new();
        for dir_name in &["artifacts", "go_src"] {
            let dir = self.output_dir.join(dir_name);
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_file() {
                        files.push(p);
                    }
                }
            }
        }
        files.sort();
        let had_none = self.artifact_files.is_empty();
        self.artifact_files = files;
        if had_none && !self.artifact_files.is_empty() {
            self.artifact_list_state.select(Some(0));
        }
    }

    fn refresh_log(&mut self) {
        let log_path = self.output_dir.join("agent.log");
        if let Ok(content) = std::fs::read_to_string(&log_path) {
            self.log_lines = content.lines().map(|l| l.to_owned()).collect();
            // Auto-scroll to bottom
            self.log_scroll = self.log_lines.len().saturating_sub(1) as u16;
        }
    }

    // ── Navigation helpers ────────────────────────────────────────────────────

    fn list_up(state: &mut ListState, len: usize) {
        if len == 0 {
            return;
        }
        let i = state.selected().unwrap_or(0);
        state.select(Some(if i == 0 { len - 1 } else { i - 1 }));
    }

    fn list_down(state: &mut ListState, len: usize) {
        if len == 0 {
            return;
        }
        let i = state.selected().unwrap_or(0);
        state.select(Some((i + 1) % len));
    }

    fn table_up(state: &mut TableState, len: usize) {
        if len == 0 {
            return;
        }
        let i = state.selected().unwrap_or(0);
        state.select(Some(if i == 0 { len - 1 } else { i - 1 }));
    }

    fn table_down(state: &mut TableState, len: usize) {
        if len == 0 {
            return;
        }
        let i = state.selected().unwrap_or(0);
        state.select(Some((i + 1) % len));
    }

    // ── Gate results for selected DAG node ───────────────────────────────────

    fn selected_node_id(&self) -> Option<String> {
        let snap = self.snapshot.as_ref()?;
        let idx = self.dag_state.selected()?;
        snap.node_states.get(idx).map(|n| n.node_id.0.clone())
    }

    fn gates_for_selected_node(&self) -> Vec<&GateRunState> {
        let snap = match &self.snapshot {
            Some(s) => s,
            None => return vec![],
        };
        let node_id = match self.selected_node_id() {
            Some(id) => id,
            None => return vec![],
        };
        // Gates are named like "gate.<node_phase>.<check>"; match by node_id substring
        snap.gate_states
            .iter()
            .filter(|g| g.gate_id.0.contains(node_id.as_str()))
            .collect()
    }

    // ── Artifact content loading ──────────────────────────────────────────────

    fn load_artifact_content(&mut self) {
        let idx = match self.artifact_list_state.selected() {
            Some(i) => i,
            None => return,
        };
        let path = match self.artifact_files.get(idx) {
            Some(p) => p.clone(),
            None => return,
        };
        self.artifact_content = std::fs::read_to_string(&path).ok();
        self.artifact_scroll = 0;
    }

    // ── HITL resolution ───────────────────────────────────────────────────────

    fn hitl_resolve(&mut self, decision: ReviewDecision) {
        let idx = match self.hitl_state.selected() {
            Some(i) => i,
            None => return,
        };
        let item = match self.hitl_items.get(idx) {
            Some(i) => i,
            None => return,
        };
        if item.status != "Pending" {
            self.set_status("Item is already resolved".to_owned());
            return;
        }
        let item_id = item.item_id.clone();
        let rationale: Option<String> = if self.hitl_rationale.is_empty() {
            None
        } else {
            Some(self.hitl_rationale.clone())
        };
        let store = match SqliteRunStore::open(&self.db_path) {
            Ok(s) => s,
            Err(e) => {
                self.set_status(format!("DB error: {}", e));
                return;
            }
        };
        match store.resolve_hitl_item(&item_id, &decision, rationale.as_deref()) {
            Ok(_) => {
                let dec_label = match &decision {
                    ReviewDecision::Approved => "Approved",
                    ReviewDecision::Rejected => "Rejected",
                    ReviewDecision::Retry => "Retry",
                    ReviewDecision::Exclude { .. } => "Excluded",
                };
                self.set_status(format!("{} → {}", item_id, dec_label));
                self.hitl_rationale.clear();
                self.hitl_pending_decision = None;
                self.refresh();
            }
            Err(e) => self.set_status(format!("Resolve error: {}", e)),
        }
    }

    // ── Status flash ─────────────────────────────────────────────────────────

    fn set_status(&mut self, msg: String) {
        self.status_msg = Some((msg, Instant::now()));
    }
}

// ── Event handling ────────────────────────────────────────────────────────────

fn handle_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> bool {
    // HITL rationale input mode
    if app.hitl_input_mode {
        match code {
            KeyCode::Esc => {
                app.hitl_input_mode = false;
                app.hitl_pending_decision = None;
                app.hitl_rationale.clear();
            }
            KeyCode::Enter => {
                if let Some(decision) = app.hitl_pending_decision.take() {
                    app.hitl_input_mode = false;
                    app.hitl_resolve(decision);
                }
            }
            KeyCode::Char(c) => {
                app.hitl_rationale.push(c);
            }
            KeyCode::Backspace => {
                app.hitl_rationale.pop();
            }
            _ => {}
        }
        return false;
    }

    // Global quit
    if code == KeyCode::Char('q')
        || (code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL))
    {
        return true; // signal exit
    }

    // Tab switching
    match code {
        KeyCode::Tab => app.active_tab = app.active_tab.next(),
        KeyCode::BackTab => app.active_tab = app.active_tab.prev(),
        KeyCode::Char('d') => app.active_tab = Tab::Dag,
        KeyCode::Char('g') => app.active_tab = Tab::Gates,
        KeyCode::Char('h') => app.active_tab = Tab::Hitl,
        KeyCode::Char('f') => app.active_tab = Tab::Artifacts,
        KeyCode::Char('l') => app.active_tab = Tab::Log,
        _ => {}
    }

    // Per-tab bindings
    match app.active_tab {
        Tab::Dag => match code {
            KeyCode::Up | KeyCode::Char('k') => {
                let len = app.snapshot.as_ref().map_or(0, |s| s.node_states.len());
                App::list_up(&mut app.dag_state, len);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = app.snapshot.as_ref().map_or(0, |s| s.node_states.len());
                App::list_down(&mut app.dag_state, len);
            }
            _ => {}
        },
        Tab::Gates => match code {
            KeyCode::Up | KeyCode::Char('k') => {
                let len = app.gates_for_selected_node().len();
                App::table_up(&mut app.gate_state, len);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = app.gates_for_selected_node().len();
                App::table_down(&mut app.gate_state, len);
            }
            _ => {}
        },
        Tab::Hitl => match code {
            KeyCode::Up | KeyCode::Char('k') => {
                App::list_up(&mut app.hitl_state, app.hitl_items.len());
            }
            KeyCode::Down | KeyCode::Char('j') => {
                App::list_down(&mut app.hitl_state, app.hitl_items.len());
            }
            KeyCode::Char('a') => {
                app.hitl_input_mode = true;
                app.hitl_pending_decision = Some(ReviewDecision::Approved);
                app.set_status("Rationale (Enter to confirm, Esc cancel):".to_owned());
            }
            KeyCode::Char('r') => {
                app.hitl_input_mode = true;
                app.hitl_pending_decision = Some(ReviewDecision::Retry);
                app.set_status("Rationale (Enter to confirm, Esc cancel):".to_owned());
            }
            KeyCode::Char('x') => {
                app.hitl_input_mode = true;
                app.hitl_pending_decision = Some(ReviewDecision::Rejected);
                app.set_status("Rationale (Enter to confirm, Esc cancel):".to_owned());
            }
            _ => {}
        },
        Tab::Artifacts => {
            if app.artifact_content.is_some() {
                // Viewer is open — scroll or close
                match code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        app.artifact_scroll = app.artifact_scroll.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        app.artifact_scroll = app.artifact_scroll.saturating_add(1);
                    }
                    KeyCode::Esc => {
                        app.artifact_content = None;
                    }
                    _ => {}
                }
            } else {
                match code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        App::list_up(&mut app.artifact_list_state, app.artifact_files.len());
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        App::list_down(&mut app.artifact_list_state, app.artifact_files.len());
                    }
                    KeyCode::Enter => {
                        app.load_artifact_content();
                    }
                    _ => {}
                }
            }
        }
        Tab::Log => match code {
            KeyCode::Up | KeyCode::Char('k') => {
                app.log_scroll = app.log_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.log_scroll = app.log_scroll.saturating_add(1);
            }
            KeyCode::End => {
                app.log_scroll = app.log_lines.len().saturating_sub(1) as u16;
            }
            KeyCode::Home => {
                app.log_scroll = 0;
            }
            _ => {}
        },
    }

    false
}

// ── Rendering ─────────────────────────────────────────────────────────────────

fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // tab bar
            Constraint::Min(0),    // main content
            Constraint::Length(1), // key hints
        ])
        .split(area);

    // Tab bar
    let tab_titles: Vec<Line> = Tab::titles()
        .iter()
        .map(|t| Line::from(Span::raw(*t)))
        .collect();
    let run_label = app
        .run_id
        .as_deref()
        .unwrap_or("(no run)");
    let tabs = Tabs::new(tab_titles)
        .select(app.active_tab.index())
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" verigate watch  run: {} ", run_label)),
        )
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
        .divider("|");
    f.render_widget(tabs, chunks[0]);

    // Main content
    match app.active_tab {
        Tab::Dag => draw_dag(f, app, chunks[1]),
        Tab::Gates => draw_gates(f, app, chunks[1]),
        Tab::Hitl => draw_hitl(f, app, chunks[1]),
        Tab::Artifacts => draw_artifacts(f, app, chunks[1]),
        Tab::Log => draw_log(f, app, chunks[1]),
    }

    // Key hints / status bar
    let hints = if app.hitl_input_mode {
        format!("Rationale: {}█  Enter=confirm  Esc=cancel", app.hitl_rationale)
    } else {
        let base = "Tab=next  q=quit  ↑↓/jk=nav";
        let extra = match app.active_tab {
            Tab::Dag => "  d/g/h/f/l=tabs",
            Tab::Gates => "  d/g/h/f/l=tabs",
            Tab::Hitl => "  a=approve  r=retry  x=reject  d/g/h/f/l=tabs",
            Tab::Artifacts => "  Enter=open  Esc=close  d/g/h/f/l=tabs",
            Tab::Log => "  Home/End=scroll  d/g/h/f/l=tabs",
        };
        // Flash status if recent
        if let Some((msg, t)) = &app.status_msg {
            if t.elapsed() < Duration::from_secs(5) {
                format!("  {}", msg)
            } else {
                format!("{}{}", base, extra)
            }
        } else {
            format!("{}{}", base, extra)
        }
    };
    let status_bar = Paragraph::new(hints).style(Style::default().fg(Color::DarkGray));
    f.render_widget(status_bar, chunks[2]);
}

// ── DAG panel (VG-057) ────────────────────────────────────────────────────────

fn draw_dag(f: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" DAG — Node Execution Status ");

    let inner = block.inner(area);
    f.render_widget(block, area);

    let nodes = match &app.snapshot {
        Some(snap) => &snap.node_states,
        None => {
            let msg = Paragraph::new("No run data. Is the run_id correct and has the run started?")
                .style(Style::default().fg(Color::DarkGray));
            f.render_widget(msg, inner);
            return;
        }
    };

    let items: Vec<ListItem> = nodes
        .iter()
        .map(|n| {
            let (status_str, color) = node_status_display(n.status);
            let hash_snippet = n
                .output_hash
                .as_deref()
                .map(|h| format!(" [{}]", &h[..h.len().min(8)]))
                .unwrap_or_default();
            let line = Line::from(vec![
                Span::styled(
                    format!(" {:20} ", n.node_id.0),
                    Style::default().fg(Color::White),
                ),
                Span::styled(
                    format!("{:12}", status_str),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(hash_snippet, Style::default().fg(Color::DarkGray)),
            ]);
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    f.render_stateful_widget(list, inner, &mut app.dag_state);
}

fn node_status_display(status: NodeExecutionStatus) -> (&'static str, Color) {
    match status {
        NodeExecutionStatus::Pending => ("Pending", Color::Gray),
        NodeExecutionStatus::Ready => ("Ready", Color::Cyan),
        NodeExecutionStatus::Running => ("Running", Color::Yellow),
        NodeExecutionStatus::Succeeded => ("Succeeded", Color::Green),
        NodeExecutionStatus::Failed => ("Failed", Color::Red),
        NodeExecutionStatus::Skipped => ("Skipped", Color::DarkGray),
        NodeExecutionStatus::Cancelled => ("Cancelled", Color::Magenta),
    }
}

// ── Gate results panel (VG-058) ───────────────────────────────────────────────

fn draw_gates(f: &mut Frame, app: &mut App, area: Rect) {
    let node_label = app
        .selected_node_id()
        .unwrap_or_else(|| "(select a node in DAG tab)".to_owned());
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" Gate Results — {} ", node_label));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let gates = app.gates_for_selected_node();
    if gates.is_empty() {
        let msg = Paragraph::new("No gate results for this node.")
            .style(Style::default().fg(Color::DarkGray));
        f.render_widget(msg, inner);
        return;
    }

    let header = Row::new(vec![
        Cell::from("Gate ID").style(Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)),
        Cell::from("Status").style(Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)),
        Cell::from("Message").style(Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)),
    ]);

    let rows: Vec<Row> = gates
        .iter()
        .map(|g| {
            let (status_str, color) = gate_status_display(g.status);
            Row::new(vec![
                Cell::from(g.gate_id.0.clone()),
                Cell::from(status_str).style(Style::default().fg(color).add_modifier(Modifier::BOLD)),
                Cell::from(g.message.clone().unwrap_or_default()),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(40),
        Constraint::Length(12),
        Constraint::Min(20),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .row_highlight_style(Style::default().bg(Color::DarkGray));

    f.render_stateful_widget(table, inner, &mut app.gate_state);
}

fn gate_status_display(status: GateStatus) -> (&'static str, Color) {
    match status {
        GateStatus::Passed => ("Passed", Color::Green),
        GateStatus::Warning => ("Warning", Color::Yellow),
        GateStatus::Failed => ("Failed", Color::Red),
        GateStatus::Pending => ("Pending", Color::Gray),
    }
}

// ── HITL queue panel (VG-059) ─────────────────────────────────────────────────

fn draw_hitl(f: &mut Frame, app: &mut App, area: Rect) {
    let pending = app.hitl_items.iter().filter(|i| i.status == "Pending").count();
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" HITL Queue — {} pending ", pending));

    let inner = block.inner(area);
    f.render_widget(block, area);

    // Split: list on top, rationale input at bottom when in input mode
    let chunks = if app.hitl_input_mode {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(3)])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1)])
            .split(inner)
    };

    if app.hitl_items.is_empty() {
        let msg = Paragraph::new("No HITL items in queue.")
            .style(Style::default().fg(Color::DarkGray));
        f.render_widget(msg, chunks[0]);
    } else {
        let items: Vec<ListItem> = app
            .hitl_items
            .iter()
            .map(|item| {
                let color = if item.status == "Pending" {
                    Color::Yellow
                } else {
                    Color::DarkGray
                };
                let decision_str = item
                    .decision_json
                    .as_deref()
                    .map(|d| format!(" → {}", d))
                    .unwrap_or_default();
                let line = Line::from(vec![
                    Span::styled(
                        format!("[{}] ", item.status),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        item.item_id.clone(),
                        Style::default().fg(Color::White),
                    ),
                    Span::styled(
                        format!("  {}{}", truncate(&item.reason_json, 50), decision_str),
                        Style::default().fg(Color::Gray),
                    ),
                ]);
                ListItem::new(line)
            })
            .collect();

        let list = List::new(items)
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        f.render_stateful_widget(list, chunks[0], &mut app.hitl_state);
    }

    // Rationale input field
    if app.hitl_input_mode {
        let decision_label = match &app.hitl_pending_decision {
            Some(ReviewDecision::Approved) => "Approve",
            Some(ReviewDecision::Rejected) => "Reject",
            Some(ReviewDecision::Retry) => "Retry",
            Some(ReviewDecision::Exclude { .. }) => "Exclude",
            None => "?",
        };
        let input_block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" Rationale for {} (optional) ", decision_label));
        let input_inner = input_block.inner(chunks[chunks.len() - 1]);
        f.render_widget(input_block, chunks[chunks.len() - 1]);
        let input_text = Paragraph::new(format!("{}█", app.hitl_rationale));
        f.render_widget(input_text, input_inner);
    }
}

// ── Artifact browser panel (VG-060) ──────────────────────────────────────────

fn draw_artifacts(f: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Artifact Browser — artifacts/ and go_src/ ");

    let inner = block.inner(area);
    f.render_widget(block, area);

    if app.artifact_content.is_some() {
        // Full-width file viewer
        draw_artifact_viewer(f, app, inner);
    } else {
        // File list
        draw_artifact_list(f, app, inner);
    }
}

fn draw_artifact_list(f: &mut Frame, app: &mut App, area: Rect) {
    if app.artifact_files.is_empty() {
        let msg = Paragraph::new(
            "No artifacts found.\nRun `verigate run --source <dir>` first, or check --output path.",
        )
        .style(Style::default().fg(Color::DarkGray))
        .wrap(Wrap { trim: true });
        f.render_widget(msg, area);
        return;
    }

    let items: Vec<ListItem> = app
        .artifact_files
        .iter()
        .map(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            let dir = p
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let line = Line::from(vec![
                Span::styled(format!("{}/", dir), Style::default().fg(Color::DarkGray)),
                Span::styled(name, Style::default().fg(Color::White)),
            ]);
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut app.artifact_list_state);
}

fn draw_artifact_viewer(f: &mut Frame, app: &App, area: Rect) {
    let idx = app.artifact_list_state.selected().unwrap_or(0);
    let name = app
        .artifact_files
        .get(idx)
        .and_then(|p| p.to_str())
        .unwrap_or("?");
    let content = app.artifact_content.as_deref().unwrap_or("");

    let viewer = Paragraph::new(content)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {} ", name)),
        )
        .wrap(Wrap { trim: false })
        .scroll((app.artifact_scroll, 0));
    f.render_widget(viewer, area);
}

// ── Log stream panel (VG-061) ─────────────────────────────────────────────────

fn draw_log(f: &mut Frame, app: &App, area: Rect) {
    let log_path = app.output_dir.join("agent.log");
    let title = format!(" Log Stream — {} ", log_path.display());
    let block = Block::default().borders(Borders::ALL).title(title);
    let inner = block.inner(area);
    f.render_widget(block, area);

    if app.log_lines.is_empty() {
        let msg = Paragraph::new("No log output yet. Agent writes to agent.log in the output dir.")
            .style(Style::default().fg(Color::DarkGray))
            .wrap(Wrap { trim: true });
        f.render_widget(msg, inner);
        return;
    }

    // Show lines with phase-label coloring
    let items: Vec<ListItem> = app
        .log_lines
        .iter()
        .map(|line| {
            let color = if line.contains("[mapping]") || line.contains("[discovery]") {
                Color::Cyan
            } else if line.contains("[restructure]") || line.contains("[module_transform]") {
                Color::Blue
            } else if line.contains("[integration]") || line.contains("[parity]") {
                Color::Magenta
            } else if line.contains("error") || line.contains("Error") || line.contains("FAILED") {
                Color::Red
            } else if line.contains("warning") || line.contains("Warning") {
                Color::Yellow
            } else {
                Color::Gray
            };
            ListItem::new(Line::from(Span::styled(line.clone(), Style::default().fg(color))))
        })
        .collect();

    // Use scroll offset: show lines starting at log_scroll
    let scroll = app.log_scroll as usize;
    let visible: Vec<ListItem> = items
        .into_iter()
        .skip(scroll)
        .collect();

    let list = List::new(visible);
    f.render_widget(list, inner);
}

// ── Utilities ─────────────────────────────────────────────────────────────────

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        format!("{}…", &s[..max])
    }
}

// ── Entry point ───────────────────────────────────────────────────────────────

/// Launch the TUI. Runs until the user presses `q` or `Ctrl-C`.
pub fn run_tui(
    db_path: &str,
    run_id: Option<String>,
    output_dir: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    // Terminal setup
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(db_path.to_owned(), run_id, output_dir);
    app.refresh();

    let tick_rate = Duration::from_millis(500);
    let refresh_rate = Duration::from_secs(1);

    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        loop {
            terminal.draw(|f| draw(f, &mut app))?;

            // Auto-refresh from DB
            if app.last_refresh.elapsed() >= refresh_rate {
                app.refresh();
            }

            // Poll for input
            if event::poll(tick_rate)? {
                if let Event::Key(key) = event::read()? {
                    let exit = handle_key(&mut app, key.code, key.modifiers);
                    if exit {
                        break;
                    }
                }
            }
        }
        Ok(())
    })();

    // Always restore terminal
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    result
}
