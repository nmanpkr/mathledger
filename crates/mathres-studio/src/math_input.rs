use crate::mathview::{MathCache, Renderer};
use crate::session::Session;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Key, TextEdit, Ui,
};
use std::sync::{Arc, Mutex};

pub fn notation_settings(ui: &mut Ui, manifest: &mut mathres_core::Manifest) {
    let mut entries = mathres_core::notation::entries(manifest);
    let mut changed = false;
    let mut remove = None;
    for (index, item) in entries.iter_mut().enumerate() {
        ui.push_id(("notation", index), |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |=
                    ui.add(TextEdit::singleline(&mut item.name).hint_text("Name").desired_width(125.0)).changed();
                changed |= ui.add(TextEdit::singleline(&mut item.tex).hint_text("TeX").desired_width(135.0)).changed();
                changed |= ui
                    .add(TextEdit::singleline(&mut item.aliases).hint_text("Search aliases").desired_width(110.0))
                    .changed();
                changed |= ui
                    .add(TextEdit::singleline(&mut item.record).hint_text("Record ID (optional)").desired_width(125.0))
                    .changed();
                if ui.button("Remove").clicked() {
                    remove = Some(index);
                }
            });
            if !item.tex.trim().is_empty() {
                if let Err(error) = crate::mathview::check_tex(&item.tex) {
                    ui.colored_label(crate::theme::color(mathres_core::Tone::Red), error);
                }
            }
        });
    }
    if let Some(index) = remove {
        entries.remove(index);
        changed = true;
    }
    if ui.button("+ Notation").clicked() {
        entries.push(Default::default());
        changed = true;
    }
    if changed {
        mathres_core::notation::set(manifest, &entries);
    }
}

struct Template {
    name: &'static str,
    words: &'static str,
    tex: &'static str,
    fields: &'static [&'static str],
}

const TEMPLATES: &[Template] = &[
    Template {
        name: "Fraction",
        words: "divide ratio",
        tex: r"\frac{numerator}{denominator}",
        fields: &["numerator", "denominator"],
    },
    Template { name: "Square root", words: "sqrt radical", tex: r"\sqrt{expression}", fields: &["expression"] },
    Template {
        name: "Sum",
        words: "summation sigma",
        tex: r"\sum_{lower}^{upper} term",
        fields: &["lower", "upper", "term"],
    },
    Template {
        name: "Integral",
        words: "antiderivative",
        tex: r"\int_{lower}^{upper} integrand\,dx",
        fields: &["lower", "upper", "integrand"],
    },
    Template {
        name: "Limit",
        words: "convergence tends",
        tex: r"\lim_{x\to point} expression",
        fields: &["point", "expression"],
    },
    Template { name: "Power", words: "superscript exponent", tex: r"{base}^{exponent}", fields: &["base", "exponent"] },
    Template { name: "Subscript", words: "index", tex: r"{base}_{index}", fields: &["base", "index"] },
    Template {
        name: "Piecewise",
        words: "cases conditions",
        tex: r"\begin{cases} first & condition_1 \\ second & condition_2 \end{cases}",
        fields: &["first", "condition_1", "second", "condition_2"],
    },
    Template {
        name: "Matrix",
        words: "array grid",
        tex: r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        fields: &["a", "b", "c", "d"],
    },
    Template { name: "Alpha", words: "greek", tex: r"\alpha", fields: &[] },
    Template { name: "Belongs to", words: "element member in", tex: r"\in", fields: &[] },
    Template { name: "For all", words: "universal quantifier", tex: r"\forall", fields: &[] },
    Template { name: "There exists", words: "existential quantifier", tex: r"\exists", fields: &[] },
    Template { name: "Infinity", words: "infty", tex: r"\infty", fields: &[] },
];

#[derive(Clone, Default)]
struct Picker {
    explicit: Option<String>,
    inline: Option<(usize, String)>,
    dismissed: Option<(usize, String)>,
    fields: Vec<&'static str>,
    editor: Option<egui::Id>,
    lean: Option<LeanPaste>,
    show_diagnostics: bool,
}

#[derive(Clone, Default)]
struct LeanPaste {
    source: String,
    tex: String,
}

fn lean_tex(source: &str) -> String {
    let mut tex = String::new();
    for ch in source.trim().chars() {
        let symbol = match ch {
            '∀' => r"\forall ",
            '∃' => r"\exists ",
            '→' => r"\to ",
            '↔' => r"\leftrightarrow ",
            '⇒' => r"\Rightarrow ",
            '↦' => r"\mapsto ",
            '∈' => r"\in ",
            '∉' => r"\notin ",
            '⊆' => r"\subseteq ",
            '⊂' => r"\subset ",
            '∪' => r"\cup ",
            '∩' => r"\cap ",
            '≤' => r"\le ",
            '≥' => r"\ge ",
            '≠' => r"\ne ",
            '∧' => r"\land ",
            '∨' => r"\lor ",
            '¬' => r"\neg ",
            '×' => r"\times ",
            '∘' => r"\circ ",
            '∞' => r"\infty ",
            'ℕ' => r"\mathbb{N}",
            'ℤ' => r"\mathbb{Z}",
            'ℚ' => r"\mathbb{Q}",
            'ℝ' => r"\mathbb{R}",
            'ℂ' => r"\mathbb{C}",
            'α' => r"\alpha ",
            'β' => r"\beta ",
            'γ' => r"\gamma ",
            'δ' => r"\delta ",
            'ε' => r"\varepsilon ",
            'λ' => r"\lambda ",
            'π' => r"\pi ",
            'σ' => r"\sigma ",
            'Ω' => r"\Omega ",
            '∅' => r"\varnothing ",
            '∑' => r"\sum ",
            '∫' => r"\int ",
            '⟨' => r"\langle ",
            '⟩' => r"\rangle ",
            '⟦' => r"\llbracket ",
            '⟧' => r"\rrbracket ",
            '_' => r"\_",
            '{' => r"\{",
            '}' => r"\}",
            '%' => r"\%",
            '$' => r"\$",
            '#' => r"\#",
            '&' => r"\&",
            '\\' => r"\backslash ",
            '\n' | '\r' => " ",
            ch => {
                tex.push(ch);
                continue;
            }
        };
        tex.push_str(symbol);
    }
    tex.trim_end().into()
}

fn formula_insert(text: &str, at: usize, tex: &str) -> String {
    let before = text[..at].rsplit('\n').next().unwrap_or("");
    if before.matches('$').count() % 2 == 1 || text[..at].matches("$$").count() % 2 == 1 {
        tex.into()
    } else {
        format!("{}{}{}", "$", tex, "$")
    }
}

fn closing_brace(tex: &str) -> Option<String> {
    if tex.trim_end().ends_with('{') {
        return None;
    }
    let mut depth = 0i32;
    let mut escaped = false;
    for ch in tex.chars() {
        if escaped {
            escaped = false;
        } else {
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth < 0 {
                return None;
            }
        }
    }
    (depth == 1).then(|| format!("{tex}}}")).filter(|fixed| crate::mathview::check_tex(fixed).is_ok())
}

fn byte(text: &str, index: usize) -> usize {
    text.char_indices().nth(index).map_or(text.len(), |(at, _)| at)
}

fn trigger(text: &str, at: usize) -> Option<(usize, String)> {
    let before = &text[..at];
    let (head, search) = before.rsplit_once('[')?;
    if search.is_empty()
        || search.len() > 32
        || head.ends_with(['[', '\\', '!'])
        || !head.chars().last().is_none_or(|ch| ch.is_whitespace() || matches!(ch, '$' | '(' | '='))
        || !search.chars().all(|ch| ch.is_ascii_alphabetic() || ch == ' ')
    {
        return None;
    }
    Some((head.len(), search.into()))
}

fn select(out: &mut egui::text_edit::TextEditOutput, ui: &Ui, text: &str, at: usize, len: usize) {
    let start = text[..at].chars().count();
    let end = start + text[at..at + len].chars().count();
    out.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
    out.state.clone().store(ui.ctx(), out.response.id);
    out.response.request_focus();
}

pub fn edit(
    ui: &mut Ui,
    session: &Session,
    text: &mut String,
    widget: impl FnOnce(&mut Ui, &mut String) -> egui::text_edit::TextEditOutput,
) -> egui::text_edit::TextEditOutput {
    let key = ui.next_auto_id().with("math-input");
    let mut picker = ui.data(|data| data.get_temp::<Picker>(key)).unwrap_or_default();
    let (open, paste) = ui
        .horizontal_wrapped(|ui| {
            (ui.small_button("Insert Math").clicked(), ui.small_button("Paste Lean notation").clicked())
        })
        .inner;
    if open {
        picker.explicit = Some(String::new());
        picker.lean = None;
    }
    if paste {
        picker.lean = Some(LeanPaste::default());
        picker.explicit = None;
        picker.inline = None;
    }
    let tab = !picker.fields.is_empty()
        && picker.editor.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Tab));
    let mut out = widget(ui, text);
    picker.editor = Some(out.response.id);
    let (start, end) = out.state.cursor.char_range().map_or((text.len(), text.len()), |range| {
        let a = byte(text, range.primary.index.0);
        let b = byte(text, range.secondary.index.0);
        (a.min(b), a.max(b))
    });
    let candidate = (start == end).then(|| trigger(text, end)).flatten();
    if out.response.has_focus() || picker.inline != candidate {
        picker.inline = candidate.filter(|value| out.response.has_focus() && picker.dismissed.as_ref() != Some(value));
    }
    let inline = picker.inline.clone();
    if let Some(draft) = &mut picker.lean {
        let mut insert = false;
        let mut close = false;
        egui::Window::new("Paste Lean notation").id(key.with("lean-paste")).collapsible(false).show(ui.ctx(), |ui| {
            let label = ui.label("Lean notation");
            let source = ui
                .add(TextEdit::multiline(&mut draft.source).desired_rows(3).desired_width(340.0))
                .labelled_by(label.id);
            if paste {
                source.request_focus();
            }
            if source.changed() {
                draft.tex = lean_tex(&draft.source);
            }
            let label = ui.label("Editable TeX");
            ui.add(TextEdit::multiline(&mut draft.tex).desired_rows(2).desired_width(340.0)).labelled_by(label.id);
            let valid = if draft.tex.trim().is_empty() {
                false
            } else {
                match crate::mathview::check_tex(&draft.tex) {
                    Ok(()) => {
                        let cache = ui.data_mut(|data| {
                            data.get_temp_mut_or_default::<Arc<Mutex<MathCache>>>(key.with("lean-preview")).clone()
                        });
                        let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
                        cache.begin_frame();
                        let mut renderer = Renderer { cache: &mut cache, size: 16.0, click: None, title: &|_| None, images: None };
                        renderer.show(ui, &format!("$$\n{}\n$$", draft.tex));
                        true
                    }
                    Err(error) => {
                        ui.colored_label(crate::theme::color(mathres_core::Tone::Red), error);
                        false
                    }
                }
            };
            ui.horizontal(|ui| {
                insert = ui.add_enabled(valid, egui::Button::new("Insert notation")).clicked();
                close = ui.button("Cancel").clicked();
            });
        });
        if insert {
            let insert = formula_insert(text, start, draft.tex.trim());
            text.replace_range(start..end, &insert);
            select(&mut out, ui, text, start + insert.len(), 0);
            picker.fields.clear();
            close = true;
        }
        if close {
            picker.lean = None;
        }
    } else if picker.explicit.is_some() || inline.is_some() {
        let named = mathres_core::notation::entries(&session.p.manifest);
        let panel = egui::Window::new("Insert Math").id(key.with("picker")).collapsible(false).resizable(false);
        let mut picked = None;
        let mut close = false;
        panel.show(ui.ctx(), |ui| {
            let query = if let Some(query) = &mut picker.explicit {
                let field = ui.add(
                    TextEdit::singleline(query)
                        .hint_text("Find notation, a template, or a record")
                        .desired_width(290.0),
                );
                if open {
                    field.request_focus();
                }
                query.to_lowercase()
            } else {
                let query = inline.as_ref().map_or("", |(_, query)| query);
                ui.label(format!("Search: {query}"));
                query.to_lowercase()
            };
            let matches = |name: &str, aliases: &str| {
                let haystack = format!("{name} {aliases}").to_lowercase();
                query.split_whitespace().all(|word| haystack.contains(word))
            };
            let cache =
                ui.data_mut(|data| data.get_temp_mut_or_default::<Arc<Mutex<MathCache>>>(key.with("preview")).clone());
            let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.begin_frame();
            let mut preview = |ui: &mut Ui, label: &str, tex: &str| {
                let clicked = ui
                    .horizontal_wrapped(|ui| {
                        let clicked = ui.button(label).clicked();
                        let mut renderer = Renderer { cache: &mut cache, size: 14.0, click: None, title: &|_| None, images: None };
                        renderer.show(ui, &format!("$$\n{tex}\n$$"));
                        clicked
                    })
                    .inner;
                ui.weak(tex);
                clicked
            };
            egui::ScrollArea::vertical().max_height(355.0).show(ui, |ui| {
                let options: Vec<_> = named
                    .iter()
                    .filter(|item| {
                        !item.name.trim().is_empty()
                            && !item.tex.trim().is_empty()
                            && matches(&item.name, &item.aliases)
                    })
                    .take(8)
                    .collect();
                if !options.is_empty() {
                    ui.strong("Project notation");
                    for item in options {
                        if preview(ui, &item.name, &item.tex) {
                            picked = Some((item.tex.clone(), &[][..], false));
                        }
                    }
                }
                let options: Vec<_> = TEMPLATES.iter().filter(|item| matches(item.name, item.words)).take(8).collect();
                if !options.is_empty() {
                    ui.strong("Templates and symbols");
                    for item in options {
                        if preview(ui, item.name, item.tex) {
                            picked = Some((item.tex.into(), item.fields, false));
                        }
                    }
                }
                if !query.trim().is_empty() {
                    let mut records: Vec<_> = session
                        .ix
                        .records()
                        .filter_map(|record| {
                            let title = record.title();
                            matches(&title, record.id()).then_some((record.id(), title))
                        })
                        .collect();
                    records.sort_by(|a, b| a.0.cmp(b.0));
                    if !records.is_empty() {
                        ui.strong("Project records");
                        for (id, title) in records.into_iter().take(8) {
                            if ui.button(title).on_hover_text(id).clicked() {
                                picked = Some((id.into(), &[][..], true));
                            }
                            if let Some(tex) = session.ix.node(id)
                                .and_then(|node| crate::markdown::primary_formula(&node.statement))
                            {
                                if preview(ui, "Insert formula", &tex) {
                                    picked = Some((tex, &[][..], false));
                                }
                            }
                        }
                    }
                }
            });
            close = ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
        });
        if let Some((mut tex, fields, record)) = picked {
            let from = if picker.explicit.is_some() { start } else { inline.as_ref().map_or(start, |(at, _)| *at) };
            let fields = if start < end && !fields.is_empty() {
                tex = tex.replacen(fields[0], &text[start..end], 1);
                &fields[1..]
            } else {
                fields
            };
            let insert = if record { format!("[[{tex}]]") } else { formula_insert(text, from, &tex) };
            text.replace_range(from..end, &insert);
            let first = fields.first().and_then(|field| insert.find(field).map(|offset| (offset, field.len())));
            let (offset, len) = first.unwrap_or((insert.len(), 0));
            select(&mut out, ui, text, from + offset, len);
            picker.fields = fields.iter().skip(1).copied().collect();
            close = true;
        }
        if close {
            picker.explicit = None;
            picker.dismissed = inline;
            picker.inline = None;
        }
    } else if tab {
        let field = picker.fields.remove(0);
        if let Some(offset) = text[end..].find(field) {
            select(&mut out, ui, text, end + offset, field.len());
        } else {
            picker.fields.clear();
        }
    }
    picker.show_diagnostics |= out.response.has_focus() || out.response.changed();
    if picker.show_diagnostics {
        let stamp = mathres_core::fsx::hash(text.as_bytes());
        let diagnostic_key = key.with("diagnostics");
        let cached = ui.data(|data| data.get_temp::<(String, Vec<(String, String)>)>(diagnostic_key));
        let (stamp, diagnostics) = cached
            .filter(|(saved, _)| saved == &stamp)
            .unwrap_or_else(|| (stamp, crate::editor::broken_formulas(text)));
        for (formula, error) in diagnostics.iter().take(4) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(crate::theme::color(mathres_core::Tone::Red), error);
                if let Some(at) = text.find(formula) {
                    if ui.small_button("Select formula").clicked() {
                        select(&mut out, ui, text, at, formula.len());
                    }
                    if let Some(fixed) = closing_brace(formula) {
                        if ui.small_button("Add closing brace").clicked() {
                            text.replace_range(at..at + formula.len(), &fixed);
                            select(&mut out, ui, text, at, fixed.len());
                        }
                    }
                }
            });
        }
        ui.data_mut(|data| data.insert_temp(diagnostic_key, (stamp, diagnostics)));
    }
    ui.data_mut(|data| data.insert_temp(key, picker));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_lean_notation_produces_renderable_tex() {
        let tex = lean_tex("∀ x : ℝ, x ≥ 0 → x ∈ S");
        assert_eq!(tex, r"\forall  x : \mathbb{R}, x \ge  0 \to  x \in  S");
        crate::mathview::check_tex(&tex).unwrap();
        assert_eq!(lean_tex("foo_bar"), r"foo\_bar");
    }

    #[test]
    fn brace_repair_checks_the_result_and_leaves_an_empty_operand_alone() {
        assert_eq!(closing_brace(r"\sqrt{x").as_deref(), Some(r"\sqrt{x}"));
        assert_eq!(closing_brace(r"\frac{1}{"), None);
        assert_eq!(closing_brace(r"\nosuch{x"), None);
    }
}
