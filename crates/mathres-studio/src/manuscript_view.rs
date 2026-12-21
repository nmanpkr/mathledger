use crate::app::Cx;
use crate::manuscript::{Item, Outline};
use eframe::egui::{TextEdit, Ui};
use mathres_core::Expect;
use std::path::PathBuf;

#[derive(Default)]
pub struct ManuscriptView {
    outline: Option<(Outline, Expect)>,
    record: String,
    destination: Option<PathBuf>,
    folder: String,
    status: Option<(bool, String)>,
    dirty: bool,
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.manuscript;
    let project = &cx.s.p;
    ui.heading("Manuscript");
    if view.outline.is_none() && view.status.is_none()
        || ui.button("Reload saved outline").on_hover_text("Discard unsaved outline edits").clicked()
    {
        match Outline::load(project) {
            Ok(outline) => {
                view.outline = Some(outline);
                view.status = None;
                view.dirty = false;
            }
            Err(error) => view.status = Some((false, error.to_string())),
        }
    }
    if let Some((outline, revision)) = &mut view.outline {
        ui.horizontal(|ui| {
            ui.label("Title");
            view.dirty |= ui.text_edit_singleline(&mut outline.title).changed();
            ui.label("Author");
            view.dirty |= ui.text_edit_singleline(&mut outline.author).changed();
        });
        let mut order = None;
        let count = outline.items.len();
        for (index, item) in outline.items.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(match item {
                            Item::Section { .. } => "Section",
                            Item::Record { .. } => "Record",
                            Item::Figure { .. } => "Figure",
                        });
                        if ui.add_enabled(index > 0, eframe::egui::Button::new("Move up")).clicked() {
                            order = Some((index, Some(index - 1)));
                        }
                        if ui.add_enabled(index + 1 < count, eframe::egui::Button::new("Move down")).clicked() {
                            order = Some((index, Some(index + 1)));
                        }
                        if ui.button("Remove").clicked() {
                            order = Some((index, None));
                        }
                    });
                    match item {
                        Item::Section { title, body } => {
                            view.dirty |= ui.add(TextEdit::singleline(title).hint_text("Section heading")).changed();
                            view.dirty |= ui
                                .add(
                                    TextEdit::multiline(body)
                                        .hint_text("Markdown and math")
                                        .desired_width(f32::INFINITY),
                                )
                                .changed();
                        }
                        Item::Record { id, proof } => {
                            ui.label(cx.s.ix.node(id).map(|node| node.title.as_str()).unwrap_or(id));
                            view.dirty |= ui.checkbox(proof, "Include attached proof").changed();
                        }
                        Item::Figure { file, caption } => {
                            view.dirty |= ui
                                .add(TextEdit::singleline(file).hint_text("Project-relative PNG, JPEG, or PDF path"))
                                .changed();
                            view.dirty |= ui.add(TextEdit::singleline(caption).hint_text("Figure caption")).changed();
                        }
                    }
                });
            });
        }
        if let Some((index, destination)) = order {
            if let Some(destination) = destination {
                outline.items.swap(index, destination);
            } else {
                outline.items.remove(index);
            }
            view.dirty = true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add section").clicked() {
                outline.items.push(Item::Section { title: String::new(), body: String::new() });
                view.dirty = true;
            }
            if ui.button("Add figure").clicked() {
                outline.items.push(Item::Figure { file: String::new(), caption: String::new() });
                view.dirty = true;
            }
            ui.add(TextEdit::singleline(&mut view.record).hint_text("Record ID").desired_width(140.0));
            let id = if view.record.trim().is_empty() {
                cx.s.focus.as_deref().unwrap_or_default()
            } else {
                view.record.trim()
            };
            let available = cx.s.ix.node(id).is_some()
                && !outline
                    .items
                    .iter()
                    .any(|item| matches!(item, Item::Record { id: existing, .. } if existing == id));
            let label = if view.record.trim().is_empty() { "Add selected record" } else { "Add record" };
            if ui.add_enabled(available, eframe::egui::Button::new(label)).clicked() {
                outline.items.push(Item::Record { id: id.into(), proof: false });
                view.record.clear();
                view.dirty = true;
            }
        });
        ui.separator();
        if ui.add_enabled(view.dirty, eframe::egui::Button::new("Save outline")).clicked() {
            view.status = Some(match outline.save(project, revision) {
                Ok(saved) => {
                    *revision = saved;
                    view.dirty = false;
                    (true, "Outline saved.".into())
                }
                Err(error) => (false, error.to_string()),
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose export location").clicked() {
                if let Some(path) = rfd::FileDialog::new().set_directory(&project.root).pick_folder() {
                    view.destination = Some(path);
                }
            }
            if let Some(path) = &view.destination {
                ui.label(path.display().to_string());
            }
            ui.add(TextEdit::singleline(&mut view.folder).hint_text("New folder name").desired_width(140.0));
            let folder = view.folder.trim();
            let target = view
                .destination
                .as_ref()
                .filter(|_| !folder.is_empty() && !folder.contains(['/', '\\', ':']) && !matches!(folder, "." | ".."))
                .map(|parent| parent.join(folder));
            if ui
                .add_enabled(target.is_some() && !outline.items.is_empty(), eframe::egui::Button::new("Export LaTeX"))
                .clicked()
            {
                if let Some(target) = target {
                    view.status = Some(match outline.export(project, &cx.s.ix, &target) {
                        Ok(()) => (true, format!("Exported to {}", target.display())),
                        Err(error) => (false, error.to_string()),
                    });
                }
            }
        });
    }
    if let Some((success, status)) = &view.status {
        if *success {
            ui.label(status);
        } else {
            ui.colored_label(crate::theme::color(mathres_core::Tone::Red), status);
        }
    }
}
