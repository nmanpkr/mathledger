use crate::app::{Act, Cx};
use crate::theme;
use eframe::egui::{self, text::LayoutJob, FontId, TextEdit, TextFormat, Ui};
use mathres_core::notation;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone)]
struct Link {
    range: Range<usize>,
    id: String,
}

#[derive(Clone)]
struct MatchCache {
    stamps: (String, u64, String),
    links: Arc<Vec<Link>>,
}

fn boundary(ch: char) -> bool {
    !ch.is_alphanumeric() && ch != '_'
}

fn links(cx: &Cx, text: &str) -> Vec<Link> {
    let mut names = BTreeMap::<String, Option<String>>::new();
    let mut insert = |name: &str, id: &str| {
        let name = name.trim().to_ascii_lowercase();
        if name.chars().count() < 4 {
            return;
        }
        names
            .entry(name)
            .and_modify(|old| {
                if old.as_deref() != Some(id) {
                    *old = None;
                }
            })
            .or_insert_with(|| Some(id.into()));
    };
    for node in cx.s.ix.nodes() {
        insert(&node.title, &node.id);
        insert(&node.id, &node.id);
    }
    for item in notation::entries(&cx.s.p.manifest).into_iter().filter(|item| cx.s.ix.get(&item.record).is_some()) {
        insert(&item.name, &item.record);
        for alias in item.aliases.split(',') {
            insert(alias, &item.record);
        }
    }
    let text = text.to_ascii_lowercase();
    let mut links = Vec::new();
    for (name, id) in names {
        let Some(id) = id else { continue };
        for (start, _) in text.match_indices(&name) {
            let end = start + name.len();
            if text[..start].chars().next_back().is_none_or(boundary) && text[end..].chars().next().is_none_or(boundary)
            {
                links.push(Link { range: start..end, id: id.clone() });
            }
        }
    }
    links.sort_by_key(|link| (link.range.start, std::cmp::Reverse(link.range.len())));
    let mut end = 0;
    links.retain(|link| {
        if link.range.start < end {
            false
        } else {
            end = link.range.end;
            true
        }
    });
    links
}

fn byte(text: &str, character: usize) -> usize {
    text.char_indices().nth(character).map_or(text.len(), |(at, _)| at)
}

/// Notes small enough to render; larger ones show their text.
const RENDER_LIMIT: usize = 2 * 1024 * 1024;

pub fn show(cx: &mut Cx, ui: &mut Ui, rel: &str, stamp: String, text: &str) {
    let lower = rel.to_ascii_lowercase();
    let renderable = (lower.ends_with(".md") || lower.ends_with(".markdown")) && text.len() <= RENDER_LIMIT;
    let mode_id = ui.make_persistent_id(("reader-mode", rel));
    let mut rendered: bool = ui.data_mut(|d| *d.get_persisted_mut_or(mode_id, true));
    if renderable {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut rendered, true, "Rendered").on_hover_text("Formatted text with math and images");
            ui.selectable_value(&mut rendered, false, "Text").on_hover_text("The file as written, with record names highlighted");
        });
        ui.data_mut(|d| d.insert_persisted(mode_id, rendered));
        // A jump to a line needs line positions, which only the text view has.
        if rendered && cx.v.goto_line.as_ref().is_some_and(|g| g.0 == rel) {
            rendered = false;
            ui.data_mut(|d| d.insert_persisted(mode_id, false));
        }
        if rendered {
            egui::ScrollArea::vertical().id_salt(("rendered", rel)).auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(980.0));
                cx.note(ui, rel, text, 15.0);
            });
            return;
        }
    }
    let id = ui.make_persistent_id(("reader", rel));
    let stamps = (stamp, cx.s.ix.revision, cx.s.p.manifest_hash.clone());
    let cached = ui.data(|data| data.get_temp::<MatchCache>(id));
    let cache = cached.filter(|cache| cache.stamps == stamps).unwrap_or_else(|| {
        let links = if text.len() <= 2 * 1024 * 1024 { links(cx, text) } else { vec![] };
        let cache = MatchCache { stamps, links: Arc::new(links) };
        ui.data_mut(|data| data.insert_temp(id, cache.clone()));
        cache
    });
    let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
        let text = text.as_str();
        let font = FontId::monospace(13.0);
        let plain = TextFormat::simple(font.clone(), theme::TEXT);
        let accent = TextFormat::simple(font, theme::ACCENT);
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let mut at = 0;
        for link in cache.links.iter() {
            job.append(&text[at..link.range.start], 0.0, plain.clone());
            job.append(&text[link.range.clone()], 0.0, accent.clone());
            at = link.range.end;
        }
        job.append(&text[at..], 0.0, plain);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    if !cache.links.is_empty() {
        ui.weak("Click a highlighted name to inspect the record.");
    }
    let goto = cx.v.goto_line.take_if(|at| at.0 == rel).map(|at| at.1);
    let mut read_only = text;
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let response = TextEdit::multiline(&mut read_only)
            .id(id.with("text"))
            .layouter(&mut layout)
            .desired_width(f32::INFINITY)
            .frame(egui::Frame::NONE)
            .show(ui);
        let pointer = response.response.interact_pointer_pos().or_else(|| response.response.hover_pos());
        let at = pointer.map(|pos| {
            let cursor = response.galley.cursor_from_pos(pos - response.galley_pos);
            byte(text, cursor.index.0)
        });
        let record = at.and_then(|at| cache.links.iter().find(|link| link.range.contains(&at)));
        if let Some(link) = record {
            if response.response.clicked() {
                cx.acts.push(Act::Select(link.id.clone()));
            }
        }
        let context_key = id.with("context");
        if response.response.secondary_clicked() {
            ui.data_mut(|data| data.insert_temp(context_key, (at.unwrap_or(0), record.map(|link| link.id.clone()))));
        }
        response.response.context_menu(|ui| {
            let selected = response.cursor_range.and_then(|range| {
                let start = byte(text, range.primary.index.0.min(range.secondary.index.0));
                let end = byte(text, range.primary.index.0.max(range.secondary.index.0));
                let slice = text.get(start..end)?;
                let excerpt = slice.trim();
                (!excerpt.is_empty()).then_some((start + slice.len() - slice.trim_start().len(), excerpt))
            });
            let (from, target) =
                ui.data(|data| data.get_temp::<(usize, Option<String>)>(context_key)).unwrap_or_default();
            let from = from.min(text.len());
            let line_start = text[..from].rfind('\n').map_or(0, |at| at + 1);
            let line_end = text[from..].find('\n').map_or(text.len(), |at| from + at);
            let line = &text[line_start..line_end];
            let (start, passage) = selected.unwrap_or((line_start + line.len() - line.trim_start().len(), line.trim()));
            if !passage.is_empty()
                && ui
                    .button(if selected.is_some() { "Find related to selection" } else { "Find related to this line" })
                    .clicked()
            {
                cx.acts.push(Act::SearchPassage(passage.into()));
                ui.close();
            }
            if !passage.is_empty() && ui.button("Create proof-gap task").clicked() {
                cx.acts.push(Act::CaptureProofGap(mathres_core::passage::Passage {
                    path: rel.into(),
                    line: text[..start].bytes().filter(|byte| *byte == b'\n').count() + 1,
                    excerpt: passage.chars().take(8192).collect(),
                }));
                ui.close();
            }
            if !passage.is_empty() && ui.button("Look up notation").clicked() {
                cx.acts.push(Act::Click(crate::mathview::Click::Notation(passage.into())));
                ui.close();
            }
            if let Some(id) = target {
                if ui.button(format!("Inspect {id}")).clicked() {
                    cx.acts.push(Act::Select(id));
                    ui.close();
                }
            }
        });
        if let Some(line) = goto {
            let at =
                if line <= 1 { 0 } else { text.match_indices('\n').nth(line - 2).map_or(text.len(), |(at, _)| at + 1) };
            let cursor = egui::text::CCursor::new(text[..at].chars().count());
            ui.scroll_to_rect(
                response.galley.pos_from_cursor(cursor).translate(response.galley_pos.to_vec2()),
                Some(egui::Align::Center),
            );
        }
    });
}
