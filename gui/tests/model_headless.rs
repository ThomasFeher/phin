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
use gui::model::Inputs;
use gui::model::UiModel;
use gui::model::dispatch_requests;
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
    // Every event the daemon sent is ONE rendered line, in order, by the
    // shared `cli::render::render_event` (D4): the model does NOT re-render
    // anything, and the assertion compares against the very same renderer on
    // the very same doc lines.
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
        expected.push(cli::render::render_event(&event));
        model.apply_event(&event);
    }
    assert_eq!(model.events, expected);
    assert_eq!(model.events.len(), ids.len());
    // A couple of exact lines pinned by hand too, so a drift in the shared
    // renderer is caught here and not only in the `cli` suite.
    assert_eq!(model.events[0], "hello core-1 protocol 1");
    assert_eq!(model.events[1], "progress import 12/30 bank_a.pdf");
    assert_eq!(model.events[2], "log info probe: bank_a importer supported");
    assert_eq!(model.events[3], "import: added=12; annotations=3; linked=2");
    // Events that are no `result` grow NO structured field.
    assert_eq!(model.pending, Vec::<String>::new());
    assert_eq!(model.affected, None);
    assert_eq!(model.last_tables, None);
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
    // the exact typed commands — `analyze`/`report` with no `year`, and every
    // `set-category` with the reason "user".
    let all = Inputs {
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
    assert_eq!(
        dispatch_requests(&all),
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
    let reject = Inputs {
        confirm_requested: true,
        confirm_annotation: "ann00000002".to_string(),
        confirm_ref: "3f9a1c7e".to_string(),
        reject_toggle: true,
        ..Inputs::default()
    };
    assert_eq!(
        dispatch_requests(&reject),
        [Command::ConfirmAnnotation(
            "ann00000002".to_string(),
            ConfirmTarget::Reject
        )]
    );

    // A clicked button whose fields are EMPTY is no command at all: an empty
    // frame sends nothing, and neither does a partly named verb.
    assert_eq!(dispatch_requests(&Inputs::default()), Vec::<Command>::new());
    for partial in [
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
            dispatch_requests(&partial),
            Vec::<Command>::new(),
            "a clicked button with empty fields runs nothing"
        );
    }

    // The two buttons that need no fields at all answer always.
    assert_eq!(
        dispatch_requests(&Inputs {
            list_requested: true,
            report_markdown_requested: true,
            ..Inputs::default()
        }),
        [
            Command::Report("markdown".to_string(), None),
            Command::ListPending
        ]
    );
}

#[test]
fn browse_state_still_runs_nothing_when_closed() {
    // The browse popup is pure UI state: opening it and browsing a real
    // directory asks for NO command — the popup never feeds
    // `dispatch_requests`. Only a filled path plus a clicked `import`
    // sends one (the pinned import rule, unchanged by the popup).
    let mut inputs = Inputs::default();
    inputs.import_browse.open = true;
    inputs.import_browse.dir = "/tmp".to_string();
    assert!(dispatch_requests(&inputs).is_empty());

    inputs.import_path = "/tmp/statements/x.pdf".to_string();
    inputs.import_requested = true;
    match dispatch_requests(&inputs).as_slice() {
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

#[test]
fn model_module_does_not_import_eframe() {
    // The headless gate of plan.md:300: the model module reaches for NO
    // window toolkit and NO I/O — the whole point of the model/view split is
    // that this module is testable (and compilable) without either. The
    // source itself is the fact the test pins, mirroring the 0.2
    // domain-hygiene test convention.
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
