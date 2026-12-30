//! The pure application state of the real TUI shell — plan item T9 (D27):
//! what the user has typed, what the user has seen, and how one key press
//! changes that state.
//!
//! This module is the TUI's headless half, the twin of [`crate::model`]'s
//! role for the REPL: [`TuiApp`] holds ONLY state — the input line (a char
//! array plus a cursor index), the log, the mode — and decides what each key
//! press DOES. It imports no terminal-event crate and reaches for no streams:
//! the binary (`main`) translates the concrete key events of the terminal
//! crate into [`KeyInfo`] values, feeds them to [`TuiApp::handle_key`], and
//! hands the [`Control`] answer to its event loop; the rendering is the pure
//! [`TuiApp::draw`], which takes a ratatui `Frame` and renders two panes —
//! the scrollable log and the `phin>` input line. That split is what lets
//! `tests/app_purity.rs` gate the module's headlessness (the mirror of the
//! GUI's `model_headless` gate) and lets [`TuiApp::draw`] be asserted against
//! ratatui's `TestBackend` right in this module's own tests.
//!
//! The commands themselves are NOT re-implemented here: every flushed input
//! line goes through the SAME [`crate::model::SessionModel`] the REPL uses
//! (D9 stays pinned there: the local `quit`/`exit` end the interface and
//! NEVER send `shutdown`), through the SAME [`crate::model::CommandRunner`]
//! seam, and the drained `out` of the model becomes the log.
//!
//! T4 (issue #21) splits what was one blocking `run` into the LIVE seam:
//! Enter (or a screen action) STARTS a command through
//! [`crate::model::CommandRunner::start`] and records the busy state — the
//! key handler NEVER blocks — while the binary's event loop drains
//! [`CommandRunner::poll`] and feeds [`TuiApp::apply_activity`], whose
//! entries land in the very same log the blocking REPL produces. While a
//! command runs the prompt log carries a transient `working…` row (spinner
//! turning on every activity and every poll timeout of the binary,
//! [`TuiApp::note_tick`]) and the assign screen's status row names it; new
//! submits are IGNORED (the pinned choice: no cancel exists), the local ends
//! and the assign screen's leave keys still work. The worker thread, the
//! channel and the socket stay the binary's — this module sees a plain
//! trait, no threads, no timer (the purity gate holds).
//!
//! T10 (D20) adds the category-assignment screen: the token
//! `assign-categories` is intercepted LOCALLY (through
//! [`crate::model::local_screen_command`, exactly like `quit`/`exit`, BEFORE
//! the verb table can refuse it — it is no wire command), the screen is
//! [`AssignScreen`], a pure state machine whose keys answer with
//! [`ScreenAction`]s the app runs through the SAME [`CommandRunner`] seam —
//! `add-category` BEFORE `set-category`, reason `"user"` (D12), and a
//! RE-FETCH of both listings after every mutation and on every open — and
//! [`TuiApp::draw`] shows its three regions (entry list, entry detail,
//! category list plus the optional new-name input) instead of the prompt
//! panes.
//!
//! T3 (issue #22) adds the progress gauge: the live path of
//! [`TuiApp::apply_activity`] keeps the latest `progress` frame as
//! [`TuiApp::progress`] INSTEAD of rendering it into the log (the D2-A
//! trim), [`TuiApp::draw`] shows it as ONE gauge row between the log and
//! the input line labeled with the shared CLI renderer
//! (`cli::render::render_progress` — no line shape re-implemented here,
//! D3-A), and the assign screen's busy status row appends the same
//! fraction (D4-A). The REPL fallback ([`crate::model::SessionModel`])
//! keeps rendering progress lines: the trim is the live path's only.

use crate::model::Activity;
use crate::model::CommandRunner;
use crate::model::LineDisposition;
use crate::model::ScreenCommand;
use crate::model::SessionModel;
use crate::model::local_screen_command;
use crate::model::split_words;
use core::domain::money;
use core::domain::result::Cell;
use core::domain::result::Table;
use proto::command::Command;
use proto::event::Event;
use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::text::Text;
use ratatui::widgets::Gauge;
use ratatui::widgets::Paragraph;

/// What a key press left the event loop with to do: keep running, or end the
/// interface (the local `quit`/`exit`, or Ctrl-C / Ctrl-D on an empty input
/// line). Ending the TUI NEVER sends `shutdown` (D9) — that is exactly the
/// command [`SessionModel::handle_line`] never runs for a local end.
#[derive(Debug, PartialEq, Eq)]
pub enum Control {
    /// Keep the event loop running.
    Continue,
    /// End the interface; the caller unwinds raw mode / alternate screen.
    Break,
}

/// The key facts [`TuiApp`] cares about, in the app's OWN vocabulary: the
/// binary translates the concrete key events of the terminal crate into
/// these, so THIS module imports nothing from that crate (the purity gate
/// pins it). Any key the app does not know arrives as [`KeyInfo::Other`] and
/// changes nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyInfo {
    /// A printable character: inserted at the cursor.
    Char(char),
    /// Enter (Return): flushes the input line into the model.
    Enter,
    /// Backspace: removes the character left of the cursor.
    Backspace,
    /// Delete: removes the character at the cursor.
    Delete,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home: cursor to the start of the line.
    Home,
    /// End: cursor to the end of the line.
    End,
    /// Arrow up (T10): move the pick one row up in the focused list.
    Up,
    /// Arrow down (T10): move the pick one row down in the focused list.
    Down,
    /// PageUp: scroll the log one page up.
    PageUp,
    /// PageDown: scroll the log one page down.
    PageDown,
    /// Tab: switch the focused list on the assign screen (T10).
    Tab,
    /// Ctrl-C: with empty input, end the interface; with input, clear it.
    CtrlC,
    /// Ctrl-D: with empty input, end the interface; with input, clear it.
    CtrlD,
    /// Escape (T10): in the assign screen it leaves the screen (or closes the
    /// new-name input); at the prompt line it changes nothing.
    Escape,
    /// Any other key: no change.
    Other,
}

/// Which screen the app shows: [`Mode::Prompt`] is the log plus the input
/// line of T9, [`Mode::Assign`] the category-assignment screen of T10 (D20).
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    /// The one mode of T9: the input line below the log.
    Prompt,
    /// The category-assignment screen of T10: the state machine's own keys
    /// answer [`ScreenAction`]s, and `Esc` / `q` leave back to
    /// [`Mode::Prompt`], never ending the interface.
    Assign(AssignScreen),
}

/// The latest-phase fraction of the in-flight command (T3, issue #22): the
/// most recent `progress` frame AS THE WIRE CARRIED IT — the wire carries no
/// phase identity, so "latest phase" IS the most recent frame. The shape
/// mirrors the GUI's `ProgressSnapshot` (a separate crate-local type: `gui`
/// is not a `tui` dependency); the view clamps `done` when it draws (the raw
/// counters may exceed `total` or be negative — the model stores and never
/// panics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressState {
    /// The command the frame names, as the wire's `cmd` carried it.
    pub cmd: String,
    /// Items done, raw — may exceed `total` or be negative (the view clamps;
    /// the model stores and never panics).
    pub done: i64,
    /// Items promised, raw; a frame with `total <= 0` is indeterminate and
    /// leaves [`TuiApp::progress`] `None` instead.
    pub total: i64,
    /// The file currently worked on, when the frame carries one.
    pub file: Option<String>,
    /// What `done`/`total` count (`Some("bytes")` for a byte-counted phase),
    /// exactly as the wire delivered it.
    pub unit: Option<String>,
}

/// The state of the TUI: the log shown, the input line with its cursor, and
/// the mode. No streams, no terminal crate, no sockets — see the module's
/// purity gate.
#[derive(Debug)]
pub struct TuiApp {
    /// The input line, as characters, with the cursor BETWEEN them (index
    /// into `input`, `input.len()` meaning "after the last character").
    pub input: Vec<char>,
    /// The cursor index into `input`.
    pub cursor: usize,
    /// Everything the interface has shown, oldest first, ONE entry per
    /// `SessionModel::out` entry (a multi-line entry stays one entry and is
    /// split into display rows only when drawn). The log is capped at
    /// [`LOG_MAX_LINES`] entries, oldest dropped.
    pub log: Vec<String>,
    /// The screen mode: [`Mode::Prompt`] of T9 or [`Mode::Assign`] of T10.
    pub mode: Mode,
    /// The rows a [`KeyInfo::PageUp`] / [`KeyInfo::PageDown`] scrolls by:
    /// the log-pane height the binary knows (terminal height minus the
    /// input row). `draw` never needs it; the scroll keys do.
    pub page_height: usize,
    /// How many rows the log is scrolled BACK from its bottom. `0` means
    /// "stuck to the bottom" (the smart scroll: new entries keep the bottom
    /// view while this is `0`, and a scrolled-back reader is not yanked).
    scrollback: usize,
    /// A command started through the [`CommandRunner`] seam is RUNNING (T4,
    /// the live state): while set, the prompt log carries a `working…` row,
    /// the assign screen's status row names it, and new submits are ignored
    /// (the pinned choice of T4: no cancel exists). The binary clears it on
    /// the command's [`Activity::Outcome`] through [`TuiApp::apply_activity`].
    pub busy: bool,
    /// The kind of the in-flight command, [`None`] while idle: decides what
    /// the arriving events mean to the fold ( [`CommandKind`]).
    in_flight: Option<CommandKind>,
    /// The verb the `working…` row names: the first word of a prompt line,
    /// the listing/mutation name on the assign screen.
    busy_verb: String,
    /// The step of the [`SPINNER_GLYPHS`] rotation: every activity and every
    /// poll timeout of the binary turns it (event-driven, no timer).
    spinner: usize,
    /// The latest-phase fraction of the in-flight command (T3, issue #22):
    /// the most recent `progress` frame, [`None`] until one arrives and
    /// cleared on EVERY outcome. The prompt draws its gauge row from this
    /// snapshot (one row between the log and the input), the assign screen's
    /// busy status row appends the fraction; progress frames NEVER reach the
    /// log on the live path (the D2-A trim — this snapshot is the fraction's
    /// carrier).
    pub progress: Option<ProgressState>,
    /// The commands the assign screen asked for and that have not run yet
    /// (T4): started ONE AT A TIME in order, never two at once.
    pending: std::collections::VecDeque<QueuedCommand>,
    /// The rows staged by an in-flight `list-unclassified` fetch (the whole
    /// listing rides its terminal `result` event), [`None`] between fetches.
    staged_entries: Option<Vec<UnclassifiedRow>>,
    /// The rows staged by an in-flight `list-categories` fetch, [`None`]
    /// between fetches.
    staged_categories: Option<Vec<CategoryRow>>,
}

/// The hard cap of [`TuiApp::log`]: at most this many entries are kept, the
/// oldest dropped when a new entry pushes past it (the edge case of T9:
/// "huge logs — cap at 10k lines, drop oldest"). A session of a few tens of
/// thousands of event lines is a scrollback viewer's problem, not a memory
/// problem; the boundary is this constant.
pub const LOG_MAX_LINES: usize = 10_000;

/// The prompt prefix of the input row (plus one space): what the user types
/// after.
pub const PROMPT: &str = "phin> ";

/// The fixed D12 reason of every `set-category` the assign screen sends (the
/// private [`cli::args`] constant of the CLI prompt spells the same word).
pub const REASON_USER: &str = "user";

/// Which list the arrow keys and the pick move on the assign screen (T10):
/// the entries, the categories, or the new-category name input.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Focus {
    /// The unclassified-entry list.
    EntryList,
    /// The existing-category list.
    CategoryList,
    /// The new-category name input (open only while [`AssignScreen`] holds a
    /// `name_input`).
    NameInput,
}

/// One unclassified entry, as the daemon's `unclassified` table lists it (T6):
/// every column of the pinned header, `amount` in the minor units of
/// [`core::domain::result`], NEVER a re-read of formatted text.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct UnclassifiedRow {
    pub id: String,
    pub date: String,
    pub amount: i64,
    pub currency: String,
    pub description: String,
    pub counterparty: String,
}

/// One category of the tree, as the wire wants it: `parent:name` when the
/// parent row is there, the BARE NAME when it is not (the `set-category`
/// spelling of the `list-categories` rows, T6).
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct CategoryRow {
    pub path: String,
}

/// What one key press on the assign screen leaves for the app to RUN (T10):
/// the mutations are plain commands, the ordering rule of T6/T8 pinned —
/// `AddCategoryNew` chains `add-category` BEFORE `set-category` (the add
/// refused still attempts the set), and every mutation is followed by
/// `Refresh`: the listing is re-fetched, the stale list never shown.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum ScreenAction {
    /// The picked entry goes on the picked (existing) category.
    SetCategory { entry_id: String, category: String },
    /// The picked entry goes on a NEW category — `add-category` with this
    /// `name` (no parent), then `set-category` to it (the pinned order).
    AddCategoryNew { entry_id: String, name: String },
    /// Re-fetch both listings and replace the screen's rows.
    Refresh,
}

/// One screen command in the app's queue (T4): the command, what its events
/// mean to the fold ( [`CommandKind`]), and the verb the `working…` row
/// names while it runs.
#[derive(Debug)]
struct QueuedCommand {
    command: Command,
    kind: CommandKind,
    verb: String,
}

/// What the events of an in-flight command mean to the fold: every event
/// renders (a prompt line, a screen mutation — the terminal `result`
/// included, exactly the REPL's shape), or the terminal `result` payload is
/// a listing the assign screen asked for and STAGES (the screen re-ingests
/// on the command's outcome).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    /// Render every event as a log entry.
    RenderAll,
    /// Stage the `unclassified` table of the `result` for the assign screen.
    FetchEntries,
    /// Stage the `categories` table of the `result` for the assign screen.
    FetchCategories,
}

/// The glyph the `working…` row turns with (T4): event-driven, every
/// activity and every poll timeout of the binary turns it one step.
pub const SPINNER_GLYPHS: [char; 4] = ['|', '/', '-', '\\'];

/// The category-assignment screen of T10 (D20): the two listings the last
/// fetch listed, the picked row of each, which list the arrows move, the
/// optional new-category name input, and the busy mirror of the app's live
/// state (T4: the status row says `working…` while a screen command runs and
/// the keys answer nothing). [`AssignScreen::handle`] is the PURE state
/// machine: one key press answers the [`ScreenAction`]s it means; the app
/// runs them through the [`CommandRunner`] seam one at a time and re-fetches.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct AssignScreen {
    pub entries: Vec<UnclassifiedRow>,
    pub categories: Vec<CategoryRow>,
    pub entry_idx: usize,
    pub cat_idx: usize,
    pub focus: Focus,
    pub name_input: Option<Vec<char>>,
    /// The mirror of [`TuiApp::busy`] while this screen is shown (T4): set
    /// and cleared by the app, read by the status row of [`AssignScreen::draw`].
    pub busy: bool,
}

impl AssignScreen {
    /// The screen as freshly opened: the picked entry and category are the
    /// first rows, the entry list is in focus, no name input is open.
    pub fn new(entries: Vec<UnclassifiedRow>, categories: Vec<CategoryRow>) -> AssignScreen {
        return AssignScreen {
            entries: entries,
            categories: categories,
            entry_idx: 0,
            cat_idx: 0,
            focus: Focus::EntryList,
            name_input: None,
            busy: false,
        };
    }

    /// One key press on the screen, PURE: the arrows move within the focused
    /// list (the indices never leave the lists they index), `Tab` switches
    /// focus, `Enter` picks (entry list → category list, category list →
    /// [`ScreenAction::SetCategory`]), `n` opens the name input, `Enter` in
    /// the input emits [`ScreenAction::AddCategoryNew`] with the typed name
    /// (the EMPTY name emits NO command, the GUI T7 rule), `Esc` in the input
    /// closes it. Leaving the screen (`Esc`/`q` outside the input) is the
    /// APP's doing — it owns the [`Mode`] — so `handle` answers nothing for
    /// those keys.
    pub fn handle(&mut self, key: KeyInfo) -> Vec<ScreenAction> {
        if self.focus == Focus::NameInput {
            return self.handle_name_key(key);
        }
        let on_entries = self.focus == Focus::EntryList;
        match key {
            KeyInfo::Up => {
                if on_entries {
                    self.entry_idx = self.entry_idx.saturating_sub(1);
                } else {
                    self.cat_idx = self.cat_idx.saturating_sub(1);
                }
            }
            KeyInfo::Down => {
                if on_entries {
                    if let Some(last) = self.entries.len().checked_sub(1) {
                        self.entry_idx = (self.entry_idx + 1).min(last);
                    }
                } else if let Some(last) = self.categories.len().checked_sub(1) {
                    self.cat_idx = (self.cat_idx + 1).min(last);
                }
            }
            KeyInfo::Tab => {
                self.focus = if on_entries {
                    Focus::CategoryList
                } else {
                    Focus::EntryList
                };
            }
            KeyInfo::Enter => {
                if on_entries {
                    self.focus = Focus::CategoryList;
                    return Vec::new();
                }
                // The category list: the picked entry goes on the picked
                // category — nothing is picked from an EMPTY list (the edge
                // the clamped indices leave behind).
                if let (Some(entry), Some(category)) = (
                    self.entries.get(self.entry_idx),
                    self.categories.get(self.cat_idx),
                ) {
                    return vec![
                        ScreenAction::SetCategory {
                            entry_id: entry.id.clone(),
                            category: category.path.clone(),
                        },
                        ScreenAction::Refresh,
                    ];
                }
            }
            KeyInfo::Char('n') => {
                self.open_name_input();
            }
            _other => {}
        }
        return Vec::new();
    }

    /// Replace the two listings after a refresh (or an open fetch) and CLAMP
    /// the picked indices into the new lists: the picked entry vanishing
    /// leaves the pick on the row that took its place, an empty list sends
    /// the pick back to index 0 (the row that does not exist — the pick
    /// answers nothing).
    pub fn ingest_lists(&mut self, entries: Vec<UnclassifiedRow>, categories: Vec<CategoryRow>) {
        self.ingest_entries(entries);
        self.ingest_categories(categories);
    }

    /// Replace the entry list alone (T4: the two fetches of a refresh complete
    /// on their own outcomes, each ingesting the half it listed) and clamp
    /// the entry pick the same way [`AssignScreen::ingest_lists`] does.
    pub fn ingest_entries(&mut self, entries: Vec<UnclassifiedRow>) {
        self.entries = entries;
        self.entry_idx = self.entry_idx.min(self.entries.len().saturating_sub(1));
    }

    /// Replace the category list alone, clamping the category pick the same
    /// way (see [`AssignScreen::ingest_entries`]).
    pub fn ingest_categories(&mut self, categories: Vec<CategoryRow>) {
        self.categories = categories;
        self.cat_idx = self.cat_idx.min(self.categories.len().saturating_sub(1));
    }

    /// `n`: the name input opens EMPTY at the new-category focus — but only
    /// over an entry to place: an empty entry list has nothing to name.
    fn open_name_input(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.name_input = Some(Vec::new());
        self.focus = Focus::NameInput;
    }

    /// The keys of the OPEN name input: printable characters append, Backspace
    /// erases (the pinned Delete too), `Esc` closes without a command, `Enter`
    /// commits the typed name to [`ScreenAction::AddCategoryNew`] (add before
    /// set, pinned) followed by `Refresh` — and the EMPTY name commits
    /// NOTHING.
    fn handle_name_key(&mut self, key: KeyInfo) -> Vec<ScreenAction> {
        match key {
            KeyInfo::Char(ch) => {
                if let Some(chars) = self.name_input.as_mut() {
                    chars.push(ch);
                }
            }
            KeyInfo::Backspace | KeyInfo::Delete => {
                if let Some(chars) = self.name_input.as_mut() {
                    chars.pop();
                }
            }
            KeyInfo::Escape => {
                self.name_input = None;
                self.focus = Focus::CategoryList;
            }
            KeyInfo::Enter => {
                let name: String = match self.name_input.as_ref() {
                    None => String::new(),
                    Some(chars) => chars.iter().collect(),
                };
                if name.is_empty() {
                    // The empty name names nothing: no command, the input
                    // stays open, exactly the GUI rule of T7.
                    return Vec::new();
                }
                let entry_id = match self.entries.get(self.entry_idx) {
                    None => return Vec::new(),
                    Some(entry) => entry.id.clone(),
                };
                self.name_input = None;
                self.focus = Focus::CategoryList;
                return vec![
                    ScreenAction::AddCategoryNew { entry_id, name },
                    ScreenAction::Refresh,
                ];
            }
            _other => {}
        }
        return Vec::new();
    }

    /// The three regions of the screen: the entry list with the picked row
    /// marked `>`, the picked entry's details on one row, the category list
    /// (plus the optional name-input row below it), and the status row of
    /// key hints. An EMPTY entry list is the screen's `nothing unclassified`
    /// row — the list Enter/Esc leaves from. `progress` is the app's
    /// latest-phase fraction (T3): while a screen command runs, the busy
    /// status row APPENDS the fraction text when it is set (D4-A — no new
    /// row, no layout change here).
    fn draw(&self, frame: &mut Frame, progress: Option<&ProgressState>) {
        let area = frame.area();
        let layout = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(1),
        ]);
        let [entries_area, detail_area, categories_area, status_area] = layout.areas(area);

        // The entry list.
        let mut entry_lines = Vec::<String>::new();
        if self.entries.is_empty() {
            entry_lines.push(String::from("nothing unclassified"));
        }
        for (index, entry) in self.entries.iter().enumerate() {
            let marker = if index == self.entry_idx { ">" } else { " " };
            entry_lines.push(format!(
                "{marker} {} {} {} {}",
                entry.id,
                entry.date,
                money::print_with_currency(entry.amount, &entry.currency),
                entry.counterparty
            ));
        }
        frame.render_widget(Paragraph::new(Text::from_iter(entry_lines)), entries_area);

        // The picked entry's details: date, the money printed by
        // `money::print_with_currency` in the RECORD's currency (never
        // re-read from digits), description, counterparty — the full row the
        // narrow list has no room for.
        let detail = match self.entries.get(self.entry_idx) {
            None => String::from("no entry picked"),
            Some(entry) => format!(
                "{} {} {} {} (id {})",
                entry.date,
                money::print_with_currency(entry.amount, &entry.currency),
                entry.description,
                entry.counterparty,
                entry.id
            ),
        };
        frame.render_widget(Paragraph::new(detail), detail_area);

        // The category list, the picked one marked, the name input below it
        // while it is open.
        let mut category_lines = Vec::<String>::new();
        if self.categories.is_empty() {
            category_lines.push(String::from("no categories listed"));
        }
        for (index, category) in self.categories.iter().enumerate() {
            let marker = if index == self.cat_idx { ">" } else { " " };
            category_lines.push(format!("{marker} {}", category.path));
        }
        if let Some(chars) = self.name_input.as_ref() {
            let typed: String = chars.iter().collect();
            category_lines.push(format!("new category: {typed}"));
        }
        frame.render_widget(
            Paragraph::new(Text::from_iter(category_lines)),
            categories_area,
        );

        // The status row: the key map of the screen, the hints of the FOCUSED
        // half first — while a screen command runs (T4), the row says so and
        // the keys answer nothing anyway.
        let status = if self.busy {
            let mut status = String::from("working… · the screen answers when the command ends");
            // The fraction of the in-flight fetch (T3, D4-A): appended to
            // the busy text, never a row of its own; with no frame held the
            // text stays byte-identical to the busy row alone.
            if let Some(p) = progress {
                let pct = gauge_percent(p.done, p.total);
                status.push_str(&format!(
                    " · {pct}% {}",
                    cli::render::render_progress(&p.cmd, p.done, p.total, &p.file, &p.unit)
                ));
            }
            status
        } else {
            match self.focus {
                Focus::NameInput => String::from(
                    "type the name · enter creates it · esc cancels · tab changes focus",
                ),
                _ => String::from(
                    "up/down move · tab focus · enter pick · n new category · esc back",
                ),
            }
        };
        frame.render_widget(Paragraph::new(status), status_area);

        // The text cursor sits at the end of the open name-input row (the
        // last row of the category pane); the list panes have no cursor.
        if let Some(chars) = self.name_input.as_ref() {
            let column = categories_area.x + ("new category: ".len() + chars.len()) as u16;
            let column = column.min(categories_area.x + categories_area.width.saturating_sub(1));
            let last_row = categories_area.y + categories_area.height.saturating_sub(1);
            frame.set_cursor_position((column, last_row));
        }
    }
}

/// The cell of one table row at the column named `name` — the columns are
/// looked up BY NAME (the rule of `cli::assign`'s fold of the same tables):
/// the table of T6 is a header of typed columns, not a fixed tuple.
fn table_cell<'a>(table: &'a Table, row: &'a [Cell], name: &str) -> Option<&'a Cell> {
    let position = match table.columns.iter().position(|column| column.name == name) {
        None => {
            return None;
        }
        Some(held) => held,
    };
    return row.get(position);
}

/// The text a `text` or `date` cell carries (the `categories` columns and the
/// five text columns of `unclassified`).
fn cell_text(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(text) | Cell::Date(text) => {
            return Some(text.to_string());
        }
        _other => {
            return None;
        }
    }
}

/// The minor units a `money` cell carries — NEVER a re-read of formatted
/// text (D11: the type decides, the analysis that produced it does).
fn cell_money(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Money(amount) => {
            return Some(*amount);
        }
        _other => {
            return None;
        }
    }
}

/// The rows of the daemon's `unclassified` table: every row whose six columns
/// all hold their pinned kind becomes one [`UnclassifiedRow`]; a row of any
/// other shape is SKIPPED, not guessed at (the forward-compatibility rule of
/// the other payload folds, the GUI T7 one included).
fn unclassified_rows_of(table: &Table) -> Vec<UnclassifiedRow> {
    let mut rows = Vec::<UnclassifiedRow>::new();
    for row in table.rows.iter() {
        let id = match table_cell(table, row, "id").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let date = match table_cell(table, row, "date").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let amount = match table_cell(table, row, "amount").and_then(cell_money) {
            None => continue,
            Some(held) => held,
        };
        let currency = match table_cell(table, row, "currency").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let description = match table_cell(table, row, "description").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let counterparty = match table_cell(table, row, "counterparty").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        rows.push(UnclassifiedRow {
            id,
            date,
            amount,
            currency,
            description,
            counterparty,
        });
    }
    return rows;
}

/// The rows of the daemon's `categories` table (file order kept, the rows as
/// they came): `parent:name` when the parent text is there, the bare name
/// when it is not — the wire spelling of `set-category`.
fn category_rows_of(table: &Table) -> Vec<CategoryRow> {
    let mut rows = Vec::<CategoryRow>::new();
    for row in table.rows.iter() {
        let parent = match table_cell(table, row, "parent").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let name = match table_cell(table, row, "name").and_then(cell_text) {
            None => continue,
            Some(held) => held,
        };
        let path = match parent.len() {
            0 => name,
            _ => format!("{parent}:{name}"),
        };
        rows.push(CategoryRow { path });
    }
    return rows;
}

/// The page height assumed before the binary ever reports a terminal size
/// (only relevant if a page key arrives before the first size read; the
/// binary sets the real height at startup and on every resize).
pub const DEFAULT_PAGE_HEIGHT: usize = 20;

impl Default for TuiApp {
    fn default() -> Self {
        return Self::new();
    }
}

impl TuiApp {
    /// A fresh app: the empty input line and the banner as the first (and
    /// until the first command, only) log entry — the TUI's one thing the
    /// user is always shown on start ("phin-tui — `quit` to leave").
    pub fn new() -> Self {
        return Self {
            input: Vec::new(),
            cursor: 0,
            log: vec![String::from("phin-tui — `quit` to leave")],
            mode: Mode::Prompt,
            page_height: DEFAULT_PAGE_HEIGHT,
            scrollback: 0,
            busy: false,
            in_flight: None,
            busy_verb: String::new(),
            spinner: 0,
            progress: None,
            pending: std::collections::VecDeque::new(),
            staged_entries: None,
            staged_categories: None,
        };
    }

    /// The ONE entry point of input: apply one key press. In
    /// [`Mode::Assign`] the press goes to [`AssignScreen::handle`] and the
    /// [`ScreenAction`]s it answers QUEUE their commands on the SAME
    /// [`CommandRunner`] seam, run ONE AT A TIME in the pinned order
    /// (`add-category` before `set-category`, reason [`REASON_USER`], a
    /// re-fetch after every mutation); `Esc`/`q` outside the name input —
    /// Ctrl-C / Ctrl-D there too — leave to [`Mode::Prompt`], NEVER end the
    /// interface (leaving while a command runs drops its staged listing).
    ///
    /// In [`Mode::Prompt`] Enter flushes the input line: the local token
    /// `assign-categories` is intercepted LOCALLY (it is no wire command —
    /// the verb table would only refuse it) and OPENS the screen with the
    /// fresh pair of fetches QUEUED (T10's always-fetch-on-open rule, T4's
    /// live: the screen shows `working…` until they arrive); every other
    /// line goes through [`SessionModel::start_line`] (the EXACT REPL
    /// semantics: empty line does nothing, `quit`/`exit` end locally, every
    /// other line STARTS one command through the runner) and sets the busy
    /// state — the command's activity then arrives through
    /// [`TuiApp::apply_activity`], the key handler NEVER blocks; a local end
    /// answers [`Control::Break`]. While a command runs, new submits are
    /// IGNORED (the pinned choice of T4: no cancel exists) — the local ends
    /// and the leaving keys of the assign screen still work, and quitting
    /// while a command runs ends the interface with the command abandoned
    /// (the process leaves, the daemon and its session with the idle
    /// timeout).
    pub fn handle_key(
        &mut self,
        key: KeyInfo,
        model: &mut SessionModel,
        runner: &mut dyn CommandRunner,
    ) -> Control {
        if let Mode::Assign(screen) = &mut self.mode {
            // The screen's leave keys are decided HERE (the app owns the
            // mode); the screen's own keys answer the actions — while a
            // command is in flight (T4) the submitting keys answer nothing.
            let leave_key_outside_input = key == KeyInfo::Escape || key == KeyInfo::Char('q');
            let name_input = screen.focus == Focus::NameInput;
            let leave = matches!(key, KeyInfo::CtrlC | KeyInfo::CtrlD)
                || (leave_key_outside_input && !name_input)
                || (key == KeyInfo::Enter && screen.entries.is_empty() && !self.busy);
            let actions = if leave || self.busy {
                Vec::new()
            } else {
                screen.handle(key)
            };
            for action in actions {
                match action {
                    ScreenAction::SetCategory { entry_id, category } => {
                        self.pending.push_back(QueuedCommand {
                            command: Command::SetCategory(
                                entry_id,
                                category,
                                REASON_USER.to_string(),
                            ),
                            kind: CommandKind::RenderAll,
                            verb: String::from("set-category"),
                        });
                    }
                    ScreenAction::AddCategoryNew { entry_id, name } => {
                        // The pinned T6/T8 order: ADD before SET; the add's
                        // refusal (duplicate name, bad name) prints and the
                        // set is STILL attempted — the existing category of
                        // the same name is what the user meant.
                        self.pending.push_back(QueuedCommand {
                            command: Command::AddCategory(name.clone(), None),
                            kind: CommandKind::RenderAll,
                            verb: String::from("add-category"),
                        });
                        self.pending.push_back(QueuedCommand {
                            command: Command::SetCategory(entry_id, name, REASON_USER.to_string()),
                            kind: CommandKind::RenderAll,
                            verb: String::from("set-category"),
                        });
                    }
                    ScreenAction::Refresh => {
                        self.queue_assign_fetches();
                    }
                }
            }
            self.pump_queue(model, runner);
            self.pump(runner, model);
            self.take_model_output(model);
            if leave {
                // Back to the prompt line — NEVER an end of the interface
                // (T10: `q`/`Esc` at the top go to Prompt, the daemon and
                // the shell both stay).
                self.mode = Mode::Prompt;
            }
            return Control::Continue;
        }
        match key {
            KeyInfo::Char(ch) => {
                self.input.insert(self.cursor, ch);
                self.cursor += 1;
            }
            KeyInfo::Enter => {
                let line: String = self.input.iter().collect();
                self.input.clear();
                self.cursor = 0;
                let words = split_words(line.as_str());
                if self.busy {
                    // The pinned choice of T4: while a command runs, new
                    // submits are IGNORED (the status says `working…`; no
                    // cancel exists). The local ends still end the interface
                    // — the running command is abandoned with the process.
                    if words.len() == 1 && (words[0] == "exit" || words[0] == "quit") {
                        return Control::Break;
                    }
                    return Control::Continue;
                }
                if local_screen_command(&words) == Some(ScreenCommand::Assign) {
                    // The assign screen opens with a FRESH pair of listings
                    // QUEUED (always fetch on OPEN: a re-entry without a
                    // fetch would show a stale list). The screen starts
                    // EMPTY and ingests each half on its fetch outcome.
                    self.mode = Mode::Assign(AssignScreen::new(Vec::new(), Vec::new()));
                    self.queue_assign_fetches();
                    self.pump_queue(model, runner);
                    self.pump(runner, model);
                    self.take_model_output(model);
                } else {
                    match model.start_line(line.as_str(), runner) {
                        LineDisposition::Break => {
                            // The local `quit`/`exit` (or the empty-line check the
                            // model does) ending the interface — D9: nothing ran.
                            self.take_model_output(model);
                            return Control::Break;
                        }
                        LineDisposition::Handled => {
                            self.take_model_output(model);
                        }
                        LineDisposition::Started => {
                            self.busy = true;
                            self.in_flight = Some(CommandKind::RenderAll);
                            self.busy_verb = words[0].to_string();
                            self.pump(runner, model);
                            self.take_model_output(model);
                        }
                    }
                }
            }
            KeyInfo::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.input.remove(self.cursor);
                }
            }
            KeyInfo::Delete => {
                if self.cursor < self.input.len() {
                    self.input.remove(self.cursor);
                }
            }
            KeyInfo::Left => {
                self.cursor = self.cursor.saturating_sub(1);
            }
            KeyInfo::Right => {
                self.cursor = (self.cursor + 1).min(self.input.len());
            }
            KeyInfo::Home => {
                self.cursor = 0;
            }
            KeyInfo::End => {
                self.cursor = self.input.len();
            }
            KeyInfo::Up | KeyInfo::Down => {
                // The arrow rows belong to the assign screen (handled
                // above); the prompt line is moved by Left/Right only.
            }
            KeyInfo::PageUp => {
                let page = self.page_height.max(1);
                // Cap so the pane never blanks: at full scroll the LAST row
                // stays visible at the top (the log's top edge).
                self.scrollback =
                    (self.scrollback + page).min(self.flat_rows().len().saturating_sub(1));
            }
            KeyInfo::PageDown => {
                let page = self.page_height.max(1);
                self.scrollback = self.scrollback.saturating_sub(page);
            }
            KeyInfo::CtrlC | KeyInfo::CtrlD => {
                if self.input.is_empty() {
                    // Empty input: the end of the interface, exactly the
                    // REPL's EOF — NO `shutdown` is sent (D9).
                    return Control::Break;
                }
                // Input pending: the key abandons the line (never sends it).
                self.input.clear();
                self.cursor = 0;
            }
            KeyInfo::Tab | KeyInfo::Escape => {
                // Neither keys the prompt line: Tab is the assign screen's
                // and Escape leaves the assign screen (handled above).
            }
            KeyInfo::Other => {}
        }
        return Control::Continue;
    }

    /// The pair of assign-screen listings QUEUED as commands (T4): the two
    /// fetches run one at a time, each staging its `result` table for the
    /// screen ( [`CommandKind::FetchEntries`] / [`CommandKind::FetchCategories`]).
    fn queue_assign_fetches(&mut self) {
        self.pending.push_back(QueuedCommand {
            command: Command::ListUnclassified(None),
            kind: CommandKind::FetchEntries,
            verb: String::from("list-unclassified"),
        });
        self.pending.push_back(QueuedCommand {
            command: Command::ListCategories,
            kind: CommandKind::FetchCategories,
            verb: String::from("list-categories"),
        });
    }

    /// Start QUEUED screen commands as the runner takes them: ONE at a time
    /// (two commands never overlap the single session), in the order the
    /// screen asked. A refused start appends the `lost:` line the model
    /// appends for a refused command and moves on to the next queued one.
    fn pump_queue(&mut self, model: &mut SessionModel, runner: &mut dyn CommandRunner) {
        while !self.busy {
            let Some(next) = self.pending.pop_front() else {
                break;
            };
            match runner.start(next.command) {
                Ok(()) => {
                    self.busy = true;
                    self.in_flight = Some(next.kind);
                    self.busy_verb = next.verb;
                    if next.kind == CommandKind::FetchEntries {
                        self.staged_entries = Some(Vec::new());
                    }
                    if next.kind == CommandKind::FetchCategories {
                        self.staged_categories = Some(Vec::new());
                    }
                    if let Mode::Assign(screen) = &mut self.mode {
                        screen.busy = true;
                    }
                }
                Err(reason) => {
                    model.out.push(format!("lost: {}", reason.text));
                }
            }
        }
    }

    /// Drain EVERYTHING the runner has to hand right now — never blocking,
    /// the binary calls this after every key and every poll timeout of its
    /// event loop. Against a scripted fake that releases at once this drains
    /// a whole command; against the real runner it is the activity the
    /// worker thread already read from the socket.
    pub fn pump(&mut self, runner: &mut dyn CommandRunner, model: &mut SessionModel) {
        while let Some(activity) = runner.poll() {
            self.apply_activity(activity, model, runner);
        }
    }

    /// Apply ONE piece of the in-flight command's activity (the fold the
    /// binary drives as its runner hands it out): the spinner turns, an
    /// event renders into the model's `out` — or, for a listing the assign
    /// screen asked, STAGES its `result` table — and the outcome clears the
    /// busy state, appends the outcome line through the model's own fold
    /// (the very entries [`SessionModel::handle_line`] produces), commits a
    /// staged listing into the screen that asked for it, and lets the next
    /// queued screen command run. A screen left while its fetch ran drops
    /// the staged rows (the stale rule of T10: nothing stale is shown).
    pub fn apply_activity(
        &mut self,
        activity: Activity,
        model: &mut SessionModel,
        runner: &mut dyn CommandRunner,
    ) {
        self.spinner = self.spinner.wrapping_add(1);
        let mut outcome_arrived = false;
        match activity {
            Activity::Event(event) => {
                // What the event means to the fold is decided by the kind of
                // the command that is running: a listing the assign screen
                // asked for STAGES its whole `result` table (the terminal
                // event carries it), everything else renders.
                let kind = self.in_flight;
                match (kind, &event) {
                    (Some(CommandKind::FetchEntries), Event::Result(_cmd, payload)) => {
                        if let Some(rows) = self.staged_entries.as_mut() {
                            if let Some(tables) = cli::render::tables_of(payload) {
                                for table in tables.iter() {
                                    if table.name == "unclassified" {
                                        rows.extend(unclassified_rows_of(table));
                                    }
                                }
                            }
                        }
                    }
                    (Some(CommandKind::FetchCategories), Event::Result(_cmd, payload)) => {
                        if let Some(rows) = self.staged_categories.as_mut() {
                            if let Some(tables) = cli::render::tables_of(payload) {
                                for table in tables.iter() {
                                    if table.name == "categories" {
                                        rows.extend(category_rows_of(table));
                                    }
                                }
                            }
                        }
                    }
                    // The progress frame is the ONE event that renders NO
                    // log line on the live path (the D2-A trim, issue #22):
                    // it becomes the gauge's fraction — the most recent frame
                    // wins, and a frame with `total <= 0` is indeterminate
                    // (the spinner row IS the TUI's indeterminate state), so
                    // it clears the gauge. Every other event keeps the push.
                    (_, Event::Progress(cmd, done, total, file, unit)) => {
                        self.progress = if *total > 0 {
                            Some(ProgressState {
                                cmd: cmd.clone(),
                                done: *done,
                                total: *total,
                                file: file.clone(),
                                unit: unit.clone(),
                            })
                        } else {
                            None
                        };
                    }
                    _other => {
                        model.out.push(cli::render::render_event(&event));
                    }
                }
            }
            Activity::Outcome(outcome) => {
                self.in_flight.take();
                self.busy = false;
                self.busy_verb.clear();
                // EVERY outcome clears the gauge (T3): Done/Error/Ended/Lost
                // all end the command whose fraction the gauge showed.
                self.progress = None;
                if let Mode::Assign(screen) = &mut self.mode {
                    screen.busy = false;
                }
                if let Some(staged) = self.staged_entries.take() {
                    if let Mode::Assign(screen) = &mut self.mode {
                        screen.ingest_entries(staged);
                    }
                }
                if let Some(staged) = self.staged_categories.take() {
                    if let Mode::Assign(screen) = &mut self.mode {
                        screen.ingest_categories(staged);
                    }
                }
                outcome_arrived = model.apply_activity(Activity::Outcome(outcome));
            }
        }
        if outcome_arrived {
            self.pump_queue(model, runner);
        }
        self.take_model_output(model);
    }

    /// The binary's poll timeout went by with no key and no activity (T4):
    /// the spinner of the `working…` state turns one step — the rotation is
    /// event-driven, no timer lives in this module.
    pub fn note_tick(&mut self) {
        self.spinner = self.spinner.wrapping_add(1);
    }

    /// Render the two panes: the log filling everything above the input row,
    /// bottom-aligned (the smart scroll: the newest rows unless the reader
    /// scrolled back with PageUp), and the input row below with the cursor
    /// positioned inside it. In [`Mode::Assign`] the three regions drawn by
    /// [`AssignScreen::draw`] show instead of the prompt panes (the assign
    /// screen's draw lives in this pure module too — the purity gate covers
    /// the file end to end).
    pub fn draw(&self, frame: &mut Frame) {
        match &self.mode {
            Mode::Prompt => {
                self.draw_prompt(frame);
            }
            Mode::Assign(screen) => {
                screen.draw(frame, self.progress.as_ref());
            }
        }
    }

    /// The prompt panes (T9): the log over the input row — while a command
    /// runs (T4) the log's LAST row is the transient `working…` state (it is
    /// no log entry and never reaches [`TuiApp::log`]) — and, while the
    /// latest progress frame gives it a fraction (T3), ONE gauge row between
    /// the two (D4-A; busy WITHOUT a fraction keeps the transient spinner
    /// row exactly as the TUI's indeterminate state).
    fn draw_prompt(&self, frame: &mut Frame) {
        let area = frame.area();
        // The gauge row costs exactly ONE visible row and appears only while
        // a progress frame is held (`total > 0` is guaranteed by the
        // apply_activity arm that stores it); `Length(0)` keeps the idle
        // layout byte-identical to the two-pane shape.
        let gauge_rows = if self.progress.is_some() { 1 } else { 0 };
        let layout = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(gauge_rows as u16),
            Constraint::Length(1),
        ]);
        let [log_area, gauge_area, input_area] = layout.areas(area);

        // The log pane: the display rows of the entries (a multi-line entry
        // splits into rows here), the visible window of `scrollback` rows
        // from the bottom, padded on top so a short log sits BOTTOM-aligned.
        // While busy, the transient working row rides below the newest entry.
        let working = if self.busy {
            let verb = if self.busy_verb.is_empty() {
                String::new()
            } else {
                format!(" {}", self.busy_verb)
            };
            let glyph = SPINNER_GLYPHS[self.spinner % SPINNER_GLYPHS.len()];
            Some(format!("{glyph} working…{verb}"))
        } else {
            None
        };
        let mut rows = self.flat_rows();
        if let Some(text) = working.as_ref() {
            rows.push(text.as_str());
        }
        let visible = log_area.height as usize;
        let end = rows.len().saturating_sub(self.scrollback);
        let start = end.saturating_sub(visible);
        let window = &rows[start..end];
        let pad = visible.saturating_sub(window.len());
        let text = Text::from_iter(
            std::iter::repeat_n("", pad)
                .map(|one| String::from(one))
                .chain(window.iter().map(|one| String::from(*one))),
        );
        frame.render_widget(Paragraph::new(text), log_area);

        // The gauge row (T3): the latest-phase fraction, labeled with the
        // SHARED CLI renderer (`render_progress` — D3-A, no line shape
        // re-implemented here) and the same `{pct}% {line}` wording as the
        // GUI's bar. The percent is clamped into the widget's 0..=100 range
        // (the `Gauge` PANICS outside it).
        if let Some(p) = self.progress.as_ref() {
            let pct = gauge_percent(p.done, p.total);
            let label = format!(
                "{pct}% {}",
                cli::render::render_progress(&p.cmd, p.done, p.total, &p.file, &p.unit)
            );
            frame.render_widget(Gauge::default().percent(pct).label(label), gauge_area);
        }

        // The input row: the prompt plus a window of the typed line that
        // keeps the cursor visible even when the line is wider than the
        // row; the cursor is positioned after the prompt plus however many
        // characters of the line are shown before it.
        let room = (input_area.width as usize).saturating_sub(PROMPT.len());
        let start_col = if self.input.len() <= room || room == 0 {
            0
        } else if self.cursor + 1 <= room {
            0
        } else {
            self.cursor + 1 - room
        };
        let shown: String = self.input[start_col..].iter().collect();
        frame.render_widget(Paragraph::new(format!("{PROMPT}{shown}")), input_area);
        let cursor_col = PROMPT.len() + self.cursor.saturating_sub(start_col);
        let cursor_col = cursor_col.min((input_area.width as usize).saturating_sub(1));
        frame.set_cursor_position((input_area.x + cursor_col as u16, input_area.y));
    }

    /// Drain EVERY entry the model appended since the last command (the TUI
    /// is the model's only consumer) into the log, dropping the oldest past
    /// [`LOG_MAX_LINES`].
    fn take_model_output(&mut self, model: &mut SessionModel) {
        for entry in model.out.drain(..) {
            self.log.push(entry);
        }
        if self.log.len() > LOG_MAX_LINES {
            let cut = self.log.len() - LOG_MAX_LINES;
            self.log.drain(0..cut);
        }
    }

    /// The log's entries as display rows: every entry's embedded newlines
    /// split, oldest entry first.
    fn flat_rows(&self) -> Vec<&str> {
        return self
            .log
            .iter()
            .flat_map(|entry| entry.split('\n'))
            .collect();
    }
}

/// The gauge's percentage of one progress frame (T3): `floor(done*100/total)`
/// clamped to 0..=100 — the ratatui `Gauge` PANICS outside that range, so the
/// clamp is the only defence against a `done < 0` or `done > total` frame
/// (`done <= 0` reads 0%, `done >= total` reads 100%). A `total <= 0` frame
/// never reaches the gauge (the apply_activity arm stores `None` for it);
/// the guard keeps the division safe even so.
fn gauge_percent(done: i64, total: i64) -> u16 {
    if done <= 0 || total <= 0 {
        return 0;
    }
    let pct = done.saturating_mul(100) / total;
    return pct.min(100) as u16;
}

// ----------------------------------------------------------------------------
// The app's OWN tests: the editing keys, the Enter flush and its Break
// mapping, the log cap, and the two-pane draw against ratatui's
// `TestBackend` ("test the renderer, not the terminal"). No terminal crate,
// no streams: the same purity the gate pins, kept inside the module.
// ----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CommandRunner;
    use crate::model::SessionModel;
    use cli::session::Outcome;
    use proto::command::Command;

    /// The scripted runner of these tests: it records the COMMANDS (as debug
    /// text, the commands are not readable another way here) and answers the
    /// scripted outcome, one script entry per call, exactly the
    /// `tui_lifecycle` fake's job in miniature — over the SPLIT seam: the
    /// outcome is queued as the one activity of the command, poll hands it
    /// out and the app's pump drains it (a scripted fake is never empty).
    struct FakeRunner {
        script: Vec<Outcome>,
        commands: Vec<String>,
        pending: std::collections::VecDeque<Activity>,
    }

    impl FakeRunner {
        fn new(script: Vec<Outcome>) -> FakeRunner {
            return FakeRunner {
                script: script,
                commands: Vec::new(),
                pending: std::collections::VecDeque::new(),
            };
        }
    }

    impl CommandRunner for FakeRunner {
        fn start(&mut self, command: Command) -> Result<(), crate::model::TuiError> {
            self.commands.push(format!("{command:?}"));
            let outcome = if self.commands.len() - 1 < self.script.len() {
                // The closed stream of a `shutdown`: the scripted answer.
                self.script.swap_remove(self.commands.len() - 1)
            } else {
                Outcome::Ended
            };
            self.pending.push_back(Activity::Outcome(outcome));
            return Ok(());
        }

        fn poll(&mut self) -> Option<Activity> {
            return self.pending.pop_front();
        }
    }

    /// Type one line's characters (no Enter) into the app.
    fn type_chars(app: &mut TuiApp, text: &str, model: &mut SessionModel, runner: &mut FakeRunner) {
        for ch in text.chars() {
            if app.handle_key(KeyInfo::Char(ch), model, runner) != Control::Continue {
                panic!("a printable character never ends the app");
            }
        }
    }

    #[test]
    fn editing_inserts_at_cursor_and_moves_it() {
        let mut app = TuiApp::new();
        let mut model = SessionModel { out: Vec::new() };
        let mut runner = FakeRunner::new(Vec::new());
        type_chars(&mut app, "imort", &mut model, &mut runner);
        if app.input.iter().collect::<String>() != "imort" || app.cursor != 5 {
            panic!("the typed chars sit in the line: {:?}", app.input);
        }
        // Home, then insert at the front: `p` before `m` of the word.
        assert_eq!(
            app.handle_key(KeyInfo::Home, &mut model, &mut runner),
            Control::Continue
        );
        app.handle_key(KeyInfo::Char('p'), &mut model, &mut runner);
        app.handle_key(KeyInfo::Left, &mut model, &mut runner);
        app.handle_key(KeyInfo::Left, &mut model, &mut runner);
        app.handle_key(KeyInfo::Char('p'), &mut model, &mut runner);
        if app.input.iter().collect::<String>() != "ppimort" {
            panic!(
                "insertion happens AT the cursor, moved left twice: {:?}",
                app.input
            );
        }
        // Backspace removes the character left of the cursor, Delete the one
        // at it; at the line edges neither runs past the ends.
        app.handle_key(KeyInfo::Backspace, &mut model, &mut runner);
        app.handle_key(KeyInfo::Home, &mut model, &mut runner);
        app.handle_key(KeyInfo::Backspace, &mut model, &mut runner);
        if app.input.iter().collect::<String>() != "pimort" || app.cursor != 0 {
            panic!("backspace at the start does nothing: {:?}", app.input);
        }
        app.handle_key(KeyInfo::Delete, &mut model, &mut runner);
        if app.input.iter().collect::<String>() != "imort" {
            panic!("delete removes AT the cursor: {:?}", app.input);
        }
        // End jumps to the line's end; Right past it stays put.
        app.handle_key(KeyInfo::End, &mut model, &mut runner);
        let at_end = app.cursor;
        app.handle_key(KeyInfo::Right, &mut model, &mut runner);
        if app.cursor != at_end {
            panic!("the cursor never moves past the line's end");
        }
        if runner.commands.len() != 0 {
            panic!("no editing key ever runs a command");
        }
    }

    #[test]
    fn enter_flushes_the_line_into_the_model_and_quit_breaks() {
        let mut app = TuiApp::new();
        let mut model = SessionModel { out: Vec::new() };
        let mut runner = FakeRunner::new(vec![Outcome::Ended]);
        type_chars(&mut app, "shutdown", &mut model, &mut runner);
        if app.handle_key(KeyInfo::Enter, &mut model, &mut runner) != Control::Continue {
            panic!("the `shutdown` VERB is not the local quit");
        }
        if runner.commands.len() != 1 || !runner.commands[0].contains("Shutdown") {
            panic!(
                "the flushed line ran exactly one command: {:?}",
                runner.commands
            );
        }
        // The input line is empty again, and the model's drained `out` is
        // the log now (`ended:` names the closed stream).
        if !app.input.is_empty() || app.cursor != 0 {
            panic!("Enter flushes the input line: {:?}", app.input);
        }
        if !app
            .log
            .iter()
            .any(|entry| entry.contains("ended: daemon shut down"))
        {
            panic!("the model's output became the log: {:?}", app.log);
        }
        // The LOCAL ends: `quit` and `exit` answer Break and run NOTHING
        // (D9: no `shutdown` frame leaves the interface — see the model's
        // own tests for the command-count pin).
        for word in ["quit", "exit"] {
            type_chars(&mut app, word, &mut model, &mut runner);
            if app.handle_key(KeyInfo::Enter, &mut model, &mut runner) != Control::Break {
                panic!("`{word}` ends the interface locally");
            }
            if runner.commands.len() != 1 {
                panic!("the local ends run no command: {:?}", runner.commands);
            }
        }
    }

    #[test]
    fn ctrl_c_and_ctrl_d_end_only_with_an_empty_line() {
        let mut app = TuiApp::new();
        let mut model = SessionModel { out: Vec::new() };
        let mut runner = FakeRunner::new(Vec::new());
        // Empty input: both keys end the interface (raw mode unwound by the
        // caller), and nothing ran (D9).
        if app.handle_key(KeyInfo::CtrlD, &mut model, &mut runner) != Control::Break {
            panic!("Ctrl-D on the empty line ends the interface");
        }
        if app.handle_key(KeyInfo::CtrlC, &mut model, &mut runner) != Control::Break {
            panic!("Ctrl-C on the empty line ends the interface");
        }
        // Pending input: the same keys ABANDON the line, never end, never
        // send.
        type_chars(&mut app, "import /x", &mut model, &mut runner);
        if app.handle_key(KeyInfo::CtrlC, &mut model, &mut runner) != Control::Continue {
            panic!("Ctrl-C with pending input abandons the line");
        }
        if !app.input.is_empty() || app.cursor != 0 {
            panic!("the abandoned line is gone: {:?}", app.input);
        }
        if runner.commands.len() != 0 {
            panic!(
                "neither Ctrl key ever sends a command: {:?}",
                runner.commands
            );
        }
    }

    #[test]
    fn log_is_capped_at_the_constant_dropping_oldest() {
        let mut app = TuiApp::new();
        let mut model = SessionModel { out: Vec::new() };
        // Preload the model with MORE than the cap of entries, then one
        // Enter drains it all into the capped log.
        for number in 0..(LOG_MAX_LINES + 5) {
            model.out.push(format!("entry-{number}"));
        }
        let mut runner = FakeRunner::new(Vec::new());
        // Enter on the empty line: the model does nothing, the drain caps.
        if app.handle_key(KeyInfo::Enter, &mut model, &mut runner) != Control::Continue {
            panic!("an empty line keeps the interface running");
        }
        if app.log.len() != LOG_MAX_LINES {
            panic!(
                "the cap keeps exactly {LOG_MAX_LINES} entries: {}",
                app.log.len()
            );
        }
        // The banner was the oldest thing — the five over-cap entries cut
        // into it, and the FIFTH over-cap entry is the new first row.
        if app.log[0] != "entry-5" {
            panic!("the oldest entries are dropped first: {:?}", app.log[0]);
        }
        if app.log[LOG_MAX_LINES - 1] != format!("entry-{}", LOG_MAX_LINES + 4) {
            panic!("the newest entry is kept: {:?}", app.log[LOG_MAX_LINES - 1]);
        }
    }

    #[test]
    fn page_up_never_blanks_the_log_pane() {
        // Over-scroll pin: hammering PageUp (page taller than the log) must
        // cap the scrollback so at least the log's top row stays visible.
        let mut app = TuiApp::new();
        let mut model = SessionModel { out: Vec::new() };
        let mut runner = FakeRunner::new(Vec::new());
        app.log.clear();
        app.log.push(String::from("first"));
        app.log.push(String::from("second"));
        app.page_height = 40;
        for _ in 0..10 {
            if app.handle_key(KeyInfo::PageUp, &mut model, &mut runner) != Control::Continue {
                panic!("PageUp never ends the app");
            }
        }
        let rows = app.flat_rows().len();
        if app.scrollback + 1 > rows {
            panic!(
                "scrollback over-scrolls past the log top: {} vs {}",
                app.scrollback, rows
            );
        }
    }

    #[test]
    fn draw_renders_the_input_line_and_the_bottom_aligned_log() {
        // The `TestBackend` pin: a 12x6 screen, two log entries, the input
        // line holding `type`. The input row reads `phin> type`; the log
        // pane (rows 0..=4) shows the two entries at ITS bottom rows, the
        // rows above them blank.
        let mut app = TuiApp::new();
        app.log.clear();
        app.log.push(String::from("first"));
        app.log.push(String::from("second"));
        for ch in "type".chars() {
            app.input.push(ch);
        }
        app.cursor = 4;
        let backend = ratatui::backend::TestBackend::new(12, 6);
        let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
        terminal
            .draw(|frame| app.draw(frame))
            .expect("the draw of the app");
        let buffer = terminal.backend().buffer();
        let row = |y: u16| -> String {
            (0..12)
                .map(|x| String::from(buffer.cell((x, y)).expect("a cell").symbol()))
                .collect()
        };
        if !row(5).starts_with("phin> type") {
            panic!("the input row shows the prompt and the line: {:?}", row(5));
        }
        if row(0).trim() != "" || row(1).trim() != "" || row(2).trim() != "" {
            panic!("a short log sits at the pane's BOTTOM: {:?}", row(0));
        }
        if !row(3).starts_with("first") || !row(4).starts_with("second") {
            panic!(
                "the two entries fill the bottom two log rows: {:?} / {:?}",
                row(3),
                row(4)
            );
        }
    }

    #[test]
    fn draw_renders_the_gauge_row_between_the_log_and_the_input() {
        // The T3 pin: with a progress frame held, the prompt layout is log /
        // gauge / input on the 60x12 screen — the gauge row (row 10) shows
        // the latest-phase fraction labeled with the shared CLI renderer,
        // the input row is STILL the last row, and the log bottom-aligns
        // above the gauge (the two entries on the 10-row log pane's last
        // two rows).
        let mut app = TuiApp::new();
        app.log.clear();
        app.log.push(String::from("first"));
        app.log.push(String::from("second"));
        app.progress = Some(ProgressState {
            cmd: String::from("import"),
            done: 12,
            total: 30,
            file: Some(String::from("bank_a.pdf")),
            unit: None,
        });
        for ch in "type".chars() {
            app.input.push(ch);
        }
        app.cursor = 4;
        let backend = ratatui::backend::TestBackend::new(60, 12);
        let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
        terminal
            .draw(|frame| app.draw(frame))
            .expect("the draw of the app");
        let buffer = terminal.backend().buffer();
        let row = |y: u16| -> String {
            (0..60)
                .map(|x| String::from(buffer.cell((x, y)).expect("a cell").symbol()))
                .collect()
        };
        if !row(11).starts_with("phin> type") {
            panic!("the input row is STILL the last row: {:?}", row(11));
        }
        if !row(10).contains("40% progress import 12/30 bank_a.pdf") {
            panic!("the gauge row shows the fraction: {:?}", row(10));
        }
        if !row(8).starts_with("first") || !row(9).starts_with("second") {
            panic!(
                "the log bottom-aligns above the gauge: {:?} / {:?}",
                row(8),
                row(9)
            );
        }
        if row(0).trim() != "" || row(1).trim() != "" {
            panic!("the log pane still bottom-aligns: {:?}", row(0));
        }
    }

    #[test]
    fn draw_clamps_the_gauge_percent_into_the_widget_range() {
        // The `Gauge` widget PANICS outside 0..=100, so the clamp is
        // mandatory: done == total reads 100%, done > total clamps to 100%
        // (no panic), done < 0 clamps to 0% (no panic). The draw itself is
        // the pin — a panic here fails the test.
        let frames = [
            (30, "100% progress import 30/30"),
            (45, "100% progress import 45/30"),
            (-5, "0% progress import -5/30"),
        ];
        for (done, expected) in frames {
            let mut app = TuiApp::new();
            app.log.clear();
            app.progress = Some(ProgressState {
                cmd: String::from("import"),
                done: done,
                total: 30,
                file: None,
                unit: None,
            });
            let backend = ratatui::backend::TestBackend::new(60, 12);
            let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
            terminal
                .draw(|frame| app.draw(frame))
                .expect("the draw of the app");
            let buffer = terminal.backend().buffer();
            let gauge_row: String = (0..60)
                .map(|x| String::from(buffer.cell((x, 10)).expect("a cell").symbol()))
                .collect();
            if !gauge_row.contains(expected) {
                panic!("done={done} reads {expected:?}: {gauge_row:?}");
            }
        }
    }

    /// The row fixture of the assign tests.
    fn t10_entry(id: &str, amount: i64, counterparty: &str) -> UnclassifiedRow {
        return UnclassifiedRow {
            id: id.to_string(),
            date: String::from("2024-01-24"),
            amount: amount,
            currency: String::from("EUR"),
            description: format!("{counterparty} 04"),
            counterparty: counterparty.to_string(),
        };
    }

    #[test]
    fn t10_assign_screen_handle_answers_the_actions_in_order() {
        let mut screen = AssignScreen::new(
            vec![
                t10_entry("1", -123456, "MEGA MART"),
                t10_entry("2", -800, "Cinema"),
            ],
            vec![
                CategoryRow {
                    path: String::from("food"),
                },
                CategoryRow {
                    path: String::from("leisure:chores"),
                },
            ],
        );
        // Open: the entry list is in focus, the pick on the FIRST entry.
        assert_eq!(screen.focus, Focus::EntryList);
        assert_eq!(screen.entry_idx, 0);
        // Down in the entry list moves the entry pick (never past the end).
        screen.handle(KeyInfo::Down);
        screen.handle(KeyInfo::Down);
        assert_eq!(screen.entry_idx, 1);
        screen.handle(KeyInfo::Up);
        screen.handle(KeyInfo::Up);
        assert_eq!(screen.entry_idx, 0);
        // Tab+Down+Enter: the picked entry on the picked category, the
        // example action order of the plan.
        screen.handle(KeyInfo::Tab);
        assert_eq!(screen.focus, Focus::CategoryList);
        screen.handle(KeyInfo::Down);
        assert_eq!(
            screen.handle(KeyInfo::Enter),
            vec![
                ScreenAction::SetCategory {
                    entry_id: String::from("1"),
                    category: String::from("leisure:chores"),
                },
                ScreenAction::Refresh,
            ]
        );
        // The `n` input: opens empty, types, erases, commits `groceries`,
        // and the add-BEFORE-set chain comes out with a trailing Refresh.
        screen.handle(KeyInfo::Escape); // no-op here: leaving is the app's job
        assert_eq!(screen.focus, Focus::CategoryList);
        screen.handle(KeyInfo::Char('n'));
        assert_eq!(screen.focus, Focus::NameInput);
        assert_eq!(screen.name_input.as_ref().expect("open input").len(), 0);
        for ch in "groceries".chars() {
            screen.handle(KeyInfo::Char(ch));
        }
        screen.handle(KeyInfo::Backspace);
        screen.handle(KeyInfo::Char('s'));
        // The EMPTY name commits nothing (the T7 GUI rule): no command.
        if screen.name_input.as_ref().expect("the input").len() != 9 {
            panic!("`groceries` is nine typed characters");
        }
        assert_eq!(
            screen.handle(KeyInfo::Enter),
            vec![
                ScreenAction::AddCategoryNew {
                    entry_id: String::from("1"),
                    name: String::from("groceries"),
                },
                ScreenAction::Refresh,
            ]
        );
        // The commit closed the input; the focus went back to the category
        // list, and the name input is gone.
        assert_eq!(screen.focus, Focus::CategoryList);
        assert!(screen.name_input.is_none());
        // An `n` input left open closes on Escape WITHOUT a command.
        screen.handle(KeyInfo::Char('n'));
        screen.handle(KeyInfo::Char('d'));
        screen.handle(KeyInfo::Escape);
        assert_eq!(screen.focus, Focus::CategoryList);
        assert!(screen.name_input.is_none());
        // The empty-name Enter opens, commits NOTHING, and stays open.
        screen.handle(KeyInfo::Char('n'));
        assert_eq!(screen.handle(KeyInfo::Enter), Vec::<ScreenAction>::new());
        assert!(screen.name_input.is_some());
        screen.handle(KeyInfo::Escape);
        // The empty lists pick nothing: Enter on an empty category list (and
        // the arrow moves) answer nothing and never move the pick off.
        let mut bare = AssignScreen::new(Vec::new(), Vec::new());
        bare.focus = Focus::CategoryList;
        bare.handle(KeyInfo::Down);
        bare.handle(KeyInfo::Up);
        assert_eq!(bare.handle(KeyInfo::Enter), Vec::<ScreenAction>::new());
        assert_eq!(bare.entry_idx, 0);
        assert_eq!(bare.cat_idx, 0);
        // An empty entry list refuses to open an `n` input: with nothing to
        // place, there is no add-to-set pair to run.
        bare.focus = Focus::EntryList;
        bare.handle(KeyInfo::Char('n'));
        assert!(bare.name_input.is_none());
    }

    #[test]
    fn t10_assign_refresh_clamps_the_picks_into_the_new_lists() {
        let mut screen = AssignScreen::new(
            vec![
                t10_entry("1", -1, "a"),
                t10_entry("2", -2, "b"),
                t10_entry("3", -3, "c"),
            ],
            vec![CategoryRow {
                path: String::from("x"),
            }],
        );
        screen.entry_idx = 2;
        screen.cat_idx = 0;
        // The set of the picked entry vanishes it: the two rows that remain
        // shift up, the pick CLAMPS onto the row that took its place…
        screen.ingest_lists(
            vec![t10_entry("1", -1, "a"), t10_entry("2", -2, "b")],
            vec![CategoryRow {
                path: String::from("x"),
            }],
        );
        assert_eq!(screen.entry_idx, 1);
        assert_eq!(screen.categories.len(), 1);
        // …and an empty list sends the pick back to 0 (where it picks
        // nothing, and the screen draws "nothing unclassified").
        screen.ingest_lists(Vec::new(), Vec::new());
        assert_eq!(screen.entry_idx, 0);
        assert_eq!(screen.cat_idx, 0);
        assert!(screen.entries.is_empty());
        assert!(screen.categories.is_empty());
    }

    #[test]
    fn t10_assign_draw_shows_the_three_regions_and_the_hints() {
        let mut app = TuiApp::new();
        let mut usd_entry = t10_entry("id3", 1234, "Airport");
        usd_entry.currency = String::from("USD");
        let mut screen = AssignScreen::new(
            vec![
                t10_entry("id1", -123456, "MEGA MART"),
                t10_entry("id2", -800, "Cinema"),
                usd_entry,
            ],
            vec![
                CategoryRow {
                    path: String::from("food"),
                },
                CategoryRow {
                    path: String::from("leisure:chores"),
                },
            ],
        );
        screen.name_input = Some(vec!['t', 'a']);
        screen.focus = Focus::NameInput;
        app.mode = Mode::Assign(screen);
        let backend = ratatui::backend::TestBackend::new(60, 16);
        let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
        terminal
            .draw(|frame| app.draw(frame))
            .expect("the assign draw of the app");
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..16)
            .map(|y| {
                (0..60)
                    .map(|x| String::from(buffer.cell((x, y)).expect("a cell").symbol()))
                    .collect()
            })
            .collect();
        let shown = rows.join("\n");
        // The entry list: the PICKED row is marked, the other is not.
        if !shown.contains("> id1 2024-01-24 -1.234,56 € MEGA MART") {
            panic!("the picked entry row is marked: {rows:?}");
        }
        if !shown.contains("  id2 2024-01-24 -8,00 € Cinema") {
            panic!("the plain entry row shows: {rows:?}");
        }
        // The non-EUR row: the record's code REPLACES the ` €` unit (D4=A —
        // no separate currency token, no `€ USD` duplication).
        if !shown.contains("  id3 2024-01-24 12,34 USD Airport") {
            panic!("the USD entry row shows its code in place of the €: {rows:?}");
        }
        // The detail row of the picked entry (the description the narrow
        // list has no room for, the money printed never from digits).
        if !shown.contains("MEGA MART 04 MEGA MART (id id1)") {
            panic!("the detail row of the picked entry: {rows:?}");
        }
        // The category list marks its pick too, and the open name input
        // shows below it with the typed text.
        if !shown.contains("> food") || !shown.contains("  leisure:chores") {
            panic!("the category rows, the pick marked: {rows:?}");
        }
        if !shown.contains("new category: ta") {
            panic!("the open name input row: {rows:?}");
        }
        // The status row carries the key hints.
        if !rows
            .iter()
            .any(|row| row.contains("enter creates") && row.contains("esc cancels"))
        {
            panic!("the name-input hints of the status row: {rows:?}");
        }
    }

    /// The whole shown text of the app on a 120x16 `TestBackend` (the wide
    /// screen keeps the busy status row — the one row the assign draw's
    /// status pane has — on ONE row, the text never wrapping).
    fn assign_shown(app: &TuiApp) -> String {
        let backend = ratatui::backend::TestBackend::new(120, 16);
        let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
        terminal
            .draw(|frame| app.draw(frame))
            .expect("the assign draw of the app");
        let buffer = terminal.backend().buffer();
        return (0..16)
            .map(|y| {
                (0..120)
                    .map(|x| String::from(buffer.cell((x, y)).expect("a cell").symbol()))
                    .collect::<String>()
            })
            .collect::<Vec<String>>()
            .join("\n");
    }

    #[test]
    fn t10_assign_draw_busy_status_appends_the_progress_fraction() {
        // D4-A (T3): while a screen command runs AND a progress frame is
        // held, the busy status row APPENDS the fraction text — no new row,
        // no layout change there; with no frame held the busy text is
        // byte-identical to today's.
        let mut app = TuiApp::new();
        let mut screen = AssignScreen::new(
            vec![t10_entry("id1", -123456, "MEGA MART")],
            vec![CategoryRow {
                path: String::from("food"),
            }],
        );
        screen.busy = true;
        app.mode = Mode::Assign(screen);
        app.progress = Some(ProgressState {
            cmd: String::from("add-category"),
            done: 1,
            total: 2,
            file: None,
            unit: None,
        });
        let shown = assign_shown(&app);
        if !shown.contains(
            "working… · the screen answers when the command ends · 50% progress add-category 1/2",
        ) {
            panic!("the busy status appends the fraction: {shown:?}");
        }
        // With no frame held: the busy text alone, byte-identical to today's.
        app.progress = None;
        let shown = assign_shown(&app);
        if !shown.contains("working… · the screen answers when the command ends")
            || shown.contains('%')
        {
            panic!("no frame held: the busy text is unchanged: {shown:?}");
        }
    }

    #[test]
    fn t10_assign_draw_of_an_empty_entry_list_shows_the_leave_row() {
        let mut app = TuiApp::new();
        app.mode = Mode::Assign(AssignScreen::new(Vec::new(), Vec::new()));
        let backend = ratatui::backend::TestBackend::new(40, 12);
        let mut terminal = ratatui::Terminal::new(backend).expect("a TestBackend terminal");
        terminal
            .draw(|frame| app.draw(frame))
            .expect("the empty assign draw");
        let buffer = terminal.backend().buffer();
        let shown: String = (0..12)
            .map(|y| {
                (0..40)
                    .map(|x| String::from(buffer.cell((x, y)).expect("a cell").symbol()))
                    .collect::<String>()
            })
            .collect();
        if !shown.contains("nothing unclassified") {
            panic!("the empty list draws its leave row: {shown:?}");
        }
        if !shown.contains("no categories listed") {
            panic!("the empty category list says so: {shown:?}");
        }
    }
}
