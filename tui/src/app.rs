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

use crate::model::CommandRunner;
use crate::model::SessionModel;
use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::text::Text;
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
    /// PageUp: scroll the log one page up.
    PageUp,
    /// PageDown: scroll the log one page down.
    PageDown,
    /// Ctrl-C: with empty input, end the interface; with input, clear it.
    CtrlC,
    /// Ctrl-D: with empty input, end the interface; with input, clear it.
    CtrlD,
    /// Any other key: no change.
    Other,
}

/// Which screen the app shows. [`Mode::Prompt`] is the whole of T9; T10
/// (the category-assignment screen) adds its mode here.
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    /// The one mode of T9: the input line below the log.
    Prompt,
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
    /// The screen mode: [`Mode::Prompt`] for the whole of T9.
    pub mode: Mode,
    /// The rows a [`KeyInfo::PageUp`] / [`KeyInfo::PageDown`] scrolls by:
    /// the log-pane height the binary knows (terminal height minus the
    /// input row). `draw` never needs it; the scroll keys do.
    pub page_height: usize,
    /// How many rows the log is scrolled BACK from its bottom. `0` means
    /// "stuck to the bottom" (the smart scroll: new entries keep the bottom
    /// view while this is `0`, and a scrolled-back reader is not yanked).
    scrollback: usize,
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
        };
    }

    /// The ONE entry point of input: apply one key press. Enter flushes the
    /// input line through [`SessionModel::handle_line`] (the EXACT REPL
    /// semantics: empty line does nothing, `quit`/`exit` end locally, every
    /// other line is one command through the runner) and drains the model's
    /// fresh `out` into the log; a local end answers [`Control::Break`].
    pub fn handle_key(
        &mut self,
        key: KeyInfo,
        model: &mut SessionModel,
        runner: &mut dyn CommandRunner,
    ) -> Control {
        match key {
            KeyInfo::Char(ch) => {
                self.input.insert(self.cursor, ch);
                self.cursor += 1;
            }
            KeyInfo::Enter => {
                let line: String = self.input.iter().collect();
                self.input.clear();
                self.cursor = 0;
                let alive = model.handle_line(line.as_str(), runner);
                self.take_model_output(model);
                if !alive {
                    // The local `quit`/`exit` (or the empty-line check the
                    // model does) ending the interface — D9: nothing ran.
                    return Control::Break;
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
            KeyInfo::Other => {}
        }
        return Control::Continue;
    }

    /// Render the two panes: the log filling everything above the input row,
    /// bottom-aligned (the smart scroll: the newest rows unless the reader
    /// scrolled back with PageUp), and the input row below with the cursor
    /// positioned inside it.
    pub fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        let layout = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]);
        let [log_area, input_area] = layout.areas(area);

        // The log pane: the display rows of the entries (a multi-line entry
        // splits into rows here), the visible window of `scrollback` rows
        // from the bottom, padded on top so a short log sits BOTTOM-aligned.
        let rows = self.flat_rows();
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
    use proto::event::Event;

    /// The scripted runner of these tests: it records the COMMANDS (as debug
    /// text, the commands are not readable another way here) and answers the
    /// scripted outcome, one script entry per call, exactly the
    /// `tui_lifecycle` fake's job in miniature.
    struct FakeRunner {
        script: Vec<Outcome>,
        commands: Vec<String>,
    }

    impl FakeRunner {
        fn new(script: Vec<Outcome>) -> FakeRunner {
            return FakeRunner {
                script: script,
                commands: Vec::new(),
            };
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&mut self, command: Command, _on_event: &mut dyn FnMut(&Event)) -> Outcome {
            self.commands.push(format!("{command:?}"));
            if self.commands.len() - 1 < self.script.len() {
                // The closed stream of a `shutdown`: the scripted answer.
                return self.script.swap_remove(self.commands.len() - 1);
            }
            return Outcome::Ended;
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
}
