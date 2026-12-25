//! Documents and Diagrams views: project files marked by people or agents, files linked from records,
//! and the other notes and images in the source directories.

use crate::app::{Act, Cx, Tab};
use crate::theme;
use eframe::egui::{self, RichText, ScrollArea, TextEdit, Ui};
use mathres_core::documents::{self, Group, Item};
use mathres_core::model::DocKind;
use mathres_core::{fsx, Tone};
use std::sync::Arc;

#[derive(Clone, Default)]
struct State {
    filter: String,
    show_other: bool,
}

type Slot = Arc<std::sync::Mutex<Option<Vec<Item>>>>;

#[derive(Clone)]
struct Listing {
    key: (u64, String),
    items: Option<Arc<Vec<Item>>>,
    /// A listing being built in the background, and the key it is for.
    pending: Option<((u64, String), Slot)>,
}

/// The listing for the current project state. Built on a background thread (reading many notes can
/// take a while); until it is ready the previous listing, or `None`, is returned.
fn listing(cx: &Cx, ui: &Ui, kind: DocKind) -> Option<Arc<Vec<Item>>> {
    let id = egui::Id::unique(("doc-listing", kind == DocKind::Diagram));
    let key = (cx.s.ix.revision, cx.s.p.manifest_hash.clone());
    let mut l: Listing = ui.data(|d| d.get_temp(id)).unwrap_or(Listing { key: (u64::MAX, String::new()), items: None, pending: None });
    let done = l.pending.as_ref().and_then(|(k, slot)| Some((k.clone(), slot.lock().unwrap().take()?)));
    if let Some((k, items)) = done {
        l.key = k;
        l.items = Some(Arc::new(items));
        l.pending = None;
    }
    let busy = l.pending.as_ref().is_some_and(|(k, _)| *k == key);
    if l.key != key && !busy {
        let slot: Slot = Default::default();
        let (p, ix, out, ctx) = (cx.s.p.clone(), cx.s.ix.clone(), slot.clone(), ui.ctx().clone());
        std::thread::spawn(move || {
            *out.lock().unwrap() = Some(documents::list(&p, &ix, kind));
            ctx.request_repaint();
        });
        l.pending = Some((key, slot));
    }
    let items = l.items.clone();
    ui.data_mut(|d| d.insert_temp(id, l));
    items
}

/// Shown while the first listing is built.
fn loading(ui: &mut Ui, what: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak(format!("Reading {what}…"));
    });
}

/// Open a document or diagram in a tab.
pub fn open(cx: &mut Cx, path: &str) {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".pdf") || lower.ends_with(".html") {
        match fsx::resolve(&cx.s.p.root, path).map_err(|e| e.to_string()).and_then(|f| crate::browser::open_file(&f)) {
            Ok(()) => {}
            Err(e) => cx.s.toast(format!("{path}: {e}"), true),
        }
    } else {
        cx.acts.push(Act::Source(path.into(), None));
    }
}

/// Copy files chosen outside the project into `dest` without overwriting; return project paths.
fn bring_in(cx: &mut Cx, files: Vec<std::path::PathBuf>, dest: &str) -> Vec<String> {
    let mut out = vec![];
    for f in files {
        if let Some(rel) = fsx::rel(&cx.s.p.root, &f) {
            out.push(rel);
            continue;
        }
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (stem, ext) = name.rsplit_once('.').map(|(s, e)| (s.to_string(), format!(".{e}"))).unwrap_or((name.clone(), String::new()));
        let Ok(dir) = fsx::resolve(&cx.s.p.root, dest) else { continue };
        let _ = std::fs::create_dir_all(&dir);
        let mut n = 1;
        let rel = loop {
            let candidate = if n == 1 { format!("{dest}/{stem}{ext}") } else { format!("{dest}/{stem}-{n}{ext}") };
            match fsx::resolve(&cx.s.p.root, &candidate) {
                Ok(t) if !t.exists() => break Some((candidate, t)),
                Ok(_) => n += 1,
                Err(_) => break None,
            }
        };
        let Some((rel, target)) = rel else { continue };
        match std::fs::copy(&f, &target) {
            Ok(_) => {
                cx.s.toast(format!("Copied {name} into the project as {rel}"), false);
                out.push(rel);
            }
            Err(e) => cx.s.toast(format!("Could not copy {name}: {e}"), true),
        }
    }
    out
}

fn mark(cx: &mut Cx, paths: &[String], kind: DocKind) {
    match documents::mark(&mut cx.s.p, paths, kind, "", "", &[]) {
        Ok(v) if !v.is_empty() => cx.s.toast(format!("Marked {} file{}", v.len(), if v.len() == 1 { "" } else { "s" }), false),
        Ok(_) => {}
        Err(e) => cx.s.toast(e.to_string(), true),
    }
}

fn header(cx: &mut Cx, ui: &mut Ui, kind: DocKind, st: &mut State, items: &[Item]) {
    let diagrams = kind == DocKind::Diagram;
    ui.horizontal_wrapped(|ui| {
        ui.heading(if diagrams { "Diagrams" } else { "Documents" });
        let marked = items.iter().filter(|i| i.group == Group::Marked).count();
        let linked = items.iter().filter(|i| i.group == Group::Linked).count();
        ui.weak(format!("{marked} marked · {linked} linked from records · {} other", items.len() - marked - linked));
        if ui.button(if diagrams { "+ Add diagrams…" } else { "+ Add documents…" }).on_hover_text("Choose files to mark. Files outside the project are copied into it first.").clicked() {
            let mut d = rfd::FileDialog::new().set_directory(&cx.s.p.root);
            d = if diagrams {
                d.add_filter("Images", &documents::IMAGE_EXTENSIONS)
            } else {
                d.add_filter("Documents", &documents::EXTENSIONS)
            };
            if let Some(files) = d.pick_files() {
                let paths = bring_in(cx, files, if diagrams { "docs/diagrams" } else { "docs" });
                mark(cx, &paths, kind);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut st.filter).hint_text("filter by title, path or tag").desired_width(280.0));
        ui.checkbox(&mut st.show_other, if diagrams { "Show other images" } else { "Show other notes" });
    });
    ui.weak(if diagrams {
        "Mark an image to keep it here. Agents mark diagrams with `mathres doc mark PATH --diagram`."
    } else {
        "Mark a file to list it first. Agents mark documents with `mathres doc mark PATH`."
    });
    ui.separator();
}

fn matches(i: &Item, f: &str) -> bool {
    f.is_empty() || {
        let f = f.to_lowercase();
        i.title.to_lowercase().contains(&f) || i.path.to_lowercase().contains(&f) || i.tags.iter().any(|t| t.to_lowercase().contains(&f))
    }
}

fn mark_button(cx: &mut Cx, ui: &mut Ui, i: &Item, kind: DocKind) {
    if i.group == Group::Marked {
        if ui.small_button("★").on_hover_text("Marked. Click to unmark; the file is not changed.").clicked() {
            if let Err(e) = documents::unmark(&mut cx.s.p, &i.path) {
                cx.s.toast(e.to_string(), true);
            }
        }
    } else if ui.small_button("☆").on_hover_text("Mark").clicked() {
        mark(cx, std::slice::from_ref(&i.path), kind);
    }
}

pub fn documents(cx: &mut Cx, ui: &mut Ui) {
    let kind = DocKind::Document;
    let sid = egui::Id::unique("documents-state");
    let mut st: State = ui.data(|d| d.get_temp(sid)).unwrap_or_default();
    let Some(items) = listing(cx, ui, kind) else {
        ui.heading("Documents");
        loading(ui, "documents");
        return;
    };
    header(cx, ui, kind, &mut st, &items);
    // One flat list of rows, so only the rows on screen are laid out.
    enum Row<'a> {
        Title(String),
        Hint,
        Doc(&'a Item),
    }
    let mut rows = vec![];
    for (group, title) in [(Group::Marked, "Marked"), (Group::Linked, "Linked from records"), (Group::Other, "Other notes")] {
        if group == Group::Other && !st.show_other {
            continue;
        }
        let docs: Vec<&Item> = items.iter().filter(|i| i.group == group && matches(i, &st.filter)).collect();
        rows.push(Row::Title(format!("{title} ({})", docs.len())));
        if docs.is_empty() && group == Group::Marked {
            rows.push(Row::Hint);
        }
        rows.extend(docs.into_iter().map(Row::Doc));
    }
    let h = ui.spacing().interact_size.y + 6.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, rows.len(), |ui, range| {
        for row in &rows[range] {
            match row {
                Row::Title(t) => {
                    ui.add_sized([ui.available_width(), h], egui::Label::new(RichText::new(t).strong().color(theme::DIM)));
                }
                Row::Hint => {
                    ui.add_sized([ui.available_width(), h], egui::Label::new(RichText::new("No marked documents yet. Use ☆ on a row, + Add documents…, or `mathres doc mark`.").weak()));
                }
                Row::Doc(i) => {
                    ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(h);
                            mark_button(cx, ui, i, kind);
                            let t = if i.exists { RichText::new(&i.title).color(theme::ACCENT) } else { RichText::new(format!("{} (missing)", i.title)).color(theme::color(Tone::Red)) };
                            let r = ui.add(egui::Label::new(t).selectable(false).sense(egui::Sense::click())).on_hover_text(&i.path).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if r.clicked() && i.exists {
                                open(cx, &i.path);
                            }
                            ui.weak(&i.path);
                            if !i.linked_by.is_empty() {
                                ui.weak(format!("· {} record{}", i.linked_by.len(), if i.linked_by.len() == 1 { "" } else { "s" })).on_hover_text(i.linked_by.join("\n"));
                            }
                            if !i.note.is_empty() {
                                ui.weak(format!("— {}", i.note));
                            }
                        });
                    });
                }
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(sid, st));
}

pub fn diagrams(cx: &mut Cx, ui: &mut Ui) {
    let kind = DocKind::Diagram;
    let sid = egui::Id::unique("diagrams-state");
    let mut st: State = ui.data(|d| d.get_temp(sid)).unwrap_or_default();
    let Some(items) = listing(cx, ui, kind) else {
        ui.heading("Diagrams");
        loading(ui, "diagrams");
        return;
    };
    header(cx, ui, kind, &mut st, &items);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (group, title) in [(Group::Marked, "Marked"), (Group::Linked, "Used in notes and records")] {
            let rows: Vec<&Item> = items.iter().filter(|i| i.group == group && matches(i, &st.filter)).collect();
            theme::section(ui, &format!("{title} ({})", rows.len()));
            if rows.is_empty() && group == Group::Marked {
                ui.weak("No marked diagrams yet. Use ☆ on an image, + Add diagrams…, or `mathres doc mark PATH --diagram`.");
            }
            // Fixed-width cards in rows that fit the view (a frame cannot wrap once it has started drawing).
            let per_row = ((ui.available_width() + 8.0) / (220.0 + 12.0 + 8.0)).floor().max(1.0) as usize;
            let rows: Vec<&Item> = rows.into_iter().take(400).collect();
            for chunk in rows.chunks(per_row) {
                ui.horizontal_top(|ui| {
                    for i in chunk {
                        card(cx, ui, i, kind);
                    }
                });
            }
        }
        if st.show_other {
            let rows: Vec<&Item> = items.iter().filter(|i| i.group == Group::Other && matches(i, &st.filter)).collect();
            theme::section(ui, &format!("Other images ({})", rows.len()));
            for i in rows.into_iter().take(2000) {
                ui.horizontal(|ui| {
                    mark_button(cx, ui, i, kind);
                    if ui.link(&i.title).on_hover_text(&i.path).clicked() {
                        open(cx, &i.path);
                    }
                    ui.weak(&i.path);
                });
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(sid, st));
}

fn card(cx: &mut Cx, ui: &mut Ui, i: &Item, kind: DocKind) {
    egui::Frame::group(ui.style()).inner_margin(6).show(ui, |ui| {
        ui.set_width(220.0);
        ui.vertical(|ui| {
            let file = fsx::resolve(&cx.s.p.root, &i.path).ok().filter(|f| f.is_file());
            let r = match &file {
                Some(f) => ui.add(
                    egui::Image::new(crate::mathview::file_uri(f))
                        .fit_to_original_size(1.0)
                        .max_size(egui::vec2(208.0, 150.0))
                        .sense(egui::Sense::click()),
                ).on_hover_cursor(egui::CursorIcon::PointingHand),
                None => ui.colored_label(theme::color(Tone::Red), "missing file"),
            };
            if r.clicked() && file.is_some() {
                open(cx, &i.path);
            }
            ui.horizontal(|ui| {
                mark_button(cx, ui, i, kind);
                ui.add(egui::Label::new(RichText::new(&i.title).strong()).truncate()).on_hover_text(&i.path);
            });
            if !i.tags.is_empty() {
                ui.weak(i.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "));
            }
            if !i.linked_by.is_empty() {
                ui.weak(format!("used by {}", i.linked_by.len())).on_hover_text(i.linked_by.join("\n"));
            }
        });
    });
}

/// Show an image file in a source tab.
pub fn image_tab(cx: &mut Cx, ui: &mut Ui, rel: &str) {
    ui.horizontal(|ui| {
        ui.monospace(rel);
        let marked = cx.s.p.manifest.documents.iter().any(|d| d.path == rel);
        if !marked && ui.button("☆ Mark as diagram").clicked() {
            mark(cx, &[rel.to_string()], DocKind::Diagram);
        }
        if marked {
            ui.weak("★ marked");
        }
        if ui.button("Diagrams").clicked() {
            cx.acts.push(Act::Open(Tab::Diagrams));
        }
    });
    // Zoom (None = fit to the view) and pan offset, kept per image.
    let vid = egui::Id::unique(("image-view", rel));
    let (mut zoom, mut pan): (Option<f32>, egui::Vec2) = ui.data(|d| d.get_temp(vid)).unwrap_or((None, egui::Vec2::ZERO));
    let f = match fsx::resolve(&cx.s.p.root, rel) {
        Ok(f) => f,
        Err(e) => {
            ui.colored_label(theme::color(Tone::Red), e.to_string());
            return;
        }
    };
    let image = egui::Image::new(crate::mathview::file_uri(&f));
    let size = image.load_and_calc_size(ui, egui::Vec2::splat(f32::INFINITY));
    ui.horizontal(|ui| {
        ui.weak("Wheel or Ctrl + wheel zooms the image, drag pans.");
        if ui.button("Fit").clicked() {
            (zoom, pan) = (None, egui::Vec2::ZERO);
        }
        if ui.button("100%").clicked() {
            (zoom, pan) = (Some(1.0), egui::Vec2::ZERO);
        }
        if let Some(z) = zoom {
            ui.weak(format!("{:.0}%", z * 100.0));
        }
    });
    ui.separator();
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    let Some(size) = size.filter(|s| s.x > 0.0 && s.y > 0.0) else {
        ui.put(rect, egui::Spinner::new());
        return;
    };
    let fit = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
    let mut z = zoom.unwrap_or(fit);
    if resp.hovered() {
        crate::app::claim_zoom(ui.ctx());
        let (scroll, pinch, ptr) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
        let factor = (scroll * 0.003).exp() * pinch;
        if (factor - 1.0).abs() > 1e-4 {
            let new = (z * factor).clamp(0.02, 40.0);
            if let Some(p) = ptr {
                // Keep the point under the pointer still.
                let c = rect.center() + pan;
                pan += (p - c) * (1.0 - new / z);
            }
            z = new;
            zoom = Some(z);
        }
    }
    if resp.dragged() {
        pan += resp.drag_delta();
        zoom = Some(z);
    }
    if resp.double_clicked() {
        (zoom, pan) = (None, egui::Vec2::ZERO);
        z = fit;
    }
    if zoom.is_none() {
        pan = egui::Vec2::ZERO;
    }
    let shown = egui::Rect::from_center_size(rect.center() + pan, size * z);
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    // Clip to the tab so a zoomed or panned image never draws over the rest of the app.
    let mut canvas = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    canvas.set_clip_rect(rect.intersect(ui.clip_rect()));
    image.paint_at(&canvas, shown);
    ui.data_mut(|d| d.insert_temp(vid, (zoom, pan)));
}
