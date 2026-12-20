//! Dark theme, fonts and status badges. Every badge carries an icon and a text label, so color is
//! never the only indicator.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, RichText, Stroke, Ui};
use mathres_core::validate::Severity;
use mathres_core::*;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x1b, 0x1d, 0x22);
pub const PANEL: Color32 = Color32::from_rgb(0x22, 0x25, 0x2b);
pub const RAISED: Color32 = Color32::from_rgb(0x2b, 0x2f, 0x37);
pub const LINE: Color32 = Color32::from_rgb(0x3a, 0x3f, 0x4a);
pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xdb, 0xe2);
pub const DIM: Color32 = Color32::from_rgb(0x98, 0x9f, 0xad);
pub const ACCENT: Color32 = Color32::from_rgb(0x6c, 0xa8, 0xf0);

pub fn color(t: Tone) -> Color32 {
    match t {
        Tone::Green => Color32::from_rgb(0x6f, 0xc2, 0x83),
        Tone::Yellow => Color32::from_rgb(0xe0, 0xb9, 0x55),
        Tone::Red => Color32::from_rgb(0xe5, 0x76, 0x6c),
        Tone::Blue => Color32::from_rgb(0x6c, 0xa8, 0xf0),
        Tone::Purple => Color32::from_rgb(0xb6, 0x8c, 0xea),
        Tone::Gray => Color32::from_rgb(0x95, 0x9b, 0xa8),
    }
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

pub fn serif() -> FontFamily {
    FontFamily::Name("serif".into())
}
pub fn serif_bold() -> FontFamily {
    FontFamily::Name("serif-bold".into())
}
pub fn serif_italic() -> FontFamily {
    FontFamily::Name("serif-italic".into())
}

pub fn install(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let system = |names: &[&str]| -> Option<Vec<u8>> {
        let dirs: &[&str] = if cfg!(windows) {
            &["C:/Windows/Fonts/"]
        } else {
            &["/usr/share/fonts/truetype/noto/", "/usr/share/fonts/noto/", "/usr/share/fonts/truetype/dejavu/", "/usr/share/fonts/TTF/", "/usr/share/fonts/dejavu-sans-fonts/"]
        };
        dirs.iter().flat_map(|d| names.iter().map(move |n| format!("{d}{n}"))).find_map(|p| std::fs::read(p).ok())
    };
    // Fallbacks from the default set stay in place, so missing system fonts only change the look.
    let mut fallback = f.families[&FontFamily::Proportional].clone();
    if let Some(b) = system(&["segoeui.ttf", "NotoSans-Regular.ttf", "DejaVuSans.ttf"]) {
        f.font_data.insert("ui".into(), Arc::new(FontData::from_owned(b)));
        fallback.insert(0, "ui".into());
    }
    if let Some(b) = system(&["seguisym.ttf", "NotoSansMath-Regular.ttf", "DejaVuSans.ttf"]) {
        f.font_data.insert("symbols".into(), Arc::new(FontData::from_owned(b)));
        fallback.push("symbols".into());
        if let Some(m) = f.families.get_mut(&FontFamily::Monospace) {
            m.push("symbols".into());
        }
    }
    f.families.insert(FontFamily::Proportional, fallback.clone());
    // The same faces KaTeX uses, so prose and formulas match.
    for (fam, name, file) in [
        ("serif", "km-r", "KaTeX_Main-Regular.ttf"),
        ("serif-bold", "km-b", "KaTeX_Main-Bold.ttf"),
        ("serif-italic", "km-i", "KaTeX_Main-Italic.ttf"),
    ] {
        let mut list = fallback.clone();
        if let Some(b) = ratex_katex_fonts::ttf_bytes(file) {
            f.font_data.insert(name.into(), Arc::new(FontData::from_owned(b.into_owned())));
            list.insert(0, name.into());
        }
        f.families.insert(FontFamily::Name(fam.into()), list);
    }
    ctx.set_fonts(f);

    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = Color32::from_rgb(0x15, 0x17, 0x1b);
        v.faint_bg_color = Color32::from_rgb(0x26, 0x29, 0x30);
        v.override_text_color = None;
        v.hyperlink_color = ACCENT;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.selection.bg_fill = Color32::from_rgb(0x2e, 0x4d, 0x78);
        v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0xdd, 0xe9, 0xfb));
        let r = CornerRadius::same(3);
        for (w, bg, fg) in [
            (&mut v.widgets.noninteractive, PANEL, TEXT),
            (&mut v.widgets.inactive, RAISED, TEXT),
            (&mut v.widgets.hovered, Color32::from_rgb(0x37, 0x3d, 0x48), Color32::WHITE),
            (&mut v.widgets.active, Color32::from_rgb(0x42, 0x4a, 0x58), Color32::WHITE),
            (&mut v.widgets.open, RAISED, TEXT),
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.corner_radius = r;
            w.fg_stroke = Stroke::new(1.0, fg);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        s.spacing.item_spacing = egui::vec2(7.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        use egui::{FontId, TextStyle::*};
        s.text_styles = [
            (Small, FontId::proportional(11.5)),
            (Body, FontId::proportional(13.5)),
            (Button, FontId::proportional(13.5)),
            (Heading, FontId::proportional(17.0)),
            (Monospace, FontId::monospace(13.0)),
        ]
        .into();
    });
}

pub fn dock_style(s: &egui::Style) -> egui_dock::Style {
    let mut d = egui_dock::Style::from_egui(s);
    d.tab_bar.bg_fill = BG;
    d.tab_bar.height = 28.0;
    d.tab_bar.hline_color = LINE;
    d.tab.tab_body.bg_fill = PANEL;
    d.tab.tab_body.stroke = Stroke::NONE;
    d.tab.tab_body.inner_margin = egui::Margin::same(0);
    d.tab.tab_body.corner_radius = CornerRadius::ZERO;
    for t in [&mut d.tab.active, &mut d.tab.inactive, &mut d.tab.focused, &mut d.tab.hovered, &mut d.tab.inactive_with_kb_focus, &mut d.tab.active_with_kb_focus, &mut d.tab.focused_with_kb_focus] {
        t.corner_radius = CornerRadius::ZERO;
        t.outline_color = Color32::TRANSPARENT;
        t.bg_fill = BG;
        t.text_color = DIM;
    }
    for t in [&mut d.tab.active, &mut d.tab.focused, &mut d.tab.active_with_kb_focus, &mut d.tab.focused_with_kb_focus] {
        t.bg_fill = PANEL;
        t.text_color = Color32::WHITE;
    }
    d.tab.hovered.bg_fill = RAISED;
    d.tab.hovered.text_color = TEXT;
    d.separator.color_idle = LINE;
    d.separator.width = 1.0;
    d.separator.extra_interact_width = 6.0;
    d
}

pub fn math_icon(s: MathStatus) -> &'static str {
    match s {
        MathStatus::Open => "○",
        MathStatus::InProgress => "◔",
        MathStatus::Partial => "◑",
        MathStatus::Conditional => "◇",
        MathStatus::Proved => "✔",
        MathStatus::Disproved => "✖",
        MathStatus::FailedApproach => "⊘",
        MathStatus::Superseded => "↷",
        MathStatus::Withdrawn => "−",
    }
}
pub fn formal_icon(s: FormalStatus) -> &'static str {
    match s {
        FormalStatus::NotAttempted => "–",
        FormalStatus::Unverified => "?",
        FormalStatus::Pending => "…",
        FormalStatus::Verified => "✔",
        FormalStatus::Failed => "✖",
        FormalStatus::VerifiedWithAssumptions => "◇",
        FormalStatus::Stale => "⟳",
    }
}

/// Label used wherever a record's mathematical state is shown.
pub fn node_label(n: &Node, unconditional: bool) -> (Tone, &'static str, String) {
    let tone = n.tone(unconditional);
    if n.kind.foundational() && matches!(tone, Tone::Blue) {
        return (tone, "◆", n.kind.label().into());
    }
    let mut l = n.math_status.label().to_string();
    if n.math_status == MathStatus::Proved && !unconditional {
        l += " (open prerequisites)";
        return (tone, "◇", l);
    }
    (tone, math_icon(n.math_status), l)
}

pub fn rigor_help(rigor: Rigor) -> &'static str {
    match rigor {
        Rigor::Heuristic => "Numerical observations support the result. A rigorous bound has not been recorded.",
        Rigor::IntervalCertified => "The recorded computation uses interval bounds to certify its stated result.",
        Rigor::ExactCertified => "The recorded computation certifies its stated result using exact arithmetic.",
        Rigor::FormallyVerified => "The computation is recorded as formally verified. The Formal badge shows MathLedger’s current Lean evidence.",
    }
}

pub fn node_status_help(n: &Node, unconditional: bool) -> String {
    let meaning = match n.math_status {
        MathStatus::Proved if n.kind.computational() => "This computational result is recorded as proved. The Formal badge tracks Lean verification separately.",
        MathStatus::Proved => "The project records a complete mathematical proof. The Formal badge tracks Lean verification separately.",
        MathStatus::Conditional => "The result depends on stated assumptions that remain to be established.",
        MathStatus::Open if n.kind.foundational() => "This record supplies a definition, axiom, or hypothesis used elsewhere in the project.",
        MathStatus::Open => "The question remains open.",
        MathStatus::InProgress => "Work on this result is in progress.",
        MathStatus::Partial => "Some of the stated result has been established.",
        MathStatus::Disproved => "The claim has been disproved.",
        MathStatus::FailedApproach => "The recorded approach failed. The target claim may still be open.",
        MathStatus::Superseded => "A newer result replaces this record.",
        MathStatus::Withdrawn => "The result was withdrawn.",
    };
    let mut text = format!("{}\n{meaning}", node_label(n, unconditional).2);
    if let Some(rigor) = n.rigor.filter(|_| n.kind.computational()) {
        text.push('\n');
        text.push_str(rigor_help(rigor));
    }
    if n.math_status == MathStatus::Proved && !unconditional {
        text.push_str("\nSome recorded prerequisites are still open.");
    }
    text
}

pub fn severity(s: Severity) -> (Color32, &'static str) {
    match s {
        Severity::Error => (color(Tone::Red), "✖ Error"),
        Severity::Warning => (color(Tone::Yellow), "⚠ Warning"),
        Severity::Info => (color(Tone::Blue), "ℹ Info"),
    }
}

/// Compact outlined badge.
pub fn badge(ui: &mut Ui, tone: Tone, icon: &str, text: &str) -> egui::Response {
    let c = color(tone);
    // One indivisible widget, so a badge moves to the next line as a whole instead of wrapping inside.
    let label = format!("{icon} {text}");
    let g = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(12.0), c);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 12.0, ui.spacing().interact_size.y), egui::Sense::hover());
    let b = egui::Rect::from_center_size(r.center(), egui::vec2(r.width(), g.size().y + 4.0));
    ui.painter().rect(b, 3.0, blend(PANEL, c, 0.14), Stroke::new(1.0, blend(PANEL, c, 0.5)), egui::StrokeKind::Inside);
    ui.painter().galley(b.min + egui::vec2(6.0, 2.0), g, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
    resp
}

/// Status icon followed by a title, sharing one baseline.
pub fn icon_text(icon: &str, c: Color32, title: &str) -> egui::text::LayoutJob {
    let f = egui::FontId::proportional(14.0);
    let mut j = egui::text::LayoutJob::default();
    j.append(icon, 0.0, egui::TextFormat::simple(f.clone(), c));
    j.append(title, 7.0, egui::TextFormat::simple(f, TEXT));
    j
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong().color(Color32::WHITE));
    ui.add_space(1.0);
}

pub fn priority_tone(p: Priority) -> Tone {
    match p {
        Priority::Low | Priority::Normal => Tone::Gray,
        Priority::High => Tone::Yellow,
        Priority::Critical => Tone::Red,
    }
}
pub fn task_tone(s: TaskStatus) -> (Tone, &'static str) {
    match s {
        TaskStatus::Backlog => (Tone::Gray, "○"),
        TaskStatus::Active => (Tone::Blue, "▶"),
        TaskStatus::Blocked => (Tone::Yellow, "||"),
        TaskStatus::Completed => (Tone::Green, "✔"),
        TaskStatus::Abandoned => (Tone::Gray, "⊘"),
    }
}
