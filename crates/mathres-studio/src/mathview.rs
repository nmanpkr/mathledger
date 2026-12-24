//! Typesetting of parsed mathematical text: formulas through RaTeX (KaTeX-compatible, offline),
//! prose with a baseline-aware line breaker so inline formulas sit correctly in the text.

use crate::markdown::{self, Block, Inline, Style};
use crate::theme;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Pos2, Rect, RichText, Sense, TextureHandle, Ui};
use mathres_core::Tone;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
struct Formula {
    tex: TextureHandle,
    size: egui::Vec2,
    /// Distance from the top to the baseline.
    ascent: f32,
}

#[derive(Default)]
pub struct MathCache {
    formulas: HashMap<(String, bool, u32), (Result<Formula, String>, u64)>,
    docs: HashMap<u64, (Arc<Vec<Block>>, u64)>,
    frame: u64,
    spent: Duration,
}

/// What the user clicked in rendered text.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    Record(String),
    Url(String),
    Search(String),
    Notation(String),
}

const PAD: f32 = 1.0;

impl MathCache {
    /// Call once per frame: resets the time budget and drops formulas not shown for a while.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.spent = Duration::ZERO;
        if self.frame.is_multiple_of(600) {
            let old = self.frame.saturating_sub(1200);
            self.formulas.retain(|_, (_, f)| *f > old);
            self.docs.retain(|_, (_, f)| *f > old);
        }
    }

    fn parse(&mut self, src: &str) -> Arc<Vec<Block>> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        src.hash(&mut h);
        let f = self.frame;
        let e = self.docs.entry(h.finish()).or_insert_with(|| (Arc::new(markdown::parse(src)), f));
        e.1 = f;
        e.0.clone()
    }

    /// `None` while the per-frame budget is exhausted; the caller shows the source meanwhile.
    fn formula(&mut self, ctx: &egui::Context, tex: &str, display: bool, size: f32) -> Option<Result<Formula, String>> {
        let ppp = ctx.pixels_per_point();
        let key = (tex.to_string(), display, (size * ppp * 4.0) as u32);
        if let Some((r, f)) = self.formulas.get_mut(&key) {
            *f = self.frame;
            return Some(r.clone());
        }
        if self.spent > Duration::from_millis(8) {
            ctx.request_repaint();
            return None;
        }
        let t = Instant::now();
        let r = render(ctx, tex, display, size, ppp);
        self.spent += t.elapsed();
        self.formulas.insert(key, (r.clone(), self.frame));
        Some(r)
    }
}

fn render(ctx: &egui::Context, tex: &str, display: bool, size: f32, ppp: f32) -> Result<Formula, String> {
    use ratex_types::{color::Color, math_style::MathStyle};
    if tex.len() > 20_000 {
        return Err("formula is too long to typeset".into());
    }
    // A malformed formula must never take the application down with it.
    let res = std::panic::catch_unwind(|| -> Result<(Vec<u8>, f64), String> {
        let nodes = ratex_parser::parser::parse(tex).map_err(|e| e.to_string())?;
        let c = theme::TEXT;
        let opts = ratex_layout::LayoutOptions {
            style: if display { MathStyle::Display } else { MathStyle::Text },
            color: Color::new(c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0),
            ..Default::default()
        };
        let b = ratex_layout::layout(&nodes, &opts);
        ratex_layout::validate_layout(&b).map_err(|e| format!("{e:?}"))?;
        let list = ratex_layout::to_display_list(&b);
        let png = ratex_render::render_to_png(
            &list,
            &ratex_render::RenderOptions {
                font_size: size,
                padding: PAD,
                background_color: Color::new(0.0, 0.0, 0.0, 0.0),
                device_pixel_ratio: ppp,
                ..Default::default()
            },
        )?;
        Ok((png, list.height))
    });
    let (png, height) = res.unwrap_or_else(|_| Err("internal typesetting error".into()))?;
    let img = image::load_from_memory(&png).map_err(|e| e.to_string())?.to_rgba8();
    let dim = [img.width() as usize, img.height() as usize];
    let max = ctx.input(|i| i.max_texture_side);
    if dim[0] > max || dim[1] > max {
        return Err("formula is too large to display".into());
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied(dim, img.as_raw());
    Ok(Formula {
        tex: ctx.load_texture("formula", ci, egui::TextureOptions::LINEAR),
        size: vec2(dim[0] as f32, dim[1] as f32) / ppp,
        ascent: height as f32 * size + PAD,
    })
}

/// Parse a formula without drawing it; used for diagnostics in the editor.
pub fn check_tex(tex: &str) -> Result<(), String> {
    std::panic::catch_unwind(|| ratex_parser::parser::parse(tex).map(|_| ()).map_err(|e| e.to_string()))
        .unwrap_or_else(|_| Err("internal parser error".into()))
}

pub struct Renderer<'a> {
    pub cache: &'a mut MathCache,
    pub size: f32,
    pub click: Option<Click>,
    /// Title lookup for record links; `None` marks a broken link.
    pub title: &'a dyn Fn(&str) -> Option<String>,
    /// Where local images are looked up; `None` shows image links as links.
    pub images: Option<&'a ImageBase>,
}

/// Images in a note: paths are relative to the note's folder and must stay inside the project.
pub struct ImageBase {
    pub root: std::path::PathBuf,
    pub dir: String,
}

/// A `file://` URI for the image loaders: `file:///C:/dir/f.png` for a drive path, `file://host/share/f.png`
/// for a network path, `file:///dir/f.png` elsewhere. Drops the `\\?\` prefix of canonical Windows paths.
pub fn file_uri(path: &std::path::Path) -> String {
    let p = path.to_string_lossy();
    if let Some(unc) = p.strip_prefix(r"\\?\UNC\").or_else(|| p.strip_prefix(r"\\")).filter(|r| !r.starts_with("?\\")) {
        return format!("file://{}", unc.replace('\\', "/"));
    }
    let p = p.strip_prefix(r"\\?\").unwrap_or(&p).replace('\\', "/");
    if p.starts_with('/') { format!("file://{p}") } else { format!("file:///{p}") }
}

pub const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

impl ImageBase {
    /// The image file for a Markdown target, if it is a local image inside the project.
    pub fn resolve(&self, target: &str) -> Option<std::path::PathBuf> {
        if target.contains("://") || target.starts_with("data:") {
            return None;
        }
        let target = target.split(['#', '?']).next()?.replace('\\', "/");
        let ext = target.rsplit_once('.')?.1.to_ascii_lowercase();
        if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            return None;
        }
        let rel = if let Some(abs) = target.strip_prefix('/') { abs.to_string() } else if self.dir.is_empty() { target.clone() } else { format!("{}/{target}", self.dir) };
        // Collapse "a/../b" so a note may point at a sibling folder, but never above the project root.
        let mut parts: Vec<&str> = vec![];
        for c in rel.split('/') {
            match c {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                c => parts.push(c),
            }
        }
        let file = mathres_core::fsx::resolve(&self.root, &parts.join("/")).ok()?;
        file.is_file().then_some(file)
    }
}

impl Renderer<'_> {
    pub fn show(&mut self, ui: &mut Ui, src: &str) {
        let doc = self.cache.parse(src);
        self.blocks(ui, &doc);
    }

    /// Draw a paragraph made only of image links as images. False if it is anything else.
    fn image(&mut self, ui: &mut Ui, inl: &[Inline]) -> bool {
        let Some(base) = self.images else { return false };
        let mut files = vec![];
        for i in inl {
            match i {
                Inline::Link { target, wiki: false, text } => match base.resolve(target) {
                    Some(f) => files.push((f, text.clone())),
                    None => return false,
                },
                Inline::Break => {}
                Inline::Text(t, _) if t.trim().is_empty() => {}
                _ => return false,
            }
        }
        if files.is_empty() {
            return false;
        }
        for (f, alt) in files {
            let uri = file_uri(&f);
            let w = ui.available_width().min(900.0);
            let r = ui.add(egui::Image::new(uri).max_width(w).fit_to_original_size(1.0).max_width(w).corner_radius(3));
            if !alt.is_empty() && alt != f.to_string_lossy() {
                r.on_hover_text(&alt);
            }
            ui.add_space(4.0);
        }
        true
    }

    fn blocks(&mut self, ui: &mut Ui, v: &[Block]) {
        for b in v {
            self.block(ui, b);
        }
    }

    fn block(&mut self, ui: &mut Ui, b: &Block) {
        match b {
            Block::Para(i) if self.image(ui, i) => {}
            Block::Para(i) => self.flow(ui, i, self.size, false),
            Block::Heading(l, i) => {
                let s = self.size * [1.5, 1.28, 1.12, 1.0][(*l as usize - 1).min(3)];
                ui.add_space(4.0);
                self.flow(ui, i, s, true);
            }
            Block::Code(c) => {
                egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(8).corner_radius(3).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(c.trim_end()).monospace().size(self.size * 0.86)).wrap());
                });
            }
            Block::Quote(v) => {
                let r = ui.indent("quote", |ui| self.blocks(ui, v)).response.rect;
                let _ = r;
            }
            Block::List(start, items) => {
                for (k, it) in items.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        let m = start.map(|s| format!("{}.", s + k as u64)).unwrap_or_else(|| "•".into());
                        ui.add_sized([20.0, self.size * 1.4], egui::Label::new(RichText::new(m).family(theme::serif()).size(self.size)));
                        ui.vertical(|ui| self.blocks(ui, it));
                    });
                }
            }
            Block::Math { tex, number } => self.display(ui, tex, *number),
            Block::Table(rows) => {
                egui::ScrollArea::horizontal().id_salt(ui.next_auto_id()).show(ui, |ui| {
                    egui::Grid::new(ui.next_auto_id()).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                        for (k, r) in rows.iter().enumerate() {
                            for c in r {
                                ui.horizontal(|ui| {
                                    ui.set_max_width(320.0);
                                    self.flow(ui, c, self.size, k == 0);
                                });
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            Block::Rule => {
                ui.separator();
            }
            Block::Env { kind, title, number, body } => {
                let proof = kind == "proof";
                let tone = match kind.as_str() {
                    "definition" => Tone::Blue,
                    "conjecture" => Tone::Yellow,
                    _ => Tone::Gray,
                };
                let mut head = kind[..1].to_uppercase() + &kind[1..];
                if let Some(n) = number {
                    head += &format!(" {n}");
                }
                let mut v = vec![Inline::Text(head, Style { bold: !proof, italic: proof, code: false })];
                if !title.is_empty() {
                    v.push(Inline::Text(format!(" ({title})"), Style::default()));
                }
                v.push(Inline::Text(".".into(), Style { bold: !proof, ..Default::default() }));
                let f = egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 6, bottom: 6 });
                let f = if proof { f } else { f.fill(theme::blend(theme::PANEL, theme::color(tone), 0.08)).corner_radius(3) };
                f.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.flow(ui, &v, self.size, false);
                    self.blocks(ui, body);
                    if proof {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| ui.label(RichText::new("□").size(self.size)));
                    }
                });
            }
        }
    }

    fn display(&mut self, ui: &mut Ui, tex: &str, number: Option<usize>) {
        match self.cache.formula(ui.ctx(), tex, true, self.size * 1.06) {
            Some(Ok(f)) => {
                let avail = ui.available_width();
                let lab = if number.is_some() { 44.0 } else { 0.0 };
                let (rect, response) = ui.allocate_exact_size(vec2(avail, f.size.y + 8.0), Sense::click());
                response.context_menu(|ui| {
                    if ui.button("Look up notation").clicked() {
                        self.click = Some(Click::Notation(tex.into()));
                        ui.close();
                    }
                    if ui.button("Find related to this equation").clicked() {
                        self.click = Some(Click::Search(tex.into()));
                        ui.close();
                    }
                });
                // Shrink over-wide formulas instead of clipping them.
                let k = ((avail - lab) / f.size.x).clamp(0.35, 1.0);
                let r = Rect::from_center_size(pos2(rect.center().x - lab / 2.0, rect.center().y), f.size * k);
                let r = r.translate(vec2((rect.left() - r.left()).max(0.0), 0.0));
                image(ui.painter(), &f, r);
                if let Some(n) = number {
                    let font = FontId::new(self.size, theme::serif());
                    ui.painter().text(rect.right_center(), egui::Align2::RIGHT_CENTER, format!("({n})"), font, theme::TEXT);
                }
            }
            Some(Err(e)) => math_error(ui, tex, &e, self.size),
            None => {
                ui.weak(RichText::new(tex).monospace());
            }
        }
    }

    /// Lay out words and formulas on shared baselines.
    fn flow(&mut self, ui: &mut Ui, v: &[Inline], size: f32, bold: bool) {
        enum Item {
            Word(Arc<egui::Galley>, f32, Option<usize>),
            Math(Formula, String),
            Space(f32),
            Break,
        }
        let mut items: Vec<Item> = vec![];
        let mut links: Vec<(Click, bool, String)> = vec![];
        let mut errors: Vec<(String, String)> = vec![];
        let painter = ui.painter().clone();
        let space = size * 0.27;
        let words = |items: &mut Vec<Item>, t: &str, font: FontId, color: Color32, link: Option<usize>| {
            for (k, w) in t.split(' ').enumerate() {
                if k > 0 {
                    items.push(Item::Space(space));
                }
                if !w.is_empty() {
                    let g = painter.layout_no_wrap(w.to_string(), font.clone(), color);
                    let asc = g.rows.first().and_then(|r| r.glyphs.first()).map_or(size * 0.8, |g| g.font_ascent.max(g.font_face_ascent));
                    items.push(Item::Word(g, asc, link));
                }
            }
        };
        for i in v {
            match i {
                Inline::Text(t, s) => {
                    let font = if s.code {
                        FontId::monospace(size * 0.88)
                    } else if s.bold || bold {
                        FontId::new(size, theme::serif_bold())
                    } else if s.italic {
                        FontId::new(size, theme::serif_italic())
                    } else {
                        FontId::new(size, theme::serif())
                    };
                    words(&mut items, &t.replace('\n', " "), font, if s.code { Color32::from_rgb(0xd7, 0xba, 0x9c) } else { theme::TEXT }, None);
                }
                Inline::Link { text, target, wiki } => {
                    let (mut label, mut ok, mut hover) = (text.clone(), true, target.clone());
                    if *wiki {
                        match (self.title)(target) {
                            Some(t) => {
                                if text == target {
                                    label = t.clone();
                                }
                                hover = format!("{target}: {t}");
                            }
                            None => {
                                ok = false;
                                hover = format!("{target} does not exist");
                            }
                        }
                    }
                    let c = if ok { theme::ACCENT } else { theme::color(Tone::Red) };
                    links.push((if *wiki { Click::Record(target.clone()) } else { Click::Url(target.clone()) }, ok, hover));
                    // Titles may themselves contain formulas, shown as source inside links.
                    words(&mut items, &label, FontId::new(size, theme::serif()), c, Some(links.len() - 1));
                }
                Inline::Math(tex) => match self.cache.formula(ui.ctx(), tex, false, size * 1.02) {
                    Some(Ok(f)) => items.push(Item::Math(f, tex.clone())),
                    r => {
                        let c = if r.is_some() { theme::color(Tone::Red) } else { theme::DIM };
                        words(&mut items, &format!("${tex}$"), FontId::monospace(size * 0.88), c, None);
                        if let Some(Err(e)) = r {
                            errors.push((tex.clone(), e));
                        }
                    }
                },
                Inline::Break => items.push(Item::Break),
            }
        }

        let width = ui.available_width().max(60.0);
        // Unbreakable clusters: "($x$)," must not be split at the formula boundary.
        struct Placed(usize, f32);
        let wh = |i: &Item| match i {
            Item::Word(g, a, _) => (g.size().x, *a, g.size().y - a),
            Item::Math(f, _) => {
                let k = (width / f.size.x).min(1.0);
                (f.size.x * k, f.ascent * k, (f.size.y - f.ascent) * k)
            }
            Item::Space(w) => (*w, 0.0, 0.0),
            Item::Break => (0.0, 0.0, 0.0),
        };
        let mut lines: Vec<Vec<Placed>> = vec![vec![]];
        let mut x = 0.0;
        let mut k = 0;
        while k < items.len() {
            match &items[k] {
                Item::Space(w) => {
                    if x > 0.0 {
                        x += w;
                    }
                    k += 1;
                }
                Item::Break => {
                    lines.push(vec![]);
                    x = 0.0;
                    k += 1;
                }
                _ => {
                    let end = (k..items.len()).find(|&j| matches!(items[j], Item::Space(_) | Item::Break)).unwrap_or(items.len());
                    let w: f32 = items[k..end].iter().map(|i| wh(i).0).sum();
                    if x > 0.0 && x + w > width && w <= width {
                        lines.push(vec![]);
                        x = 0.0;
                    }
                    for j in k..end {
                        let w = wh(&items[j]).0;
                        if x > 0.0 && x + w > width {
                            lines.push(vec![]);
                            x = 0.0;
                        }
                        if let Some(l) = lines.last_mut() {
                            l.push(Placed(j, x));
                        }
                        x += w;
                    }
                    k = end;
                }
            }
        }
        let (amin, dmin, lead) = (size * 0.85, size * 0.3, size * 0.28);
        let metrics: Vec<(f32, f32)> = lines
            .iter()
            .map(|l| l.iter().fold((amin, dmin), |(a, d), Placed(j, _)| (a.max(wh(&items[*j]).1), d.max(wh(&items[*j]).2))))
            .collect();
        let height: f32 = metrics.iter().map(|(a, d)| a + d + lead).sum();
        let used = lines.iter().filter_map(|l| l.last().map(|Placed(j, x)| x + wh(&items[*j]).0)).fold(0.0, f32::max);
        let (rect, resp) = ui.allocate_exact_size(vec2(used.min(width), height), Sense::click_and_drag());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let id = resp.id;
        let selection_id = egui::Id::unique("rendered-math-selection");
        let mut selection = ui.data(|data| data.get_temp::<(egui::Id, usize, usize)>(selection_id));
        if resp.dragged_by(egui::PointerButton::Primary) || resp.drag_started_by(egui::PointerButton::Primary) {
            let closest = |point: Pos2| {
                let mut y = rect.top();
                let mut closest = None::<(usize, f32)>;
                for (row, &(a, d)) in lines.iter().zip(&metrics) {
                    for Placed(index, x) in row {
                        let left = rect.left() + x;
                        let right = left + wh(&items[*index]).0;
                        let distance = (point.x - point.x.clamp(left, right)).powi(2)
                            + (point.y - point.y.clamp(y, y + a + d + lead)).powi(2);
                        if closest.is_none_or(|(_, best)| distance < best) {
                            closest = Some((*index, distance));
                        }
                    }
                    y += a + d + lead;
                }
                closest.map(|(index, _)| index)
            };
            if let Some(end) = resp.interact_pointer_pos().and_then(closest) {
                let first = selection.filter(|(selected, _, _)| *selected == id).map(|(_, anchor, _)| anchor);
                let start = if resp.drag_started_by(egui::PointerButton::Primary) || first.is_none() {
                    ui.input(|input| input.pointer.press_origin()).and_then(closest).unwrap_or(end)
                } else {
                    first.unwrap_or(end)
                };
                selection = Some((id, start, end));
                ui.data_mut(|data| data.insert_temp(selection_id, (id, start, end)));
            }
        } else if resp.clicked_by(egui::PointerButton::Primary) {
            ui.data_mut(|data| data.remove::<(egui::Id, usize, usize)>(selection_id));
            selection = None;
        }
        let selected = selection.filter(|(selected, _, _)| *selected == id)
            .and_then(|(_, a, b)| (!items.is_empty() && a < items.len() && b < items.len()).then_some(a.min(b)..=a.max(b)));
        resp.context_menu(|ui| {
            let label = if selected.is_some() { "Find related to selection" } else { "Find related to this passage" };
            let search = ui.button(label).clicked();
            let notation = ui.button("Look up notation").clicked();
            if search || notation {
                let mut passage = String::new();
                let items = selected.as_ref().map_or(items.as_slice(), |range| &items[range.clone()]);
                for item in items {
                    match item {
                        Item::Word(g, ..) => passage.push_str(g.text()),
                        Item::Math(_, tex) => passage.push_str(&format!("{}{}{}", "$", tex, "$")),
                        Item::Space(_) => passage.push(' '),
                        Item::Break => passage.push('\n'),
                    }
                }
                self.click = Some(if notation { Click::Notation(passage) } else { Click::Search(passage) });
                ui.close();
            }
        });
        let mut y = rect.top();
        for (l, (a, d)) in lines.iter().zip(&metrics) {
            let base = y + lead / 2.0 + a;
            for Placed(j, x) in l {
                let p = pos2(rect.left() + x, base);
                if selected.as_ref().is_some_and(|range| range.contains(j)) {
                    let width = wh(&items[*j]).0;
                    let selection = Rect::from_min_size(pos2(p.x, y + lead / 2.0), vec2(width, a + d));
                    ui.painter().rect_filled(selection, 0.0, ui.visuals().selection.bg_fill);
                }
                match &items[*j] {
                    Item::Word(g, asc, link) => {
                        let at = pos2(p.x, p.y - asc);
                        if let Some(li) = link {
                            let r = Rect::from_min_size(at, g.size());
                            let resp = ui.interact(r, id.with(*j), Sense::click()).on_hover_text(&links[*li].2);
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                ui.painter().hline(r.x_range(), p.y + 2.0, egui::Stroke::new(1.0, theme::ACCENT));
                            }
                            if resp.clicked() && links[*li].1 {
                                self.click = Some(links[*li].0.clone());
                            }
                        }
                        ui.painter().galley(at, g.clone(), theme::TEXT);
                    }
                    Item::Math(f, _) => {
                        let k = (width / f.size.x).min(1.0);
                        image(ui.painter(), f, Rect::from_min_size(pos2(p.x, p.y - f.ascent * k), f.size * k));
                    }
                    _ => {}
                }
            }
            y += a + d + lead;
        }
        for (tex, e) in errors {
            ui.label(RichText::new(format!("⚠ {tex}: {e}")).small().color(theme::color(Tone::Red)));
        }
    }
}

fn image(p: &egui::Painter, f: &Formula, r: Rect) {
    // Snap to physical pixels so thin strokes stay sharp.
    let ppp = p.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r = Rect::from_min_size(pos2(snap(r.min.x), snap(r.min.y)), r.size());
    p.image(f.tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

fn math_error(ui: &mut Ui, tex: &str, e: &str, size: f32) {
    let c = theme::color(Tone::Red);
    egui::Frame::new().stroke(egui::Stroke::new(1.0, c)).inner_margin(6).corner_radius(3).show(ui, |ui| {
        ui.label(RichText::new(format!("$${tex}$$")).monospace().size(size * 0.88));
        ui.label(RichText::new(format!("⚠ {e}")).small().color(c));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_notation_parses_and_errors_are_reported() {
        for ok in ["\\begin{cases} n/2 & n \\text{ even},\\\\ 1 & \\text{else}\\end{cases}", "\\sum_{k>n} \\frac{1}{k^2}", "\\mathbb{Z}/2^k\\mathbb{Z} \\to \\{0,1\\}^k", "\\left(1+\\frac1x\\right)^{o}\\blacksquare"] {
            check_tex(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        assert!(check_tex("\\frac{1}{").is_err());
        assert!(check_tex("\\nosuchcommand x").is_err());
    }
    #[test]
    fn rendering_produces_textures_and_survives_bad_input() {
        let ctx = egui::Context::default();
        let f = render(&ctx, "x^2+\\int_0^1 f", true, 16.0, 2.0).unwrap();
        assert!(f.size.x > 40.0 && f.ascent > 5.0 && f.ascent < f.size.y);
        assert!(render(&ctx, "\\frac{", false, 16.0, 1.0).is_err());
    }
}
