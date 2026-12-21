//! Parsing of mathematical Markdown into a small block tree, independent of rendering.
//!
//! On top of CommonMark it understands `$..$`, `$$..$$`, `\(..\)`, `\[..\]`, theorem-like
//! environments (`\begin{lemma}[Title] .. \end{lemma}`), numbered equations (`\label` / `\eqref`)
//! and record links (`[[id]]`, `[[id|text]]`).

use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String, Style),
    Math(String),
    /// Target is a record id (`wiki`) or a URL / path.
    Link { text: String, target: String, wiki: bool },
    Break,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Code(String),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Math { tex: String, number: Option<usize> },
    Table(Vec<Vec<Vec<Inline>>>),
    Rule,
    Env { kind: String, title: String, number: Option<usize>, body: Vec<Block> },
}

pub const ENVS: &[&str] = &[
    "theorem", "lemma", "proposition", "corollary", "definition", "conjecture", "claim", "example", "remark", "proof",
];

#[derive(Default)]
struct Numbers {
    equations: usize,
    theorems: usize,
    labels: HashMap<String, usize>,
    preserve_references: bool,
}

pub fn parse(src: &str) -> Vec<Block> {
    parse_mode(src, false)
}

/// Prefer the statement's first display equation over inline symbols in the surrounding prose.
pub fn primary_formula(src: &str) -> Option<String> {
    fn find(blocks: &[Block], display: bool) -> Option<&str> {
        fn inline(items: &[Inline]) -> Option<&str> {
            items.iter().find_map(|item| match item {
                Inline::Math(tex) if !tex.trim().is_empty() => Some(tex.as_str()),
                _ => None,
            })
        }
        blocks.iter().find_map(|block| match block {
            Block::Math { tex, .. } if display && !tex.trim().is_empty() => Some(tex.as_str()),
            Block::Para(items) | Block::Heading(_, items) if !display => inline(items),
            Block::Table(rows) if !display => rows.iter().flatten().find_map(|cell| inline(cell)),
            Block::Quote(body) | Block::Env { body, .. } => find(body, display),
            Block::List(_, items) => items.iter().find_map(|body| find(body, display)),
            _ => None,
        })
    }
    let blocks = parse(src);
    find(&blocks, true).or_else(|| find(&blocks, false)).map(str::to_owned)
}

pub fn parse_for_export(src: &str) -> Vec<Block> {
    parse_mode(src, true)
}

fn parse_mode(src: &str, preserve_references: bool) -> Vec<Block> {
    let src = normalize(src);
    let mut n = Numbers { preserve_references, ..Default::default() };
    // Labels first, so references may point forward.
    let mut count = 0;
    let mut rest = src.as_str();
    while let Some(i) = rest.find("\\label{") {
        rest = &rest[i + 7..];
        if let Some(j) = rest.find('}') {
            count += 1;
            n.labels.entry(rest[..j].into()).or_insert(count);
        }
    }
    blocks(&src, &mut n)
}

/// Rewrite LaTeX delimiters to dollar signs, leaving code untouched.
fn normalize(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut fence = false;
    for line in src.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fence = !fence;
        }
        if fence || line.contains('`') {
            out.push_str(line);
        } else {
            out.push_str(&line.replace("\\[", "$$").replace("\\]", "$$").replace("\\(", "$").replace("\\)", "$"));
        }
    }
    out
}

/// Split off theorem-like environments, then hand plain stretches to the Markdown parser.
fn blocks(src: &str, n: &mut Numbers) -> Vec<Block> {
    let mut out = vec![];
    let mut plain = String::new();
    let mut lines = src.lines().peekable();
    let mut fence = false;
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.starts_with("```") {
            fence = !fence;
        }
        let Some((kind, title, after)) = (!fence).then(|| begin(t)).flatten() else {
            plain.push_str(line);
            plain.push('\n');
            continue;
        };
        markdown(&std::mem::take(&mut plain), n, &mut out);
        let end = format!("\\end{{{kind}}}");
        let start = format!("\\begin{{{kind}}}");
        let mut body = String::new();
        let mut depth = 1;
        let mut cur = Some(after);
        while let Some(l) = cur {
            if l.trim_start().starts_with(&start) {
                depth += 1;
            }
            if let Some(i) = l.find(&end) {
                depth -= 1;
                if depth == 0 {
                    body.push_str(&l[..i]);
                    plain = l[i + end.len()..].to_string() + "\n";
                    break;
                }
            }
            body.push_str(&l);
            body.push('\n');
            cur = lines.next().map(String::from);
        }
        let base = kind.trim_end_matches('*');
        let number = (base == kind && !matches!(base, "proof" | "remark")).then(|| {
            n.theorems += 1;
            n.theorems
        });
        let inner = blocks(&body, n);
        out.push(Block::Env { kind: base.into(), title, number, body: inner });
    }
    markdown(&plain, n, &mut out);
    out
}

fn begin(t: &str) -> Option<(String, String, String)> {
    let r = t.strip_prefix("\\begin{")?;
    let i = r.find('}')?;
    let kind = &r[..i];
    ENVS.contains(&kind.trim_end_matches('*')).then_some(())?;
    let mut after = r[i + 1..].trim_start();
    let mut title = String::new();
    if let Some(x) = after.strip_prefix('[') {
        if let Some(j) = x.find(']') {
            title = x[..j].to_string();
            after = &x[j + 1..];
        }
    }
    Some((kind.into(), title, after.trim_start().into()))
}

/// Remove `\label{..}`; a labelled equation gets a number.
fn equation(tex: &str, n: &mut Numbers) -> Block {
    if n.preserve_references {
        return Block::Math { tex: tex.trim().into(), number: tex.contains("\\label{").then_some(0) };
    }
    let mut tex = tex.trim().to_string();
    let mut number = None;
    while let Some(i) = tex.find("\\label{") {
        let Some(j) = tex[i..].find('}') else { break };
        n.equations += 1;
        number = n.labels.get(&tex[i + 7..i + j]).copied().or(Some(n.equations));
        tex.replace_range(i..=i + j, "");
    }
    Block::Math { tex: tex.trim().into(), number }
}

enum Frame {
    Blocks(Vec<Block>, Ctx),
    List(Option<u64>, Vec<Vec<Block>>),
    Table(Vec<Vec<Vec<Inline>>>),
}
#[derive(PartialEq)]
enum Ctx {
    Root,
    Quote,
    Item,
}

fn markdown(src: &str, n: &mut Numbers, out: &mut Vec<Block>) {
    if src.trim().is_empty() {
        return;
    }
    let opts = Options::ENABLE_MATH | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_WIKILINKS;
    let mut stack = vec![Frame::Blocks(vec![], Ctx::Root)];
    let mut inl: Vec<Inline> = vec![];
    let mut style = Style::default();
    let mut link: Option<(String, bool, String)> = None;
    let mut code: Option<String> = None;

    fn push(stack: &mut [Frame], b: Block) {
        if let Some(Frame::Blocks(v, _)) = stack.iter_mut().rev().find(|f| matches!(f, Frame::Blocks(..))) {
            v.push(b);
        }
    }
    // Emit collected text as a paragraph, dropping empty ones around display math.
    fn flush(stack: &mut [Frame], inl: &mut Vec<Inline>) {
        while matches!(inl.last(), Some(Inline::Break)) {
            inl.pop();
        }
        let v = std::mem::take(inl);
        let blank = v.iter().all(|i| matches!(i, Inline::Break) || matches!(i, Inline::Text(t, _) if t.trim().is_empty()));
        if !blank {
            push(stack, Block::Para(v));
        }
    }

    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(t) => match t {
                Tag::Strong => style.bold = true,
                Tag::Emphasis => style.italic = true,
                Tag::Link { link_type, dest_url, .. } => {
                    link = Some((dest_url.to_string(), matches!(link_type, LinkType::WikiLink { .. }), String::new()))
                }
                Tag::Image { dest_url, .. } => link = Some((dest_url.to_string(), false, String::new())),
                Tag::CodeBlock(_) => {
                    flush(&mut stack, &mut inl);
                    code = Some(String::new());
                }
                Tag::BlockQuote(_) => stack.push(Frame::Blocks(vec![], Ctx::Quote)),
                Tag::List(s) => {
                    flush(&mut stack, &mut inl);
                    stack.push(Frame::List(s, vec![]));
                }
                Tag::Item => stack.push(Frame::Blocks(vec![], Ctx::Item)),
                Tag::Table(_) => stack.push(Frame::Table(vec![])),
                Tag::TableHead | Tag::TableRow => {
                    if let Some(Frame::Table(r)) = stack.last_mut() {
                        r.push(vec![]);
                    }
                }
                _ => {}
            },
            Event::End(t) => match t {
                TagEnd::Strong => style.bold = false,
                TagEnd::Emphasis => style.italic = false,
                TagEnd::Link | TagEnd::Image => {
                    if let Some((target, wiki, text)) = link.take() {
                        let text = if text.is_empty() { target.clone() } else { text };
                        inl.push(Inline::Link { text, target, wiki });
                    }
                }
                TagEnd::Paragraph => flush(&mut stack, &mut inl),
                TagEnd::Heading(l) => {
                    let l = match l {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    };
                    push(&mut stack, Block::Heading(l, std::mem::take(&mut inl)));
                }
                TagEnd::CodeBlock => push(&mut stack, Block::Code(code.take().unwrap_or_default())),
                TagEnd::BlockQuote(_) | TagEnd::Item => {
                    flush(&mut stack, &mut inl);
                    if let Some(Frame::Blocks(v, c)) = stack.pop() {
                        match stack.last_mut() {
                            Some(Frame::List(_, items)) if c == Ctx::Item => items.push(v),
                            _ => push(&mut stack, Block::Quote(v)),
                        }
                    }
                }
                TagEnd::List(_) => {
                    if let Some(Frame::List(s, items)) = stack.pop() {
                        push(&mut stack, Block::List(s, items));
                    }
                }
                TagEnd::TableCell => {
                    if let Some(Frame::Table(r)) = stack.last_mut() {
                        if let Some(r) = r.last_mut() {
                            r.push(std::mem::take(&mut inl));
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(Frame::Table(r)) = stack.pop() {
                        push(&mut stack, Block::Table(r));
                    }
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some(c) = &mut code {
                    c.push_str(&t);
                } else if let Some((_, _, l)) = &mut link {
                    l.push_str(&t);
                } else {
                    text_with_refs(&t, &style, n, &mut inl);
                }
            }
            Event::Code(t) => match &mut link {
                Some((_, _, l)) => l.push_str(&t),
                None => inl.push(Inline::Text(t.to_string(), Style { code: true, ..style.clone() })),
            },
            Event::InlineMath(t) => match &mut link {
                Some((_, _, l)) => l.push_str(&t),
                None => inl.push(Inline::Math(t.to_string())),
            },
            Event::DisplayMath(t) => {
                // `\tag`/blank handling is left to the math renderer; text before stays a paragraph.
                if matches!(stack.last(), Some(Frame::Table(_))) {
                    inl.push(Inline::Math(t.to_string()));
                } else {
                    flush(&mut stack, &mut inl);
                    let b = equation(&t, n);
                    push(&mut stack, b);
                }
            }
            Event::SoftBreak => inl.push(Inline::Text(" ".into(), style.clone())),
            Event::HardBreak => inl.push(Inline::Break),
            Event::Rule => push(&mut stack, Block::Rule),
            Event::TaskListMarker(x) => inl.push(Inline::Text(if x { "☑ " } else { "☐ " }.into(), style.clone())),
            // HTML is shown as source, never interpreted.
            Event::Html(t) | Event::InlineHtml(t) => inl.push(Inline::Text(t.to_string(), Style { code: true, ..Default::default() })),
            Event::FootnoteReference(t) => inl.push(Inline::Text(format!("[{t}]"), style.clone())),
        }
    }
    flush(&mut stack, &mut inl);
    if let Some(Frame::Blocks(v, _)) = stack.into_iter().next() {
        out.extend(v);
    }
}

fn text_with_refs(t: &str, style: &Style, n: &Numbers, out: &mut Vec<Inline>) {
    let mut s = t.to_string();
    for key in ["\\eqref{", "\\ref{"].into_iter().filter(|_| !n.preserve_references) {
        while let Some(i) = s.find(key) {
            let Some(j) = s[i..].find('}') else { break };
            let label = s[i + key.len()..i + j].to_string();
            let r = n.labels.get(&label).map(|k| format!("({k})")).unwrap_or_else(|| format!("(?{label})"));
            s.replace_range(i..=i + j, &r);
        }
    }
    match out.last_mut() {
        Some(Inline::Text(p, st)) if st == style => p.push_str(&s),
        _ => out.push(Inline::Text(s, style.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_math_splits_paragraphs_and_is_numbered() {
        let b = parse("By \\eqref{eq:b} and $x$:\n$$a=b \\label{eq:a}$$\nthen\n\n\\[c \\label{eq:b}\\]\n\nend");
        assert!(matches!(&b[0], Block::Para(v) if matches!(&v[0], Inline::Text(t, _) if t == "By (2) and ") && v[1] == Inline::Math("x".into())));
        assert_eq!(b[1], Block::Math { tex: "a=b".into(), number: Some(1) });
        assert!(matches!(&b[2], Block::Para(_)));
        assert_eq!(b[3], Block::Math { tex: "c".into(), number: Some(2) });
    }
    #[test]
    fn environments_nest_and_number() {
        let b = parse("intro\n\n\\begin{theorem}[Main]\nLet $x$.\n\n- a\n- b\n\\end{theorem}\n\\begin{proof}\nUse [[lem-a|the lemma]].\n\\end{proof}\nafter");
        let Block::Env { kind, title, number, body } = &b[1] else { panic!("{b:?}") };
        assert_eq!((kind.as_str(), title.as_str(), *number, body.len()), ("theorem", "Main", Some(1), 2));
        let Block::Env { number: None, body, .. } = &b[2] else { panic!("{b:?}") };
        let Block::Para(v) = &body[0] else { panic!() };
        assert_eq!(v[1], Inline::Link { text: "the lemma".into(), target: "lem-a".into(), wiki: true });
        assert_eq!(b.len(), 4);
    }
    #[test]
    fn code_is_left_alone_and_unclosed_input_survives() {
        assert_eq!(parse("```\n\\[x\\] $y$\n```")[0], Block::Code("\\[x\\] $y$\n".into()));
        assert!(!parse("\\begin{lemma}\nno end $x").is_empty());
        assert!(!parse("$$ unclosed").is_empty());
        parse("\\begin{lemma}[x");
        parse("\\label{");
    }
    #[test]
    fn tables_and_lists() {
        let b = parse("| a | $b$ |\n|---|---|\n| 1 | 2 |\n\n1. x\n2. y\n   - z");
        assert!(matches!(&b[0], Block::Table(r) if r.len() == 2 && r[0].len() == 2));
        let Block::List(Some(1), items) = &b[1] else { panic!("{b:?}") };
        assert!(matches!(&items[1][1], Block::List(None, _)));
    }
}
