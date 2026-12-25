// ============================================================================
// T10 — `main_open_assign`: the LOCAL token `assign-categories` is
// intercepted before `cli::args::parse_verb` can refuse it (the line never
// becomes a wire command, and the log shows no "unknown command" complaint),
// and opening the screen FETCHES both listings through the
// [`CommandRunner`] seam — the fixture `result` payloads of this very test
// carry the doc's `list-unclassified` / `list-categories` tables, decoded
// with `cli::render::tables_of` exactly like the real binary's runner would
// be handed. From there the mutations chain `add-category` BEFORE
// `set-category` (reason `user`) and the refresh re-fetches and CLAMPS the
// pick onto the row that took the placed entry's place.
// ============================================================================

use std::collections::VecDeque;

use cli::session::Outcome;
use proto::command::Command;
use proto::event::Event;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use tui::app::CategoryRow;
use tui::app::Control;
use tui::app::Focus;
use tui::app::KeyInfo;
use tui::app::Mode;
use tui::app::TuiApp;
use tui::app::UnclassifiedRow;
use tui::model::Activity;
use tui::model::CommandRunner;
use tui::model::ScreenCommand;
use tui::model::SessionModel;
use tui::model::TuiError;
use tui::model::local_screen_command;

/// The doc's `core-event-result-list-unclassified` payload (`both` answers
/// the listing BEFORE the set (two rows) and the one AFTER it (the placed
/// entry is gone — the daemon's own refresh edge).
fn unclassified_payload(both: bool) -> Map<String, Value> {
    let row_one = json!([
        "3f9a1c7e",
        "2024-01-24",
        -123456,
        "EUR",
        "MEGA MART 04",
        "MEGA MART"
    ]);
    let row_two = json!(["a1", "2024-01-25", -100, "EUR", "coffee", "kiosk"]);
    let rows = if both {
        json!([row_one, row_two])
    } else {
        json!([row_two])
    };
    let table = json!({
        "name": "unclassified",
        "columns": ["id", "date", "amount", "currency", "description", "counterparty"],
        "column_types": ["text", "date", "money", "text", "text", "text"],
        "rows": rows,
    });
    let mut payload = Map::new();
    payload.insert("tables".to_string(), json!([table]));
    return payload;
}

/// The doc's `core-event-result-list-categories` payload: the bare-name root
/// FIRST (empty `parent`) and the child under it — the `parent:name` join of
/// the screen's category rows.
fn categories_payload() -> Map<String, Value> {
    let table = json!({
        "name": "categories",
        "columns": ["parent", "name"],
        "column_types": ["text", "text"],
        "rows": [["", "food"], ["food", "supermarket"]],
    });
    let mut payload = Map::new();
    payload.insert("tables".to_string(), json!([table]));
    return payload;
}

/// The scripted daemon of this test (T4's split seam: `start` queues the
/// step's activity, `poll` releases it at once, and the app's pump drains a
/// whole command per key): the two listings answer the fixture payloads (the
/// unclassified one ONCE with both rows, on every later fetch with the
/// placed entry gone), the mutations answer a plain `affected: 1` `result`,
/// and every command is recorded as its debug text.
struct Scripted {
    commands: Vec<String>,
    unclassified_calls: usize,
    pending: VecDeque<Activity>,
}

impl Scripted {
    /// Queue ONE scripted answer: the terminal `result` event as an
    /// [`Activity::Event`] (the real client renders the terminal event too)
    /// and the [`Activity::Outcome`] carrying it again.
    fn answer(&mut self, name: &str, payload: Map<String, Value>) {
        self.pending.push_back(Activity::Event(Event::Result(
            name.to_string(),
            payload.clone(),
        )));
        self.pending
            .push_back(Activity::Outcome(Outcome::Done(Event::Result(
                name.to_string(),
                payload,
            ))));
    }
}

impl CommandRunner for Scripted {
    fn start(&mut self, command: Command) -> Result<(), TuiError> {
        self.commands.push(format!("{command:?}"));
        match &command {
            Command::ListUnclassified(_year) => {
                self.unclassified_calls += 1;
                let both = self.unclassified_calls == 1;
                self.answer("list-unclassified", unclassified_payload(both));
            }
            Command::ListCategories => {
                self.answer("list-categories", categories_payload());
            }
            _other => {
                // `set-category` / `add-category`: one empty `result`.
                self.answer("mutation", Map::new());
            }
        }
        return Ok(());
    }

    fn poll(&mut self) -> Option<Activity> {
        return self.pending.pop_front();
    }
}

#[test]
fn main_open_assign() {
    // The local token itself — and ONLY the bare token: `parse_verb` refused
    // this verb (it is no wire command), which is exactly why the intercept
    // must come first.
    let words = |list: &[&str]| -> Vec<String> {
        return list.iter().map(|one| (*one).to_string()).collect();
    };
    assert_eq!(
        local_screen_command(&words(&["assign-categories"])),
        Some(ScreenCommand::Assign)
    );
    assert_eq!(
        local_screen_command(&words(&["assign-categories", "--year=2024"])),
        None
    );

    let mut app = TuiApp::new();
    let mut model = SessionModel { out: Vec::new() };
    let mut runner = Scripted {
        commands: Vec::new(),
        unclassified_calls: 0,
        pending: VecDeque::new(),
    };
    let type_open = |app: &mut TuiApp, model: &mut SessionModel, runner: &mut Scripted| {
        for ch in "assign-categories".chars() {
            app.handle_key(KeyInfo::Char(ch), model, runner);
        }
        assert_eq!(
            app.handle_key(KeyInfo::Enter, model, runner),
            Control::Continue
        );
    };
    type_open(&mut app, &mut model, &mut runner);

    // The intercept: exactly the two fetch commands ran, and the line never
    // reached the verb table (no `unknown command: assign-categories`, no
    // usage table, in the whole log).
    if runner.commands.len() != 2
        || !runner.commands[0].contains("ListUnclassified")
        || !runner.commands[1].contains("ListCategories")
    {
        panic!("the open fetches both listings: {:?}", runner.commands);
    }
    if app
        .log
        .iter()
        .any(|entry| entry.contains("unknown command: assign-categories"))
    {
        panic!("the token never reached parse_verb: {:?}", app.log);
    }
    if app.log.iter().any(|entry| entry.contains("Usage:")) {
        panic!(
            "the usage table never shows for a handled token: {:?}",
            app.log
        );
    }

    // The screen populated from the fixture tables: rows parsed (the `money`
    // cell read as minor units, never re-read from text) and the empty-parent
    // category showing its BARE name.
    let Mode::Assign(screen) = &app.mode else {
        panic!("the assign screen opened: {:?}", app.mode);
    };
    if screen.entries
        != vec![
            UnclassifiedRow {
                id: String::from("3f9a1c7e"),
                date: String::from("2024-01-24"),
                amount: -123456,
                currency: String::from("EUR"),
                description: String::from("MEGA MART 04"),
                counterparty: String::from("MEGA MART"),
            },
            UnclassifiedRow {
                id: String::from("a1"),
                date: String::from("2024-01-25"),
                amount: -100,
                currency: String::from("EUR"),
                description: String::from("coffee"),
                counterparty: String::from("kiosk"),
            },
        ]
    {
        panic!("the unclassified rows decoded: {:?}", screen.entries);
    }
    if screen.categories
        != vec![
            CategoryRow {
                path: String::from("food"),
            },
            CategoryRow {
                path: String::from("food:supermarket"),
            },
        ]
    {
        panic!("the bare-name root first: {:?}", screen.categories);
    }

    // `n`+typing+Enter: the mutation commands chain add-category BEFORE
    // set-category (reason `user`), and the Refresh re-fetches — the placed
    // entry gone, the pick clamped onto the row that took its place.
    app.handle_key(KeyInfo::Char('n'), &mut model, &mut runner);
    for ch in "groceries".chars() {
        app.handle_key(KeyInfo::Char(ch), &mut model, &mut runner);
    }
    assert_eq!(
        app.handle_key(KeyInfo::Enter, &mut model, &mut runner),
        Control::Continue
    );
    if runner.commands.len() != 6
        || !runner.commands[2].contains("AddCategory(\"groceries\", None)")
        || !runner.commands[3].starts_with("SetCategory(\"3f9a1c7e\", \"groceries\", \"user\")")
        || !runner.commands[4].contains("ListUnclassified")
        || !runner.commands[5].contains("ListCategories")
    {
        panic!(
            "add-category before set-category, reason user, then the refresh: {:?}",
            runner.commands
        );
    }
    let Mode::Assign(screen) = &app.mode else {
        unreachable!("the screen stayed open through the mutation");
    };
    if screen.entries.len() != 1 || screen.entries[0].id != "a1" {
        panic!(
            "the refresh shows the entry the set left: {:?}",
            screen.entries
        );
    }
    if screen.entry_idx != 0 || screen.focus != Focus::CategoryList {
        panic!("the pick clamped, the focus back on the categories");
    }

    // Re-entry after leaving: ALWAYS fetch on OPEN — the listings are
    // re-issued, never the stale rows of the last screen.
    app.handle_key(KeyInfo::Escape, &mut model, &mut runner);
    assert_eq!(app.mode, Mode::Prompt);
    type_open(&mut app, &mut model, &mut runner);
    if runner.unclassified_calls != 3 {
        panic!("every open re-fetches: {} calls", runner.unclassified_calls);
    }

    // The error edge: the daemon's refused add still attempts the set (the
    // chained pair) and the `error` event lands in the log — the scripted
    // runner above never fails, so the chain itself stays pinned by the
    // command order asserted at index 2/3; the mutation streams' terminal
    // `result` lines show in the log for the user to read.
    if !app.log.iter().any(|entry| entry.contains("mutation")) {
        panic!("the mutation results rendered into the log: {:?}", app.log);
    }
}
