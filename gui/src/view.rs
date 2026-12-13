//! The thin window of the GUI — plan item 6.5, the draw half of the
//! model/view split. NO logic here beyond reading [`UiModel`] and writing
//! [`Inputs`]: every decision (which verbs a frame asks for, what each event
//! means) lives in [`crate::model`], and the events log is exactly the lines
//! `cli::render::render_event` already rendered. The analyze tables are shown
//! as PLAIN rows — the GUI re-renders nothing specially.

use egui::Ui;

use crate::model::AnalysisChoice;
use crate::model::Inputs;
use crate::model::UiModel;

/// Draw the whole window into `ui`: the status line, the structured state,
/// one row per verb (its text fields and its button), and the scrollable
/// events log. Each button assigns its requested flag of `inputs` for THIS
/// frame (`false` when not clicked); the entry point dispatches them through
/// [`crate::model::dispatch_requests`] and runs what comes back.
pub fn draw(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.label(format!("status: {}", model.status));
        if model.pending.len() > 0 {
            ui.label(format!("pending: {}", model.pending.join(", ")));
        }
        match model.affected {
            Some(count) => {
                ui.label(format!("affected: {count}"));
            }
            None => {}
        }
        draw_tables(ui, model);
        ui.separator();
        verb_field(
            ui,
            "import",
            &mut inputs.import_path,
            "path",
            &mut inputs.import_requested,
        );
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

/// One verb row: its label, its single text field, its button. The button
/// assigns the frame's requested flag — the model decides whether the field
/// is enough for a command.
fn verb_field(ui: &mut Ui, label: &str, field: &mut String, hint: &str, requested: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(field).hint_text(hint));
        *requested = ui.button(label).clicked();
    });
}

/// The analyze row: the analysis name comes from the drop-down the daemon's
/// `list-analyses` answer fed (built-ins and plugin-declared names in two
/// labeled sections, so the distinction is clear at drop-down time), NOT
/// from free text — the free-text field is replaced outright. The button
/// assigns the frame's requested flag exactly as [`verb_field`] did; an
/// empty field with a clicked button stays no command (the model's rule).
/// A `field` holding a name outside the listed choices (a stale default) is
/// shown by the combo regardless — harmless.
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

/// The tables of the last `analyze`, as plain rows: the name of the table,
/// its columns, and one row per row — no markdown machinery, no re-format.
fn draw_tables(ui: &mut Ui, model: &UiModel) {
    match &model.last_tables {
        None => {}
        Some(tables) => {
            ui.label("tables");
            match tables {
                serde_json::Value::Array(tables) => {
                    for table in tables.iter() {
                        ui.label(text_of(table.get("name")));
                        ui.label(join_cells(table.get("columns")));
                        match table.get("rows") {
                            Some(serde_json::Value::Array(rows)) => {
                                for row in rows.iter() {
                                    ui.label(join_cells(Some(row)));
                                }
                            }
                            _other => {}
                        }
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
/// else as the JSON says.
fn join_cells(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::Array(cells)) => {
            let mut parts = Vec::<String>::new();
            for cell in cells.iter() {
                match cell {
                    serde_json::Value::String(text) => parts.push(text.to_string()),
                    _other => parts.push(cell.to_string()),
                }
            }
            parts.join(" | ")
        }
        _other => String::new(),
    }
}
