// ============================================================================
// Plan item 6.5 — THE GUI MODEL, HEADLESS (no window, no core process, no
// scratch, no I/O beyond reading the protocol doc and the model's own source).
//
// The acceptance of 6.5 is this file: the events log rendered from the doc's
// own example lines (the same source the `cli` render tests and the `tui`
// lifecycle test read), the structured extraction the view shows (pending
// ids, `affected`, the analyze tables), the Inputs -> D1 verbs mapping, and
// the headless hygiene gate — the plan's "model/view split so the view is
// testable without a window" pins that `src/model.rs` reaches for NO window
// toolkit and no I/O of its own, checked by grepping the module's source.
// ============================================================================

use gui::model::AnalysisChoice;
use gui::model::CategoryRow;
use gui::model::Inputs;
use gui::model::ProgressSnapshot;
use gui::model::UiModel;
use gui::model::UnclassifiedRow;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::command::Command;
use proto::command::ConfirmTarget;
use proto::event::Event;

// ----------------------------------------------------------------------------
// The doc reader: the pinned event lines come from the protocol doc, the test
// MIRRORS the doc reading of the `cli` render tests and the `tui` lifecycle
// test (its own copy, so no test depends on another package's file).
// ----------------------------------------------------------------------------

/// Read the core protocol doc from the `gui` package directory or the
/// workspace root, whichever the test binary was started from.
fn read_doc() -> String {
    match std::fs::read_to_string("../doc/architecture/core-protocol.md") {
        Ok(text) => {
            return text;
        }
        Err(_reason) => match std::fs::read_to_string("doc/architecture/core-protocol.md") {
            Ok(text) => {
                return text;
            }
            Err(_other) => {
                panic!(
                    "cannot open doc/architecture/core-protocol.md from the gui package directory or the workspace root"
                );
            }
        },
    }
}

/// The JSON line of the fenced `test-example` block that the marker `id`
/// introduces.
fn doc_example(id: &str) -> String {
    let text = read_doc();
    let marker = format!("<!-- test-example id={id} -->");
    let mut seen_marker = false;
    let mut inside_fence = false;
    for line in text.lines() {
        if !seen_marker {
            if line.trim() == marker.as_str() {
                seen_marker = true;
            }
            continue;
        }
        if line.starts_with("```") {
            if inside_fence {
                break;
            }
            inside_fence = true;
            continue;
        }
        if inside_fence {
            return line.to_string();
        }
    }
    panic!("doc/architecture/core-protocol.md holds no fenced example for the marker id={id}");
}

/// Decode one wire line into its OUTBOUND event: the doc examples are the
/// source, `proto::codec` is the reader, exactly like the `cli` render tests.
fn decode_event(line: &str) -> Event {
    match decode_line(line) {
        Err(reason) => {
            panic!(
                "the pinned line must decode: {line} — {}",
                proto::codec::error_text(&reason)
            );
        }
        Ok(Message::Inbound(command)) => {
            panic!("the pinned line is a command, not an event: {command:?}");
        }
        Ok(Message::Outbound(event)) => {
            return event;
        }
    }
}

// ----------------------------------------------------------------------------
// The acceptance: the events log, the structured fields, the mapping, the
// hygiene gate.
// ----------------------------------------------------------------------------

#[test]
fn events_render_into_log() {
    // Every event the daemon sent is ONE rendered line, in order, by the shared `cli::render::render_event` (D4) — EXCEPT a `progress` frame, whose line is trimmed from the log (D2-A, T1): the view has the structured snapshot, the log does not repeat the fraction.
    // The assertion compares against the very same renderer on the very same doc lines.
    let ids = [
        "core-handshake-response",
        "core-event-progress",
        "core-event-log",
        "core-event-result-import",
        "core-event-error",
        "core-event-cancelled",
    ];
    let mut model = UiModel::new();
    let mut expected = Vec::<String>::new();
    for id in ids {
        let event = decode_event(doc_example(id).as_str());
        if !matches!(event, Event::Progress(..)) {
            expected.push(cli::render::render_event(&event));
        }
        model.apply_event(&event);
    }
    assert_eq!(model.events, expected);
    assert_eq!(model.events.len(), ids.len() - 1);
    // A couple of exact lines pinned by hand too, so a drift in the shared
    // renderer is caught here and not only in the `cli` suite.
    assert_eq!(model.events[0], "hello core-1 protocol 1");
    assert_eq!(model.events[1], "log info probe: bank_a importer supported");
    assert_eq!(model.events[2], "import: added=12; annotations=3; linked=2");
    // Events that are no `result` grow NO structured field.
    assert_eq!(model.pending, Vec::<String>::new());
    assert_eq!(model.affected, None);
    assert_eq!(model.last_tables, None);
}

// ----------------------------------------------------------------------------
// T5 (issue #21): the LIVE status/busy fields, pinned headless — the exact
// strings of the working/progress/outcome lines, and the pinned IGNORE of
// submits while a command runs.
// ----------------------------------------------------------------------------

#[test]
fn live_status_and_busy_track_a_running_command() {
    // The pinned START of a live command is the Gui's forward: the working
    // line and `busy` travel together (pinned here by construction, exactly
    // as `forward_commands` sets them).
    let mut model = UiModel::new();
    model.busy = true;
    model.status = "working: analyze…".to_string();
    // Every `progress` event REWRITES the status with its rendered line and
    // `busy` STAYS set: the command is still running, and a phase may end
    // with done < total — nothing here waits for done == total (the
    // reviewer note of issue #21).
    let progress = decode_event(doc_example("core-event-progress").as_str());
    model.apply_event(&progress);
    assert_eq!(model.status, "progress import 12/30 bank_a.pdf");
    assert_eq!(model.busy, true);
    // A `log` event appends to the log ONLY — the status line stands.
    let log = decode_event(doc_example("core-event-log").as_str());
    model.apply_event(&log);
    assert_eq!(model.status, "progress import 12/30 bank_a.pdf");
    assert_eq!(model.busy, true);
    // The outcome clears `busy` and sets the pinned done line — the SAME
    // strings the pre-T5 blocking runner set at command end.
    let result = decode_event(doc_example("core-event-result-import").as_str());
    model.apply_outcome(&cli::session::Outcome::Done(result));
    assert_eq!(model.status, "done");
    assert_eq!(model.busy, false);
    // An `error`-terminated command, and the lost line keeps the shape the
    // startup failure already used.
    model.busy = true;
    model.apply_outcome(&cli::session::Outcome::Error(decode_event(
        doc_example("core-event-error").as_str(),
    )));
    assert_eq!(model.status, "error");
    assert_eq!(model.busy, false);
    model.busy = true;
    model.apply_outcome(&cli::session::Outcome::Lost(
        "the connection broke".to_string(),
    ));
    assert_eq!(model.status, "lost: the connection broke");
    assert_eq!(model.busy, false);
}

// ----------------------------------------------------------------------------
// T1 (GUI progress bar): the structured progress snapshot — the latest wire frame retained raw, the D2-A log trim, and the outcome clear.
// The view (T2) reads `UiModel::progress`; nothing here computes a percentage.
// ----------------------------------------------------------------------------

#[test]
fn progress_snapshot_tracks_latest_frame_across_phase_reset() {
    let mut model = UiModel::new();
    // Frame 1: import 25/30 with a file in hand.
    model.apply_event(&Event::Progress(
        "import".to_string(),
        25,
        30,
        Some("bank_a.pdf".to_string()),
        None,
    ));
    assert_eq!(
        model.progress,
        Some(ProgressSnapshot {
            cmd: "import".to_string(),
            done: 25,
            total: 30,
            file: Some("bank_a.pdf".to_string()),
            unit: None,
        })
    );
    // The status rewrite stands unchanged: the rendered line, byte-identical.
    assert_eq!(model.status, "progress import 25/30 bank_a.pdf");
    // Frame 2: a NEW phase — the cmd changes and `done` resets.
    // The latest frame replaces unconditionally (no monotonicity check in the model).
    model.apply_event(&Event::Progress("analyze".to_string(), 1, 40, None, None));
    assert_eq!(
        model.progress,
        Some(ProgressSnapshot {
            cmd: "analyze".to_string(),
            done: 1,
            total: 40,
            file: None,
            unit: None,
        })
    );
    assert_eq!(model.status, "progress analyze 1/40");
}

#[test]
fn progress_then_error_clears_snapshot_and_busy() {
    // A progress frame on a busy model snapshots; the `error` outcome clears
    // the snapshot AND `busy`, and the status says "error".
    let mut model = UiModel::new();
    model.busy = true;
    model.apply_event(&Event::Progress(
        "import".to_string(),
        12,
        30,
        Some("bank_a.pdf".to_string()),
        None,
    ));
    assert_eq!(
        model.progress,
        Some(ProgressSnapshot {
            cmd: "import".to_string(),
            done: 12,
            total: 30,
            file: Some("bank_a.pdf".to_string()),
            unit: None,
        })
    );
    model.apply_outcome(&cli::session::Outcome::Error(decode_event(
        doc_example("core-event-error").as_str(),
    )));
    assert_eq!(model.progress, None);
    assert_eq!(model.busy, false);
    assert_eq!(model.status, "error");

    // Every OTHER outcome kind clears the snapshot the same way (fresh model
    // per kind): Done (incl. a folded Cancelled), Ended, Lost.
    let cases = [
        (
            cli::session::Outcome::Done(decode_event(
                doc_example("core-event-result-import").as_str(),
            )),
            "done",
        ),
        (cli::session::Outcome::Ended, "ended: daemon shut down"),
        (
            cli::session::Outcome::Lost("the connection broke".to_string()),
            "lost: the connection broke",
        ),
    ];
    for (outcome, status) in cases {
        let mut model = UiModel::new();
        model.busy = true;
        model.apply_event(&Event::Progress(
            "import".to_string(),
            12,
            30,
            Some("bank_a.pdf".to_string()),
            None,
        ));
        assert!(model.progress.is_some());
        model.apply_outcome(&outcome);
        assert_eq!(model.progress, None);
        assert_eq!(model.busy, false);
        assert_eq!(model.status, status);
    }
}

#[test]
fn scoring_phase_ending_below_total_keeps_snapshot() {
    let mut model = UiModel::new();
    // A scoring phase can end with done < total: the snapshot stands at the
    // last frame (nothing waits for done == total — issue #21).
    model.apply_event(&Event::Progress("analyze".to_string(), 3, 10, None, None));
    assert_eq!(
        model.progress,
        Some(ProgressSnapshot {
            cmd: "analyze".to_string(),
            done: 3,
            total: 10,
            file: None,
            unit: None,
        })
    );
    // A milestone `log` line leaves the snapshot standing (the log is no
    // longer the fraction's carrier).
    model.apply_event(&Event::Log(
        "info".to_string(),
        "analyze: 3 of 10 rows scored".to_string(),
    ));
    assert_eq!(
        model.progress,
        Some(ProgressSnapshot {
            cmd: "analyze".to_string(),
            done: 3,
            total: 10,
            file: None,
            unit: None,
        })
    );
}

#[test]
fn progress_with_zero_total_is_indeterminate() {
    // A `total <= 0` frame is indeterminate: no snapshot (defensive — the
    // wire normally emits NOTHING for an indeterminate phase).
    let mut model = UiModel::new();
    model.apply_event(&Event::Progress("import".to_string(), 0, 0, None, None));
    assert_eq!(model.progress, None);
    // A real frame then a total=0 frame: the snapshot is CLEARED, not kept.
    model.apply_event(&Event::Progress("import".to_string(), 5, 10, None, None));
    assert!(model.progress.is_some());
    model.apply_event(&Event::Progress("import".to_string(), 0, 0, None, None));
    assert_eq!(model.progress, None);
    // A negative total is indeterminate too (the model stores raw, never
    // panics, never computes a fraction).
    model.apply_event(&Event::Progress("import".to_string(), 5, 10, None, None));
    model.apply_event(&Event::Progress("import".to_string(), 2, -1, None, None));
    assert_eq!(model.progress, None);
}

#[test]
fn progress_lines_are_not_logged_but_status_rewrites() {
    // The D2-A trim: the progress line NEVER reaches the log — the view has
    // the structured snapshot — while the status rewrite stands unchanged.
    let mut model = UiModel::new();
    model.apply_event(&Event::Progress(
        "import".to_string(),
        12,
        30,
        Some("bank_a.pdf".to_string()),
        None,
    ));
    assert!(model.events.is_empty());
    assert_eq!(model.status, "progress import 12/30 bank_a.pdf");
    // Every other variant still pushes its rendered line.
    model.apply_event(&Event::Log(
        "info".to_string(),
        "probe: bank_a importer supported".to_string(),
    ));
    model.apply_event(&decode_event(
        doc_example("core-event-result-import").as_str(),
    ));
    assert_eq!(model.events.len(), 2);
    assert_eq!(model.events[0], "log info probe: bank_a importer supported");
    assert_eq!(model.events[1], "import: added=12; annotations=3; linked=2");
}

#[test]
fn dispatches_while_busy_are_ignored_and_their_markers_consumed() {
    // The pinned T5 edge: buttons while a command runs ask for NOTHING (no
    // cancel plumbing exists), and the `assign` window's frame markers are
    // consumed even while busy — a click during a live command lands
    // NOWHERE, it is never queued for a later frame.
    let mut model = UiModel::new();
    model.busy = true;
    let mut inputs = Inputs {
        import_requested: true,
        import_path: "bank_a.pdf".to_string(),
        analyze_requested: true,
        analyze_name: "annual".to_string(),
        report_markdown_requested: true,
        list_requested: true,
        set_category_requested: true,
        set_category_id: "tX-1".to_string(),
        set_category_category: "cat".to_string(),
        confirm_requested: true,
        confirm_annotation: "a-1".to_string(),
        confirm_ref: "l-1".to_string(),
        assign_open: true,
        assign_pick: Some(0),
        assign_choose: Some("cat".to_string()),
        assign_new_submit: true,
        assign_new_name: "new".to_string(),
        assign_close: true,
        ..Inputs::default()
    };
    assert_eq!(model.dispatch_requests(&mut inputs), Vec::<Command>::new());
    // The markers stand over NO frame: every one is consumed as if clicked
    // into the void.
    assert_eq!(inputs.assign_open, false);
    assert_eq!(inputs.assign_close, false);
    assert_eq!(inputs.assign_pick, None);
    assert_eq!(inputs.assign_choose, None);
    assert_eq!(inputs.assign_new_submit, false);
    // The model's assign state stayed untouched too (the window never
    // opened on the strength of a click during a live command).
    assert_eq!(model.assign.open, false);
    // Idle again, the SAME inputs would dispatch — the short-circuit is the
    // `busy` flag alone, proven by flipping it (the fields the view
    // re-assigns every frame excepted, hence fresh markers).
    model.busy = false;
    inputs.assign_open = true;
    assert_eq!(
        model.dispatch_requests(&mut inputs),
        [
            Command::Import("bank_a.pdf".to_string()),
            Command::Analyze("annual".to_string(), None),
            Command::Report("markdown".to_string(), None),
            Command::ListPending,
            Command::SetCategory("tX-1".to_string(), "cat".to_string(), "user".to_string()),
            Command::ConfirmAnnotation("a-1".to_string(), ConfirmTarget::Id("l-1".to_string())),
            Command::ListUnclassified(None),
            Command::ListCategories
        ]
    );
}

#[test]
fn pending_list_extracted_from_result_payload() {
    // The doc's own `list-pending` result: the ids ARE the `annotation` keys,
    // in the order the daemon listed them.
    let mut model = UiModel::new();
    model.apply_event(&decode_event(
        doc_example("core-event-result-pending").as_str(),
    ));
    assert_eq!(model.pending, ["ann00000001".to_string()]);

    // The T4 shape with several entries: every entry's `annotation` key,
    // non-string entries and entries without one are skipped, not guessed at.
    let line = "{\"v\":1,\"event\":\"result\",\"cmd\":\"list-pending\",\"pending\":\
                 [{\"annotation\":\"ann00000001\",\"text\":\"PayPal\",\"source\":\"m.mbox\",\"confidence\":0.4},\
                  {\"annotation\":\"ann00000002\",\"text\":\"Amazon\",\"source\":\"s.csv\",\"confidence\":0.7},\
                  {\"text\":\"no id\",\"source\":\"x\",\"confidence\":0.1}]}";
    model.apply_event(&decode_event(line));
    assert_eq!(
        model.pending,
        ["ann00000001".to_string(), "ann00000002".to_string()]
    );

    // A listed EMPTY list clears the pending state (a confirmed or rejected
    // link is gone from the next listing), and a NON-list result leaves the
    // last listing standing.
    let empty = "{\"v\":1,\"event\":\"result\",\"cmd\":\"list-pending\",\"pending\":[]}";
    model.apply_event(&decode_event(empty));
    assert_eq!(model.pending, Vec::<String>::new());
    model.apply_event(&decode_event(
        doc_example("core-event-result-import").as_str(),
    ));
    assert_eq!(model.pending, Vec::<String>::new());
}

#[test]
fn affected_extracted_from_set_category_result() {
    // The doc example `core-event-result-affected`: `affected` is 183.
    let mut model = UiModel::new();
    model.apply_event(&decode_event(
        doc_example("core-event-result-affected").as_str(),
    ));
    assert_eq!(model.affected, Some(183));
    // A `result` without the key leaves the LAST count standing (it is a
    // history of the session, not a per-command snapshot).
    model.apply_event(&decode_event(
        doc_example("core-event-result-confirm").as_str(),
    ));
    assert_eq!(model.affected, Some(183));
}

#[test]
fn analyze_tables_captured_as_json() {
    // The analyze `tables` payload is kept as the wire delivered it (the view
    // shows plain rows, the model re-renders nothing).
    let mut model = UiModel::new();
    model.apply_event(&decode_event(
        doc_example("core-event-result-analyze").as_str(),
    ));
    match model.last_tables.as_ref() {
        None => {
            panic!("the analyze result's `tables` must be captured");
        }
        Some(tables) => {
            let list = match tables.as_array() {
                None => {
                    panic!("the tables are the JSON list the wire carried: {tables}");
                }
                Some(held) => held,
            };
            assert_eq!(list.len(), 1);
            assert!(
                list[0]["name"] == "biggest spendings 2024"
                    && list[0]["columns"][0] == "date"
                    && list[0]["rows"][0][2] == -123456,
                "the tables keep name, columns and rows verbatim: {tables}"
            );
        }
    }
}

#[test]
fn list_analyses_result_folds_into_choices() {
    // The doc's own `list-analyses` result (example id
    // `core-event-result-list-analyses`): five entries, `name` and `source`
    // taken exactly as the wire spells them — the four built-ins in the
    // daemon's order, the plugin-declared name after.
    let mut model = UiModel::new();
    model.apply_event(&decode_event(
        doc_example("core-event-result-list-analyses").as_str(),
    ));
    assert_eq!(
        model.analyses,
        [
            AnalysisChoice {
                name: "categories".to_string(),
                source: "builtin".to_string(),
            },
            AnalysisChoice {
                name: "cashflow".to_string(),
                source: "builtin".to_string(),
            },
            AnalysisChoice {
                name: "monthly-stats".to_string(),
                source: "builtin".to_string(),
            },
            AnalysisChoice {
                name: "biggest-spendings".to_string(),
                source: "builtin".to_string(),
            },
            AnalysisChoice {
                name: "expense-count".to_string(),
                source: "plugin".to_string(),
            },
        ]
    );

    // An entry whose `source` is of an unknown kind (a later daemon) or
    // which misses either key is SKIPPED, not guessed at; the known entry
    // stands, replacing the last listing.
    let forward = "{\"v\":1,\"event\":\"result\",\"cmd\":\"list-analyses\",\
                   \"analyses\":[{\"name\":\"categories\",\"source\":\"builtin\"},\
                                {\"name\":\"later-thing\",\"source\":\"tomorrow\"},\
                                {\"name\":\"no-source\"},\
                                {\"source\":\"plugin\"}]}";
    model.apply_event(&decode_event(forward));
    assert_eq!(
        model.analyses,
        [AnalysisChoice {
            name: "categories".to_string(),
            source: "builtin".to_string(),
        }]
    );

    // A listed NON-array (the wrong type) CLEARS the choices — the mirror
    // of the `pending` fold — while a result without the key at all leaves
    // the last listing standing (tested by the analyze example above, which
    // carries no `analyses` key at all).
    let wrong_type = "{\"v\":1,\"event\":\"result\",\"cmd\":\"list-analyses\",\"analyses\":7}";
    model.apply_event(&decode_event(wrong_type));
    assert_eq!(model.analyses, Vec::<AnalysisChoice>::new());
    model.apply_event(&decode_event(
        doc_example("core-event-result-analyze").as_str(),
    ));
    assert_eq!(model.analyses, Vec::<AnalysisChoice>::new());
}

#[test]
fn dispatch_maps_inputs_to_commands() {
    // Every field and flag set: the whole D1 verb set this window speaks, as
    // the exact typed commands — `analyze`/`report` with no `year`, and
    // every `set-category` with the reason "user".
    let mut all = Inputs {
        import_requested: true,
        import_path: "/data/statements/2024/bank_a.pdf".to_string(),
        analyze_requested: true,
        analyze_name: "biggest-spendings".to_string(),
        report_markdown_requested: true,
        list_requested: true,
        set_category_requested: true,
        set_category_id: "3f9a1c7e".to_string(),
        set_category_category: "food:supermarket".to_string(),
        confirm_requested: true,
        confirm_annotation: "ann00000001".to_string(),
        confirm_ref: "3f9a1c7e".to_string(),
        reject_toggle: false,
        ..Inputs::default()
    };
    let mut model = UiModel::new();
    assert_eq!(
        model.dispatch_requests(&mut all),
        [
            Command::Import("/data/statements/2024/bank_a.pdf".to_string()),
            Command::Analyze("biggest-spendings".to_string(), None),
            Command::Report("markdown".to_string(), None),
            Command::ListPending,
            Command::SetCategory(
                "3f9a1c7e".to_string(),
                "food:supermarket".to_string(),
                "user".to_string()
            ),
            Command::ConfirmAnnotation(
                "ann00000001".to_string(),
                ConfirmTarget::Id("3f9a1c7e".to_string())
            ),
        ]
    );

    // The reject toggle makes the annotation itself the whole command, with
    // the `ref` field unread.
    let mut reject = Inputs {
        confirm_requested: true,
        confirm_annotation: "ann00000002".to_string(),
        confirm_ref: "3f9a1c7e".to_string(),
        reject_toggle: true,
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut reject),
        [Command::ConfirmAnnotation(
            "ann00000002".to_string(),
            ConfirmTarget::Reject
        )]
    );

    // A clicked button whose fields are EMPTY is no command at all: an empty
    // frame sends nothing, and neither does a partly named verb.
    assert_eq!(
        model.dispatch_requests(&mut Inputs::default()),
        Vec::<Command>::new()
    );
    for mut partial in [
        Inputs {
            import_requested: true,
            ..Inputs::default()
        },
        Inputs {
            analyze_requested: true,
            ..Inputs::default()
        },
        Inputs {
            set_category_requested: true,
            set_category_id: "3f9a1c7e".to_string(),
            ..Inputs::default()
        },
        Inputs {
            confirm_requested: true,
            confirm_annotation: "ann00000002".to_string(),
            ..Inputs::default()
        },
    ] {
        assert_eq!(
            model.dispatch_requests(&mut partial),
            Vec::<Command>::new(),
            "a clicked button with empty fields runs nothing"
        );
    }

    // The two buttons that need no fields at all answer always.
    let mut buttons = Inputs {
        list_requested: true,
        report_markdown_requested: true,
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut buttons),
        [
            Command::Report("markdown".to_string(), None),
            Command::ListPending
        ]
    );
}

#[test]
fn browse_state_still_runs_nothing_when_closed() {
    // The browse popup is pure UI state: opening it and browsing a real directory asks for NO command — the popup never feeds `dispatch_requests`.
    // Only a filled path plus a clicked `import` sends one (the pinned import rule, unchanged by the popup).
    let mut model = UiModel::new();
    let mut inputs = Inputs::default();
    inputs.import_browse.open = true;
    inputs.import_browse.dir = "/tmp".to_string();
    assert!(model.dispatch_requests(&mut inputs).is_empty());

    inputs.import_path = "/tmp/statements/x.pdf".to_string();
    inputs.import_requested = true;
    match model.dispatch_requests(&mut inputs).as_slice() {
        [Command::Import(path)] => {
            assert_eq!(path, "/tmp/statements/x.pdf");
        }
        other => {
            panic!("the browse state asks for no command but the import rule, got {other:?}");
        }
    }

    // A closed popup is the default: `open` false, no listing held.
    assert!(!Inputs::default().import_browse.open);
    assert!(Inputs::default().import_browse.listing.is_empty());
}

// ----------------------------------------------------------------------------
// T7 — the `assign categories` window (D20): the button's refresh pair, the
// two `tables` listings folding into `assign`, the category click's command
// order, and the new-name submit's add-then-set-then-refresh order.
// ----------------------------------------------------------------------------

/// The `list-unclassified` result line carrying the given rows JSON under
/// the one `unclassified` table (the `analysis_host::json_of_table` shape,
/// mirrored from the doc example `core-event-result-list-unclassified`).
fn unclassified_result(rows_json: &str) -> String {
    return format!(
        "{{\"v\":1,\"event\":\"result\",\"cmd\":\"list-unclassified\",\"tables\":\
         [{{\"name\":\"unclassified\",\"columns\":[\"id\",\"date\",\"amount\",\"currency\",\"description\",\"counterparty\"],\"column_types\":\
         [\"text\",\"date\",\"money\",\"text\",\"text\",\"text\"],\"rows\":{rows_json}}}]}}"
    );
}

#[test]
fn assign_button_dispatches_refresh() {
    // The top-level button: exactly the two refreshes, in order (the
    // answers fold back through `apply_event`), and the window opens.
    let mut model = UiModel::new();
    assert!(!model.assign.open);
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut inputs),
        [Command::ListUnclassified(None), Command::ListCategories]
    );
    // Toggle-cleared: the marker is consumed the frame it was clicked, so
    // the window stands open and the very next frame asks for nothing.
    assert!(model.assign.open);
    assert!(!inputs.assign_open);
    assert_eq!(model.dispatch_requests(&mut inputs), Vec::<Command>::new());
}

#[test]
fn result_events_populate_assign_state() {
    let mut model = UiModel::new();
    // The doc's own `list-unclassified` result: one row, `money` parsed as
    // the INTEGER the wire carries.
    model.apply_event(&decode_event(
        doc_example("core-event-result-list-unclassified").as_str(),
    ));
    assert_eq!(
        model.assign.entries,
        [UnclassifiedRow {
            id: "3f9a1c7e".to_string(),
            date: "2024-01-24".to_string(),
            amount: -123456,
            currency: "EUR".to_string(),
            description: "MEGA MART 04".to_string(),
            counterparty: "MEGA MART".to_string(),
        }]
    );
    // The doc's own `list-categories` result: FILE ORDER kept, the root's
    // parent empty, the display path `parent:name` only with a parent.
    model.apply_event(&decode_event(
        doc_example("core-event-result-list-categories").as_str(),
    ));
    assert_eq!(
        model.assign.categories,
        [
            CategoryRow {
                parent: String::new(),
                name: "food".to_string(),
            },
            CategoryRow {
                parent: "food".to_string(),
                name: "supermarket".to_string(),
            },
        ]
    );
    assert_eq!(model.assign.categories[0].display_path(), "food");
    assert_eq!(
        model.assign.categories[1].display_path(),
        "food:supermarket"
    );

    // A second listing replaces the last: two good rows, and the rows of a
    // wrong shape (a non-integer `money`, a short row) skipped, not
    // guessed at — negative money keeps its sign.
    let rows = "[[\"a1\",\"2024-02-01\",-500,\"EUR\",\"x\",\"y\"],\
                [\"a2\",\"2024-02-02\",250,\"USD\",\"p\",\"q\"],\
                [\"a3\",\"2024-02-03\",\"5.5\",\"USD\",\"r\",\"s\"],\
                [\"a4\",\"2024-02-04\"]]";
    model.apply_event(&decode_event(unclassified_result(rows).as_str()));
    assert_eq!(
        model.assign.entries,
        [
            UnclassifiedRow {
                id: "a1".to_string(),
                date: "2024-02-01".to_string(),
                amount: -500,
                currency: "EUR".to_string(),
                description: "x".to_string(),
                counterparty: "y".to_string(),
            },
            UnclassifiedRow {
                id: "a2".to_string(),
                date: "2024-02-02".to_string(),
                amount: 250,
                currency: "USD".to_string(),
                description: "p".to_string(),
                counterparty: "q".to_string(),
            },
        ]
    );

    // The header-only listing (the year that holds none, and the list once
    // every entry has its category): an EMPTY list, the window's "nothing
    // unclassified" line.
    model.apply_event(&decode_event(unclassified_result("[]").as_str()));
    assert_eq!(model.assign.entries, Vec::<UnclassifiedRow>::new());

    // The `analyze` result's tables (neither listing's name) leave the
    // assign state standing — and the `last_tables` capture is gated to
    // `analyze` results (D2), so this analyze example re-captures while
    // the `list-unclassified` refreshes above never did.
    model.apply_event(&decode_event(
        doc_example("core-event-result-analyze").as_str(),
    ));
    assert_eq!(model.assign.entries, Vec::<UnclassifiedRow>::new());
    assert_eq!(model.assign.categories.len(), 2);
    assert!(model.last_tables.is_some());
}

#[test]
fn list_unclassified_result_does_not_overwrite_last_tables() {
    // Issue #34 / D2-B: the `last_tables` capture is gated to `analyze` results, so the assign window's post-assign refresh — a `list-unclassified` result — must NOT overwrite the tables block; the block keeps the last analyze result.
    // The 451 generated rows below ARE the wire size of the refresh that used to fill the block with one uncapped label per row — the reproducing test data of D5.
    let mut model = UiModel::new();
    // Seed the block with a small analyze result — the doc's own example,
    // the same feed `analyze_tables_captured_as_json` pins.
    model.apply_event(&decode_event(
        doc_example("core-event-result-analyze").as_str(),
    ));
    let (seeded_name, seeded_rows) = match model.last_tables.as_ref() {
        Some(tables) => match tables.as_array() {
            Some(held) => (
                held[0]["name"].to_string(),
                match held[0]["rows"].as_array() {
                    Some(rows) => rows.len(),
                    None => 0,
                },
            ),
            None => panic!("the analyze tables must be the JSON list the wire carried"),
        },
        None => panic!("the analyze result must capture its tables"),
    };
    let events_before = model.events.len();

    // The post-assign refresh: 451 unclassified rows in the exact wire
    // shape `unclassified_result` mirrors — six cells per row (text id,
    // date string, INTEGER money cell, three text cells).
    let mut rows_json = String::from("[");
    for index in 0..451 {
        if index > 0 {
            rows_json.push(',');
        }
        rows_json.push_str(&format!(
            "[\"tx-{index:04}\",\"2024-03-01\",-1000,\"EUR\",\"unclassified item {index}\",\"SHOP {index}\"]"
        ));
    }
    rows_json.push(']');
    model.apply_event(&decode_event(&unclassified_result(&rows_json)));

    // The block is UNCHANGED: still the seeded analyze table — same name,
    // same row count — NOT overwritten by the 451-row unclassified table.
    match model.last_tables.as_ref() {
        Some(tables) => match tables.as_array() {
            Some(held) => {
                assert_eq!(held[0]["name"].to_string(), seeded_name);
                assert_eq!(
                    held[0]["rows"].as_array().map(|rows| rows.len()),
                    Some(seeded_rows)
                );
            }
            None => panic!("the tables must stay the JSON list the wire carried"),
        },
        None => panic!("the refresh must not drop the analyze tables"),
    }
    // The 451 rows DID reach the assign path — the refresh feeds
    // `assign.entries` through the separate fold, so the generated rows
    // are real wire data, not rows the model skipped.
    assert_eq!(model.assign.entries.len(), 451);
    // Exactly ONE new log line — the `list-unclassified` result's
    // compact-JSON line (the `tables` key of a non-`analyze` result is an
    // unknown payload key, written as its compact JSON text).
    assert_eq!(model.events.len(), events_before + 1);
    match model.events.last() {
        Some(line) => assert!(
            line.starts_with("list-unclassified:"),
            "the refresh logs its compact-JSON result line: {line}"
        ),
        None => panic!("the refresh must log its result line"),
    }
}

#[test]
fn clicking_category_sends_set_then_refresh() {
    let mut model = UiModel::new();
    let rows = "[[\"3f9a1c7e\",\"2024-01-24\",-123456,\"EUR\",\"MEGA MART 04\",\"MEGA MART\"],\
                [\"9b00000f\",\"2024-02-02\",-1000,\"EUR\",\"cafe card\",\"CAFE\"]]";
    model.apply_event(&decode_event(unclassified_result(rows).as_str()));

    // The entry row clicked: `picked` moves, NO command is asked for, and
    // the marker is consumed the frame it was read.
    let mut inputs = Inputs {
        assign_pick: Some(1),
        ..Inputs::default()
    };
    assert_eq!(model.dispatch_requests(&mut inputs), Vec::<Command>::new());
    assert_eq!(model.assign.picked, Some(1));
    assert_eq!(inputs.assign_pick, None);

    // The clicked EXISTING category: `set-category` for the picked entry's
    // id with reason "user", then the refresh — the list never shows the
    // entry the assignment classifies away.
    let mut inputs = Inputs {
        assign_choose: Some("leisure:chores".to_string()),
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut inputs),
        [
            Command::SetCategory(
                "9b00000f".to_string(),
                "leisure:chores".to_string(),
                "user".to_string()
            ),
            Command::ListUnclassified(None),
        ]
    );
    assert_eq!(inputs.assign_choose, None);

    // The STALE `picked`: the refreshed list no longer holds the picked
    // entry (it got its category and left the list) ⇒ `picked` drops, never
    // a dangling or shifted index.
    let refreshed =
        "[[\"3f9a1c7e\",\"2024-01-24\",-123456,\"EUR\",\"MEGA MART 04\",\"MEGA MART\"]]";
    model.apply_event(&decode_event(unclassified_result(refreshed).as_str()));
    assert_eq!(model.assign.picked, None);
}

#[test]
fn new_category_sends_add_then_set_then_refresh() {
    let mut model = UiModel::new();
    // Open the window first (the D33 mechanism) — the edge cases assert
    // below that it stays open.
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    model.dispatch_requests(&mut inputs);
    assert!(model.assign.open);

    let rows = "[[\"3f9a1c7e\",\"2024-01-24\",-123456,\"EUR\",\"MEGA MART 04\",\"MEGA MART\"]]";
    model.apply_event(&decode_event(unclassified_result(rows).as_str()));
    let mut inputs = Inputs {
        assign_pick: Some(0),
        ..Inputs::default()
    };
    model.dispatch_requests(&mut inputs);
    assert_eq!(model.assign.picked, Some(0));

    // A REFUSED `add-category` (the duplicate) changes nothing about the
    // frame's ask: the error lands in the log, the window stays open, and
    // the `set-category` still fires with the duplicate name — it names a
    // valid node (the edge case, accepted here).
    let refused = "{\"v\":1,\"event\":\"error\",\"cmd\":\"add-category\",\"code\":\"invalid-parameter\",\"text\":\"category already exists\"}";
    model.apply_event(&decode_event(refused));
    assert!(model.assign.open);

    let mut inputs = Inputs {
        assign_new_name: "chores".to_string(),
        assign_new_submit: true,
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut inputs),
        [
            Command::AddCategory("chores".to_string(), None),
            Command::SetCategory(
                "3f9a1c7e".to_string(),
                "chores".to_string(),
                "user".to_string()
            ),
            Command::ListUnclassified(None),
        ]
    );
    // The text field reset, the marker consumed: the same name is never
    // submitted twice, and the window stays open through it all.
    assert_eq!(inputs.assign_new_name, String::new());
    assert!(!inputs.assign_new_submit);
    assert!(model.assign.open);

    // An EMPTY name ⇒ NO commands at all (the model's empty-field rule; the
    // view keeps the button disabled for one, the model enforces it too).
    let mut empty = Inputs {
        assign_new_submit: true,
        ..Inputs::default()
    };
    assert_eq!(model.dispatch_requests(&mut empty), Vec::<Command>::new());
    assert!(!empty.assign_new_submit);
}

#[test]
fn assign_window_closes_without_clearing_the_data() {
    // The window's X (the edge case): the close marker closes the window
    // WITHOUT clearing the listed data, and the next open re-asks the
    // refresh pair.
    let mut model = UiModel::new();
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    model.dispatch_requests(&mut inputs);
    let rows = "[[\"3f9a1c7e\",\"2024-01-24\",-123456,\"EUR\",\"MEGA MART 04\",\"MEGA MART\"]]";
    model.apply_event(&decode_event(unclassified_result(rows).as_str()));

    let mut inputs = Inputs {
        assign_close: true,
        ..Inputs::default()
    };
    assert_eq!(model.dispatch_requests(&mut inputs), Vec::<Command>::new());
    assert!(!model.assign.open);
    assert!(!inputs.assign_close);
    assert_eq!(
        model.assign.entries,
        [UnclassifiedRow {
            id: "3f9a1c7e".to_string(),
            date: "2024-01-24".to_string(),
            amount: -123456,
            currency: "EUR".to_string(),
            description: "MEGA MART 04".to_string(),
            counterparty: "MEGA MART".to_string(),
        }]
    );

    // Reopening asks for the two refreshes again.
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    assert_eq!(
        model.dispatch_requests(&mut inputs),
        [Command::ListUnclassified(None), Command::ListCategories]
    );
}

// ----------------------------------------------------------------------------
// The assign-window fuzzy filter (plan 2026-12-31_gui-category-filter T1):
// the headless matching logic behind `Inputs.assign_filter` — D1 (ONE
// concatenated haystack scored by ONE `Pattern::score`), D6 (FULL-vec
// indices), D8 (the daemon's order is kept), D2 (the filter persists across
// refreshes and is cleared on reopen). The rows are fed through the SAME
// `unclassified_result` + `decode_event` fixture as the assign suite above.
// ----------------------------------------------------------------------------

/// The standard three-row fixture of the filter suite, in the daemon's order
/// (date, then id) — one row per field flavour, with the amounts chosen so
/// the DISPLAYED money text is what the amount tests pin (not the raw minor
/// units): row 0 "groceries" / -45,50 € / MEGA MART, row 1 "salary" /
/// 2.500,00 € / ACME CORP, row 2 "rent" / -1.000,00 € / HOUSE RENT.
fn filter_fixture() -> String {
    return "[[\"u1\",\"2024-01-15\",-4550,\"EUR\",\"groceries\",\"MEGA MART\"],\
            [\"u2\",\"2024-02-20\",250000,\"EUR\",\"salary\",\"ACME CORP\"],\
            [\"u3\",\"2024-03-25\",-100000,\"EUR\",\"rent\",\"HOUSE RENT\"]]"
        .to_string();
}

/// A fresh model with the filter fixture already folded into `assign.entries`.
fn filter_fixture_model() -> UiModel {
    let mut model = UiModel::new();
    model.apply_event(&decode_event(
        unclassified_result(&filter_fixture()).as_str(),
    ));
    return model;
}

#[test]
fn filter_empty_query_returns_all_indices() {
    // An empty (or whitespace-only) filter shows EVERY entry — it never
    // collapses to an empty result (the matcher's empty-pattern `Some(0)`).
    let model = filter_fixture_model();
    assert_eq!(model.assign.entries.len(), 3);
    assert_eq!(model.assign_filtered_indices(""), vec![0usize, 1, 2]);
    assert_eq!(model.assign_filtered_indices("   "), vec![0usize, 1, 2]);
}

#[test]
fn filter_matches_description_substring() {
    // A plain query fuzzy-matches a description substring.
    let model = filter_fixture_model();
    assert_eq!(model.assign_filtered_indices("groc"), vec![0usize]);
}

#[test]
fn filter_matches_each_field() {
    // The haystack spans ALL fields, so a query can match on the date, the
    // formatted amount, or the counterparty alone — each returns exactly the
    // one row that holds it.
    let model = filter_fixture_model();
    // Only the date: row 1's date; no other row's haystack embeds it.
    assert_eq!(model.assign_filtered_indices("2024-02-20"), vec![1usize]);
    // Only the amount, in its DISPLAYED form ("2.500,00 €") — the raw minor
    // units (250000) would NOT match, which is the point of D1's haystack.
    assert_eq!(model.assign_filtered_indices("2.500,00"), vec![1usize]);
    // Only the counterparty: an all-caps pattern is case-SENSITIVE, so no
    // other row's haystack holds an uppercase "HOUSE".
    assert_eq!(model.assign_filtered_indices("HOUSE"), vec![2usize]);
}

#[test]
fn filter_fuzzy_non_contiguous() {
    // fzf-style fuzzy: the query's characters appear IN ORDER but not
    // contiguously — "grcs" still matches the description "groceries".
    let model = filter_fixture_model();
    assert_eq!(model.assign_filtered_indices("grcs"), vec![0usize]);
}

#[test]
fn filter_negation_excludes() {
    // `!salary` is a NEGATED substring (nucleo has no negated fuzzy): every
    // entry holding "salary" in ANY field is excluded, the rest kept.
    let model = filter_fixture_model();
    assert_eq!(model.assign_filtered_indices("!salary"), vec![0usize, 2]);
}

#[test]
fn filter_exact_and_anchors() {
    // The anchor syntax, per nucleo: `'`→substring, `^`→prefix, `$`→postfix.
    let model = filter_fixture_model();
    // `'salary` — a contiguous substring; only row 1 holds it.
    assert_eq!(model.assign_filtered_indices("'salary"), vec![1usize]);
    // `^groceries` — the haystack must START with it; only row 0 does.
    assert_eq!(model.assign_filtered_indices("^groceries"), vec![0usize]);
    // `rent$` — the haystack must END with it; only row 2 does (its
    // counterparty "HOUSE RENT").
    assert_eq!(model.assign_filtered_indices("rent$"), vec![2usize]);
}

#[test]
fn filter_whitespace_and() {
    // Whitespace splits the query into AND-ed atoms: BOTH must match. Every
    // row holds "2024" (the dates), so an OR would return all three — only
    // row 0 also holds "groceries".
    let model = filter_fixture_model();
    assert_eq!(
        model.assign_filtered_indices("groceries 2024"),
        vec![0usize]
    );
}

#[test]
fn filter_indices_are_full_vec_indices() {
    // D6: the returned indices are positions in the FULL `entries` vec, not
    // in the filtered view — row 0 is filtered out, so the matches are
    // [1, 2] (a filtered-LOCAL mapping would wrongly say [0, 1]).
    let mut model = UiModel::new();
    let rows = "[[\"v1\",\"2024-01-01\",-100,\"EUR\",\"zebra\",\"ZZZ\"],\
                [\"v2\",\"2024-02-01\",50000,\"EUR\",\"alpha bonus\",\"ACME\"],\
                [\"v3\",\"2024-03-01\",60000,\"EUR\",\"charlie pay\",\"ACME\"]]";
    model.apply_event(&decode_event(unclassified_result(rows).as_str()));
    // "ACME" (case-sensitive) matches the two ACME rows, not the ZZZ row.
    assert_eq!(model.assign_filtered_indices("ACME"), vec![1usize, 2]);
}

#[test]
fn filter_persists_across_refresh() {
    // D2: a list refresh folds through `apply_event` and never touches
    // `Inputs`, so the filter text survives — and the picked entry still
    // re-anchors by id when the refresh reorders the list.
    let mut model = UiModel::new();
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    model.dispatch_requests(&mut inputs);
    let first = "[[\"a1\",\"2024-01-01\",-4550,\"EUR\",\"groceries\",\"MEGA MART\"],\
                 [\"a2\",\"2024-02-01\",250000,\"EUR\",\"salary\",\"ACME CORP\"],\
                 [\"a3\",\"2024-03-01\",-100000,\"EUR\",\"rent\",\"HOUSE RENT\"]]";
    model.apply_event(&decode_event(unclassified_result(first).as_str()));
    // The user types a filter and picks the salary row (index 1, id a2).
    inputs.assign_filter = "salary".to_string();
    inputs.assign_pick = Some(1);
    model.dispatch_requests(&mut inputs);
    assert_eq!(model.assign.picked, Some(1));
    // A refresh re-lists with the picked entry still present but moved to
    // the front.
    let second = "[[\"a2\",\"2024-02-01\",250000,\"EUR\",\"salary\",\"ACME CORP\"],\
                  [\"a1\",\"2024-01-01\",-4550,\"EUR\",\"groceries\",\"MEGA MART\"],\
                  [\"a3\",\"2024-03-01\",-100000,\"EUR\",\"rent\",\"HOUSE RENT\"]]";
    model.apply_event(&decode_event(unclassified_result(second).as_str()));
    // The filter text is UNCHANGED by the refresh.
    assert_eq!(inputs.assign_filter, "salary");
    // The picked entry re-anchored by id: a2 moved from index 1 to index 0.
    assert_eq!(model.assign.picked, Some(0));
    // The filter still works on the refreshed list.
    assert_eq!(model.assign_filtered_indices("salary"), vec![0usize]);
}

#[test]
fn filter_cleared_on_reopen() {
    // D2: the filter is cleared when the window is REOPENED (the model-side
    // reset on the closed->open transition) — NOT while it stays open, and
    // NOT by a list refresh; the ESC half is the view's (T2).
    let mut model = UiModel::new();
    let mut inputs = Inputs {
        assign_open: true,
        ..Inputs::default()
    };
    model.dispatch_requests(&mut inputs);
    assert!(model.assign.open);
    // The user types a filter.
    inputs.assign_filter = "groceries".to_string();
    // The user closes the window (X): the filter text SURVIVES the close.
    inputs.assign_close = true;
    model.dispatch_requests(&mut inputs);
    assert!(!model.assign.open);
    assert_eq!(inputs.assign_filter, "groceries");
    // The user reopens the window: the reopen CLEARS the filter.
    inputs.assign_open = true;
    model.dispatch_requests(&mut inputs);
    assert!(model.assign.open);
    assert_eq!(inputs.assign_filter, String::new());
}

#[test]
fn model_module_does_not_import_eframe() {
    // The headless gate of plan.md:300: the model module reaches for NO window toolkit and NO I/O — the whole point of the model/view split is that this module is testable (and compilable) without either.
    // The source itself is the fact the test pins, mirroring the 0.2 domain-hygiene test convention.
    let source = match std::fs::read_to_string("src/model.rs") {
        Ok(text) => text,
        Err(_reason) => match std::fs::read_to_string("gui/src/model.rs") {
            Ok(text) => text,
            Err(_other) => {
                panic!("cannot read gui/src/model.rs to check its hygiene");
            }
        },
    };
    for forbidden in [
        "eframe",
        "egui",
        "std::fs",
        "std::io",
        "std::env",
        "std::net",
        "std::process",
        "std::path",
    ] {
        assert!(
            !source.contains(forbidden),
            "the model module must not reach for {forbidden}: the headless gate of 6.5"
        );
    }
}
