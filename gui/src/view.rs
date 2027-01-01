//! The thin window of the GUI — plan item 6.5, the draw half of the
//! model/view split. NO logic here beyond reading [`UiModel`] and writing
//! [`Inputs`]: every decision (which verbs a frame asks for, what each event
//! means) lives in [`crate::model`], and the events log is exactly the lines
//! `cli::render::render_event` already rendered. The analyze tables are shown
//! as PLAIN rows; each table whose wire shape matches a known analysis
//! additionally renders an egui_plot graph beside it (plan T2, D4=A), with a
//! per-table mode toggle held in [`Inputs`] (session-only UI state).

use egui::Ui;

use crate::graph;
use crate::model::AnalysisChoice;
use crate::model::BrowseState;
use crate::model::Inputs;
use crate::model::UiModel;

/// Draw the whole window into `ui`: the status line, the structured state,
/// one row per verb (its text fields and its button), and the scrollable
/// events log. Each button assigns its requested flag of `inputs` for THIS
/// frame (`false` when not clicked); the entry point dispatches them through
/// [`crate::model::UiModel::dispatch_requests`] and runs what comes back.
pub fn draw(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs, data_dir: &str) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.label(format!("status: {}", model.status));
        // The progress bar (T2, D3-A), directly under the status line: the latest-phase fraction of the model's retained snapshot, labeled with the shared CLI renderer (`render_progress` — the GUI re-implements no line shape).
        // Busy WITHOUT a fraction is the animated indeterminate `working…` bar; idle with no snapshot draws NOTHING.
        // A snapshot with `total <= 0` cannot occur (T1 stores `None` for it) and would fall through to the busy branch — the division below never runs on it.
        match &model.progress {
            Some(p) if p.total > 0 => {
                let frac = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
                let pct = (((p.done as f64 / p.total as f64) * 100.0) as i64).clamp(0, 100);
                let label = format!(
                    "{pct}% {}",
                    cli::render::render_progress(&p.cmd, p.done, p.total, &p.file, &p.unit)
                );
                ui.add(egui::ProgressBar::new(frac).text(label));
            }
            _ => {
                if model.busy {
                    ui.add(egui::ProgressBar::new(0.0).animate(true).text("working…"));
                }
            }
        }
        if model.pending.len() > 0 {
            ui.label(format!("pending: {}", model.pending.join(", ")));
        }
        match model.affected {
            Some(count) => {
                ui.label(format!("affected: {count}"));
            }
            None => {}
        }
        draw_tables(ui, model, inputs);
        ui.separator();
        import_field(
            ui,
            &mut inputs.import_path,
            &mut inputs.import_browse,
            &mut inputs.import_requested,
            data_dir,
        );
        if inputs.import_browse.open {
            browse_popup(ui, &mut inputs.import_path, &mut inputs.import_browse);
        }
        analyze_field(
            ui,
            &model.analyses,
            &mut inputs.analyze_name,
            &mut inputs.analyze_requested,
        );
        ui.horizontal(|ui| {
            // A plain report of the current year: the only field the verb
            // needs (its `format`) is fixed to `markdown` by the model.
            inputs.report_markdown_requested = ui.button("report (markdown)").clicked();
            inputs.list_requested = ui.button("list-pending").clicked();
        });
        ui.horizontal(|ui| {
            // The `assign categories` window (D20): the button marks the
            // frame (the model's dispatch opens the window and asks for
            // its two refreshes), exactly as the import row's `browse`
            // button only marks the frame for the popup.
            if ui.button("assign categories").clicked() {
                inputs.assign_open = true;
            }
        });
        // The focus-on-open transition (D3): the view keeps no state between
        // frames, so the PREVIOUS frame's open state rides in the context
        // data, keyed by the window's stable id.
        // The CALL SITE — not the window body — is where the closed->open
        // edge is observable: the body only draws while the window is open,
        // so it never sees the closed frames.
        // [`assign_window`] spends the one-shot flag on the filter field's
        // `request_focus`; requesting every frame would fight the user
        // clicking elsewhere.
        let just_opened = ui.ctx().data_mut(|data| {
            let was_open = data.get_temp::<bool>(assign_window_id()).unwrap_or(false);
            data.insert_temp(assign_window_id(), model.assign.open);
            model.assign.open && !was_open
        });
        if model.assign.open {
            assign_window(ui, model, inputs, just_opened);
        }
        ui.horizontal(|ui| {
            ui.label("set-category");
            ui.add(egui::TextEdit::singleline(&mut inputs.set_category_id).hint_text("id"));
            ui.add(
                egui::TextEdit::singleline(&mut inputs.set_category_category).hint_text("category"),
            );
            inputs.set_category_requested = ui.button("set-category").clicked();
        });
        ui.horizontal(|ui| {
            ui.label("confirm-annotation");
            ui.add(
                egui::TextEdit::singleline(&mut inputs.confirm_annotation).hint_text("annotation"),
            );
            ui.add(egui::TextEdit::singleline(&mut inputs.confirm_ref).hint_text("link id"));
            ui.checkbox(&mut inputs.reject_toggle, "reject");
            inputs.confirm_requested = ui.button("confirm-annotation").clicked();
        });
        ui.separator();
        ui.label("events");
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for line in model.events.iter() {
                    ui.label(line);
                }
            });
    });
}

/// One verb row: its label, its single text field, its button.
/// The button assigns the frame's requested flag — the model decides whether the field is enough for a command.
#[allow(
    dead_code,
    reason = "the import row grew its own row fn (the browse button); the other rows build their blocks inline — the helper stays as the pattern for the next single-field verb row"
)]
fn verb_field(ui: &mut Ui, label: &str, field: &mut String, hint: &str, requested: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(field).hint_text(hint));
        *requested = ui.button(label).clicked();
    });
}

/// The import row, [`verb_field`] extended with the `browse` button: the text field stays free-typed (pinned decision 2) and the `import` button assigns the frame's requested flag EXACTLY as [`verb_field`] did, so an empty field with a clicked button is still no command (the model's rule, untouched).
/// The `browse` button only opens the popup — it never touches `requested` — and starts the browsing at [`crate::browser::start_dir`] (the typed value's directory, else `data_dir`, pinned decision 7).
/// The `listed_dir` sentinel `""` forces the popup's first frame to list.
fn import_field(
    ui: &mut Ui,
    field: &mut String,
    browse: &mut BrowseState,
    requested: &mut bool,
    data_dir: &str,
) {
    ui.horizontal(|ui| {
        ui.label("import");
        ui.add(egui::TextEdit::singleline(field).hint_text("path"));
        *requested = ui.button("import").clicked();
        if ui.button("browse").clicked() {
            *browse = BrowseState {
                open: true,
                dir: crate::browser::start_dir(field.as_str(), data_dir),
                listed_dir: String::new(),
                listing: Vec::new(),
                listing_error: false,
            };
        }
    });
}

/// The `browse` popup: an egui-drawn file/directory browser (no native dialog, no new dependency).
/// The listing is computed ONLY when `dir` differs from `listed_dir` — a state transition (a click, a navigation), never per frame (the immediate-mode rule of 6.5).
/// Clicking a directory navigates into it (and `..` steps up); picking the browsed directory itself is the `use this directory` button's one job (pinned decision 6), and clicking a file fills the absolute path and closes the popup.
/// A failed listing shows one error row and the popup stays (the user can `..` out).
///
/// (The egui 0.38 borrow of `.open(&mut bool)` lives across the whole
/// `show`, so the state is destructured into disjoint field references and
/// a pick sets a local `close` that the popup applies to `open` AFTER the
/// window is drawn — the observable behavior is the pinned one: the X
/// button and a pick both leave `open` false.)
fn browse_popup(ui: &mut Ui, field: &mut String, browse: &mut BrowseState) {
    if browse.listed_dir != browse.dir {
        let held = crate::browser::list_dir(browse.dir.as_str());
        browse.listed_dir = browse.dir.clone();
        match held {
            Ok(entries) => {
                browse.listing = entries;
                browse.listing_error = false;
            }
            Err(()) => {
                browse.listing = Vec::new();
                browse.listing_error = true;
            }
        }
    }
    let BrowseState {
        open,
        dir,
        listing,
        listing_error,
        ..
    } = browse;
    let mut close = false;
    egui::Window::new("pick a path")
        .id(egui::Id::unique("phin-import-browse"))
        .open(open)
        .show(ui, |ui| {
            if *listing_error {
                ui.label("cannot list this directory");
                return;
            }
            ui.horizontal(|ui| {
                let parent = crate::browser::parent_of(dir.as_str());
                if parent != *dir {
                    if ui.button("..").clicked() {
                        *dir = parent;
                    }
                }
            });
            // The listing is CLONED for the loop so a click can move `dir`
            // (or fill `field`) without a borrow conflict of the state.
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    for entry in listing.clone().iter() {
                        let label = if entry.is_dir {
                            format!("/ {}", entry.name)
                        } else {
                            entry.name.clone()
                        };
                        if ui.button(label).clicked() {
                            if entry.is_dir {
                                *dir = entry.path.clone();
                            } else {
                                *field = entry.path.clone();
                                close = true;
                            }
                        }
                    }
                });
            if ui.button("use this directory").clicked() {
                *field = dir.clone();
                close = true;
            }
        });
    if close {
        *open = false;
    }
}

/// The description truncation of the entries-list row labels (T3): the
/// wire descriptions run 150-300 chars — far too long for a one-line
/// button — so a label carries only the first N chars (UTF-8-SAFE, with
/// the "…" appended by [`graph::truncate_label`] ONLY when the text is
/// actually cut), and the FULL description stays one click away in the
/// picked-entry detail pane.
const ENTRY_LABEL_MAX_DESCRIPTION_CHARS: usize = 40;

/// The stable [`egui::Id`] of the `assign categories` window: the window's
/// own id AND the key under which the context data stores the previous
/// frame's open state for the focus-on-open transition (D3) — one source
/// keeps the two in step.
fn assign_window_id() -> egui::Id {
    egui::Id::unique("phin-assign-window")
}

/// The `assign categories` window (D20): the unclassified entries as a clickable left column, the selected entry's fields on the right, the existing categories as clickable buttons (their `parent:name` display path), and one text field plus an `add category` button for a NEW name (empty name keeps the button disabled — the model refuses an empty field outright, and the view keeps the rule visible).
/// Clicking an entry row marks `assign_pick`, clicking a category `assign_choose`, clicking the button marks `assign_new_submit`; the model's dispatch turns the markers into commands and consumes them (one state transition per click, never a per-frame decision — the immediate-mode rule of 6.5).
///
/// The open mechanism is the pinned [`browse_popup`] one: `.open(&mut bool)`
/// across the whole `show`, with the X handled through the frame state —
/// here the frame-side marker `assign_close` is the one bridge the strict
/// split allows, since only the model writes `assign.open` (close keeps the
/// listed data, exactly the edge case's rule).
///
/// `just_opened` is true on the single frame the window flips from closed to
/// open (the transition the call site detects through the context data): the
/// filter field takes keyboard focus on that frame only (D3).
fn assign_window(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs, just_opened: bool) {
    let mut open = model.assign.open;
    egui::Window::new("assign categories")
        .id(assign_window_id())
        // The entries list holds up to hundreds of rows (T3): the window opens TALL enough to show many of them at once.
        // The size is the OUTER one (title bar and frame included) and stays inside the 860x640 viewport; the window stays resizable (the egui default).
        .default_size([800.0, 580.0])
        .open(&mut open)
        .show(ui, |ui| {
            ui.set_min_height(540.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(400.0);
                    ui.label("unclassified entries");
                    // ESC clears the filter (D2): the check is
                    // focus-independent and read-only (the same shape as the
                    // egui popup and drag-value ESC handlers), and it runs
                    // BEFORE the field is drawn so the cleared text shows
                    // THIS frame.
                    // The field's `event_filter(escape: true)` below stops
                    // egui's default ESC focus-surrender on the same
                    // keypress, so the user can type a new query straight
                    // away.
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        inputs.assign_filter.clear();
                    }
                    // A STABLE id (`id_source`), not the position-based
                    // auto-id: with two text fields in the window, auto-ids
                    // renumber whenever the layout shifts.
                    let filter_response = ui.add(
                        egui::TextEdit::singleline(&mut inputs.assign_filter)
                            .hint_text("filter")
                            .id_source("assign-filter")
                            .event_filter(egui::EventFilter {
                                escape: true,
                                ..Default::default()
                            }),
                    );
                    // T1's filter returns FULL-VEC indices (D6): the rows
                    // below iterate them directly, and the click marker
                    // passes them through untouched.
                    let filtered = model.assign_filtered_indices(&inputs.assign_filter);
                    if model.assign.entries.is_empty() {
                        // The header-only listing (the year that holds
                        // none, or the list after every entry got its
                        // category): one line, no rows.
                        ui.label("nothing unclassified");
                    } else if filtered.is_empty() {
                        // D4: a query that matches NOTHING is a different
                        // state from an empty store — the message quotes the
                        // query so the bare list explains itself.
                        ui.label(format!("no matches for \"{}\"", inputs.assign_filter));
                    } else {
                        // NO height cap (T3): the list uses the window's
                        // available vertical space — it shrinks to the
                        // content when the list is short (the egui
                        // `auto_shrink` default) and fills + scrolls when
                        // the list is long.
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for &full_idx in &filtered {
                                let entry = &model.assign.entries[full_idx];
                                // The DESCRIPTION leads the label (T3): the old label led with the content-hash id, which a human cannot read — the id stays in the model (the picked-entry re-anchoring needs it) and in the detail pane, never in the label.
                                // The context keeps the old order: date, amount + currency, counterparty.
                                let label = format!(
                                    "{} | {} | {} | {}",
                                    graph::truncate_label(
                                        &entry.description,
                                        ENTRY_LABEL_MAX_DESCRIPTION_CHARS
                                    ),
                                    entry.date,
                                    graph::money_text_with_currency(entry.amount, &entry.currency),
                                    entry.counterparty
                                );
                                if ui.button(label).clicked() {
                                    // D6: `full_idx` indexes the FULL
                                    // `entries` vec — never a
                                    // filtered-local position — so the pick
                                    // lands on the entry the user clicked.
                                    inputs.assign_pick = Some(full_idx);
                                }
                            }
                        });
                    }
                    // D3: the filter field takes keyboard focus on the
                    // closed->open transition ONLY (`just_opened` is true on
                    // that single frame): requesting every frame would fight
                    // the user clicking elsewhere, and a reopen has nothing
                    // else that re-grants focus — the transition is the one
                    // moment to ask.
                    if just_opened {
                        filter_response.request_focus();
                    }
                });
                ui.vertical(|ui| {
                    // The selected entry, fields and all (the popup shows
                    // THE ENTRY first of D20).
                    match model.assign.picked {
                        Some(at) => match model.assign.entries.get(at) {
                            Some(entry) => {
                                ui.label(format!("id: {}", entry.id));
                                ui.label(format!("date: {}", entry.date));
                                ui.label(format!(
                                    "amount: {}",
                                    graph::money_text_with_currency(entry.amount, &entry.currency)
                                ));
                                ui.label(format!("description: {}", entry.description));
                                ui.label(format!("counterparty: {}", entry.counterparty));
                            }
                            None => {}
                        },
                        None => {
                            ui.label("pick an entry");
                        }
                    }
                    ui.label("existing categories");
                    for row in model.assign.categories.iter() {
                        let path = row.display_path();
                        if ui.button(path.clone()).clicked() {
                            inputs.assign_choose = Some(path);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut inputs.assign_new_name)
                                .hint_text("new category"),
                        );
                        // An empty name is no command (the model's rule),
                        // so the button stays disabled for one.
                        let add = ui
                            .add_enabled(
                                inputs.assign_new_name.len() > 0,
                                egui::Button::new("add category"),
                            )
                            .clicked();
                        if add {
                            inputs.assign_new_submit = true;
                        }
                    });
                });
            });
        });
    if !open {
        inputs.assign_close = true;
    }
}

/// The analyze row: the analysis name comes from the drop-down the daemon's `list-analyses` answer fed (built-ins and plugin-declared names in two labeled sections, so the distinction is clear at drop-down time), NOT from free text — the free-text field is replaced outright.
/// The button assigns the frame's requested flag exactly as [`verb_field`] did; an empty field with a clicked button stays no command (the model's rule).
/// A `field` holding a name outside the listed choices (a stale default) is shown by the combo regardless — harmless.
fn analyze_field(
    ui: &mut Ui,
    choices: &[AnalysisChoice],
    field: &mut String,
    requested: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label("analyze");
        egui::ComboBox::from_id_salt("analyze-name")
            .selected_text(field.clone())
            .show_ui(ui, |ui| {
                if choices.len() == 0 {
                    ui.label("no analyses listed");
                } else {
                    ui.label("built-in analyses");
                    for choice in choices.iter() {
                        if choice.source == "builtin" {
                            ui.selectable_value(field, choice.name.clone(), choice.name.clone());
                        }
                    }
                    ui.label("plugin analyses");
                    for choice in choices.iter() {
                        if choice.source == "plugin" {
                            ui.selectable_value(field, choice.name.clone(), choice.name.clone());
                        }
                    }
                }
            });
        *requested = ui.button("analyze").clicked();
    });
}

/// The tables of the last `analyze`, as plain rows: the name of the table, its columns, and one row per row — no markdown machinery; money-typed cells render through the canonical printer (T5), every other cell exactly as the JSON says.
/// Each table whose wire shape matches a known analysis (plan T2, D4=A) additionally renders its graph beside the rows (side-by-side), with a small toggle button flipping the table's mode in `inputs.graph_toggles` (positional: one entry per table, session-only).
/// Unknown tables get no graph and no toggle — plain rows only.
fn draw_tables(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs) {
    let table_count = match &model.last_tables {
        Some(serde_json::Value::Array(tables)) => tables.len(),
        _other => 0,
    };
    // New table slots default to the default mode; existing toggles persist
    // across same-position tables within the session (the chosen semantics —
    // no persistence beyond the session).
    inputs.graph_toggles.resize(table_count, false);
    match &model.last_tables {
        None => {}
        Some(tables) => {
            ui.label("tables");
            match tables {
                serde_json::Value::Array(tables) => {
                    for (index, table) in tables.iter().enumerate() {
                        // `horizontal_top`, NOT `horizontal` (AGENTS.md): the plain band allocates its child band only `spacing().interact_size.y` (~20 px) tall, which would collapse the rows' ScrollArea to its floor no matter how tall the window is; `horizontal_top` gives both columns the FULL available height (the assign-window precedent).
                        // Only the band's height allocation changes — the RIGHT column keeps its exact content.
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.label(text_of(table.get("name")));
                                // The header + rows are height-capped and SCROLLABLE (issue #34): the cap is a fraction of the height available at the block's position (D1 — `graph::tables_cap`), so a long table scrolls INSIDE its block instead of filling the viewport and pushing every other control out of reach.
                                // The table's name stays OUTSIDE the scroll area; the block shrinks to the content when the table is short (the egui `auto_shrink` default) and caps + scrolls when long.
                                let cap = graph::tables_cap(ui.available_height());
                                egui::ScrollArea::vertical().max_height(cap).show(ui, |ui| {
                                    ui.label(join_cells(table.get("columns")));
                                    // The table's column types, read ONCE
                                    // per table (T5): the DATA rows render
                                    // through the typed joiner —
                                    // money-typed columns get the
                                    // canonical money text, everything
                                    // else renders exactly as before. The
                                    // HEADER row stays on the untyped path
                                    // (header cells are strings — the
                                    // output is identical either way).
                                    let column_types = graph::column_types_of(table);
                                    match table.get("rows") {
                                        Some(serde_json::Value::Array(rows)) => {
                                            for row in rows.iter() {
                                                ui.label(graph::join_cells_typed(
                                                    row,
                                                    &column_types,
                                                ));
                                            }
                                        }
                                        _other => {}
                                    }
                                });
                            });
                            ui.vertical(|ui| {
                                // The graph block of known tables only (the
                                // decided behavior for unknown tables: plain
                                // rows, no graph, no toggle).
                                let spec = match graph::graph_spec_for(table) {
                                    Some(spec) => spec,
                                    None => return,
                                };
                                let (default_label, alternate_label) =
                                    graph::mode_labels(spec.kind);
                                let toggled = inputs.graph_toggles[index];
                                // The button offers the mode the click switches TO: the default label while the table is in its alternate mode, the alternate label while it is in the default one.
                                // One click flips the entry once (the immediate-mode rule — never per frame).
                                let offered = if toggled {
                                    default_label
                                } else {
                                    alternate_label
                                };
                                if ui.small_button(offered).clicked() {
                                    inputs.graph_toggles[index] = !toggled;
                                }
                                // The reset-view button (T6, user item 3):
                                // a frame-local one-shot flag — clicking it
                                // resets THIS graph to the default framing
                                // for this frame only (the immediate-mode
                                // rule, same as the toggle button; never per frame without a click).
                                // It never touches the mode toggle's state.
                                let mut reset_view = false;
                                if ui.small_button("reset view").clicked() {
                                    reset_view = true;
                                }
                                // The plot id carries the table position AND
                                // the kind (T6, user item 4 — `graph::
                                // plot_id`): an analysis switch changes the
                                // kind, hence the id, hence a fresh egui_plot
                                // memory and the default framing; the mode
                                // toggle keeps the same id and its view.
                                graph::draw_graph(
                                    ui,
                                    &graph::plot_id(index, spec.kind),
                                    &spec,
                                    inputs.graph_toggles[index],
                                    reset_view,
                                );
                            });
                        });
                    }
                }
                _other => {
                    // The wire shape is the daemon's business; anything else
                    // is shown as it arrived.
                    ui.label(tables.to_string());
                }
            }
        }
    }
}

/// The text of an optional string field, empty when it is missing.
fn text_of(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(text)) => text.to_string(),
        Some(_other) => String::new(),
        None => String::new(),
    }
}

/// A list of cells joined for one plain text row: strings bare, everything
/// else as the JSON says — the UNTYPED path of [`graph::join_cells_typed`]
/// (an empty column-type list: every cell renders exactly as before, the
/// header row's output unchanged). The DATA rows render through the typed
/// joiner (T5).
fn join_cells(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(cells) => graph::join_cells_typed(cells, &[]),
        None => String::new(),
    }
}
