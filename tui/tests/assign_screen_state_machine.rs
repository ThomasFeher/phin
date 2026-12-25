// ============================================================================
// T10 — the assign screen's state machine: a scripted KeyInfo sequence answers
// the pinned `ScreenAction` ORDER (`SetCategory` + `Refresh` for the picked
// category; `AddCategoryNew` + `Refresh` for the typed name, the EMPTY name
// committing nothing), the picks clamp into the refreshed lists, and `Esc`
// leaves back to `Mode::Prompt` — NEVER ending the interface.
// ============================================================================

use std::collections::VecDeque;

use cli::session::Outcome;
use proto::command::Command;
use proto::event::Event;
use tui::app::AssignScreen;
use tui::app::CategoryRow;
use tui::app::Control;
use tui::app::Focus;
use tui::app::KeyInfo;
use tui::app::Mode;
use tui::app::ScreenAction;
use tui::app::TuiApp;
use tui::app::UnclassifiedRow;
use tui::model::Activity;
use tui::model::CommandRunner;
use tui::model::SessionModel;
use tui::model::TuiError;

/// The machine test is PURE: [`AssignScreen::handle`] answers the actions and
/// runs NOTHING (the runner never even exists in this half).
#[test]
fn assign_screen_state_machine() {
    let mut screen = AssignScreen::new(
        vec![UnclassifiedRow {
            id: String::from("1"),
            date: String::from("2024-01-24"),
            amount: -123456,
            currency: String::from("EUR"),
            description: String::from("MEGA MART 04"),
            counterparty: String::from("MEGA MART"),
        }],
        vec![
            CategoryRow {
                path: String::from("food"),
            },
            CategoryRow {
                path: String::from("leisure:chores"),
            },
        ],
    );
    // Tab+Down+Enter: the picked entry goes on the picked category.
    assert_eq!(screen.handle(KeyInfo::Tab), Vec::<ScreenAction>::new());
    assert_eq!(screen.handle(KeyInfo::Down), Vec::<ScreenAction>::new());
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
    // `n`+typing+Enter: the NEW category first (add before set, pinned),
    // and the Refresh after every mutation.
    assert_eq!(
        screen.handle(KeyInfo::Char('n')),
        Vec::<ScreenAction>::new()
    );
    assert_eq!(screen.focus, Focus::NameInput);
    for ch in "groceries".chars() {
        assert_eq!(screen.handle(KeyInfo::Char(ch)), Vec::<ScreenAction>::new());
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
    // Esc in the name input closes it WITHOUT a command.
    screen.handle(KeyInfo::Char('n'));
    screen.handle(KeyInfo::Char('x'));
    assert_eq!(screen.handle(KeyInfo::Escape), Vec::<ScreenAction>::new());
    assert!(screen.name_input.is_none());
    assert_eq!(screen.focus, Focus::CategoryList);
    // The empty name commits nothing and the input STAYS open.
    screen.handle(KeyInfo::Char('n'));
    assert_eq!(screen.handle(KeyInfo::Enter), Vec::<ScreenAction>::new());
    assert!(screen.name_input.is_some());
}

/// A runner that answers EVERY fetch with an empty payload (no `tables`
/// key): the screen opens EMPTY, which is the machine test's route into
/// `Mode::Assign` without touching a fixture (T4's split seam: the outcome
/// is queued at `start` and the app's pump drains it at once).
struct EmptyRunner {
    pending: VecDeque<Activity>,
}

impl CommandRunner for EmptyRunner {
    fn start(&mut self, command: Command) -> Result<(), TuiError> {
        let name = match &command {
            Command::ListUnclassified(_year) => "list-unclassified",
            Command::ListCategories => "list-categories",
            _other => "other",
        };
        self.pending
            .push_back(Activity::Outcome(Outcome::Done(Event::Result(
                name.to_string(),
                serde_json::Map::new(),
            ))));
        return Ok(());
    }

    fn poll(&mut self) -> Option<Activity> {
        return self.pending.pop_front();
    }
}

/// The leave keys are the APP's decision (`Mode::Assign` is the app's): the
/// test's `Esc` returns to `Mode::Prompt` and the machine NEVER breaks the
/// interface (`q` there too, and even the `Enter` of an empty entry list).
#[test]
fn assign_screen_esc_and_q_return_to_prompt_never_breaking() {
    let mut app = TuiApp::new();
    let mut model = SessionModel { out: Vec::new() };
    let mut runner = EmptyRunner {
        pending: VecDeque::new(),
    };
    let open = |app: &mut TuiApp, model: &mut SessionModel, runner: &mut EmptyRunner| {
        for ch in "assign-categories".chars() {
            assert_eq!(
                app.handle_key(KeyInfo::Char(ch), model, runner),
                Control::Continue
            );
        }
        assert_eq!(
            app.handle_key(KeyInfo::Enter, model, runner),
            Control::Continue
        );
        if !matches!(app.mode, Mode::Assign(_)) {
            panic!("the token opens the assign screen");
        }
    };
    open(&mut app, &mut model, &mut runner);
    // The fetch on OPEN happened (always-fetch rule), the screen is empty.
    if let Mode::Assign(screen) = &app.mode {
        assert!(screen.entries.is_empty());
    } else {
        unreachable!("just asserted");
    }
    // Esc: back to the prompt, the interface alive.
    assert_eq!(
        app.handle_key(KeyInfo::Escape, &mut model, &mut runner),
        Control::Continue
    );
    assert_eq!(app.mode, Mode::Prompt);
    // `q` there too (and it is NOT the local quit of the prompt either).
    open(&mut app, &mut model, &mut runner);
    assert_eq!(
        app.handle_key(KeyInfo::Char('q'), &mut model, &mut runner),
        Control::Continue
    );
    assert_eq!(app.mode, Mode::Prompt);
    // The Enter of the EMPTY entry list leaves too (the plan's edge case),
    // and so do Ctrl-C / Ctrl-D on that screen (never a Break: T10 pins
    // leaving, D9 pins the daemon untouched).
    open(&mut app, &mut model, &mut runner);
    assert_eq!(
        app.handle_key(KeyInfo::Enter, &mut model, &mut runner),
        Control::Continue
    );
    assert_eq!(app.mode, Mode::Prompt);
    open(&mut app, &mut model, &mut runner);
    for key in [KeyInfo::CtrlC, KeyInfo::CtrlD] {
        if matches!(key, KeyInfo::CtrlD) {
            open(&mut app, &mut model, &mut runner);
        }
        assert_eq!(
            app.handle_key(key, &mut model, &mut runner),
            Control::Continue
        );
        assert_eq!(app.mode, Mode::Prompt);
    }
}
