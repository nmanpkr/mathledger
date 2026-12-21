use crate::markdown::{self, Block, Inline};
use mathres_core::bundle::MANUSCRIPT_OUTLINE as OUTLINE;
use mathres_core::{fsx, literature, Error, Expect, Index, NodeType, Project, Record, Reference, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub title: String,
    pub author: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Section { title: String, body: String },
    Record { id: String, proof: bool },
    Figure { file: String, caption: String },
}

impl Outline {
    pub fn load(project: &Project) -> Result<(Self, Expect)> {
        let path = fsx::resolve(&project.root, OUTLINE)?;
        match fsx::read_text(&path, fsx::MAX_RECORD_BYTES) {
            Ok(text) => {
                let outline = serde_json::from_str(&text).map_err(|error| Error::Invalid(error.to_string()))?;
                Ok((outline, Expect::Hash(fsx::hash(text.as_bytes()))))
            }
            Err(Error::Io(_, error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok((Self { title: project.manifest.title.clone(), ..Default::default() }, Expect::New))
            }
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, project: &Project, expect: &Expect) -> Result<Expect> {
        let text = serde_json::to_string_pretty(self).map_err(|error| Error::Invalid(error.to_string()))?;
        project.save_text(OUTLINE, &(text + "\n"), expect).map(Expect::Hash)
    }

    pub fn export(&self, project: &Project, index: &Index, target: &Path) -> Result<()> {
        if self.title.trim().is_empty() || self.items.is_empty() {
            return Err(Error::Invalid("Enter a manuscript title and add at least one outline item.".into()));
        }
        let parent = target.parent().ok_or_else(|| Error::Invalid("Choose a folder destination.".into()))?;
        let err = |path: &Path, error: std::io::Error| Error::Io(path.to_path_buf(), error);
        if target.exists() {
            return Err(Error::Invalid("Choose a new folder for the manuscript export.".into()));
        }
        let staging = tempfile::Builder::new()
            .prefix(".mathledger-paper-")
            .tempdir_in(parent)
            .map_err(|error| err(parent, error))?;
        let root = staging.path();
        let included: BTreeSet<_> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Record { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let mut exported = BTreeSet::new();
        let mut bibliography = BTreeMap::new();
        let mut body = String::new();
        for (position, item) in self.items.iter().enumerate() {
            match item {
                Item::Section { title, body: text } => {
                    writeln!(body, "\\section{{{}}}", escape(title)).unwrap();
                    render(text, &format!("section-{position}"), index, &included, &mut bibliography, &mut body);
                }
                Item::Record { id, proof } => {
                    let node =
                        index.node(id).ok_or_else(|| Error::Invalid(format!("Missing mathematical record {id}.")))?;
                    if !exported.insert(id) {
                        return Err(Error::Invalid(format!("Record {id} is listed twice.")));
                    }
                    let env = match node.kind {
                        NodeType::Definition => "definition",
                        NodeType::Lemma => "lemma",
                        NodeType::Corollary => "corollary",
                        NodeType::Theorem => "theorem",
                        NodeType::Conjecture => "conjecture",
                        _ => "proposition",
                    };
                    writeln!(body, "\\begin{{{env}}}[{{{}}}]\\label{{record:{id}}}", escape(&node.title)).unwrap();
                    for (label, items) in [("Hypotheses", &node.hypotheses), ("Conclusions", &node.conclusions)] {
                        if !items.is_empty() {
                            writeln!(body, "\\textbf{{{label}}}\\begin{{itemize}}").unwrap();
                            for text in items {
                                body.push_str("\\item ");
                                render(text, id, index, &included, &mut bibliography, &mut body);
                            }
                            body.push_str("\\end{itemize}\n");
                        }
                        if label == "Hypotheses" {
                            render(&node.statement, id, index, &included, &mut bibliography, &mut body);
                        }
                    }
                    for reference in &node.references {
                        if let Some(key) = citation(index, reference, &mut bibliography) {
                            writeln!(body, "\\cite{{{key}}}").unwrap();
                        }
                    }
                    writeln!(body, "\\end{{{env}}}\n").unwrap();
                    if *proof {
                        if let Some(text) = index.proof_text(project, node) {
                            body.push_str("\\begin{proof}\n");
                            // A stored proof can already supply its own outer proof environment.
                            blocks(
                                &markdown::parse_for_export(&text),
                                id,
                                index,
                                &included,
                                &mut bibliography,
                                &mut body,
                                true,
                            );
                            body.push_str("\\end{proof}\n");
                        }
                    }
                }
                Item::Figure { file, caption } => {
                    let source = fsx::resolve(&project.root, file)?;
                    let extension =
                        source.extension().and_then(|extension| extension.to_str()).unwrap_or("").to_ascii_lowercase();
                    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "pdf") {
                        return Err(Error::Invalid(format!("Figure {file} must be PNG, JPEG, or PDF.")));
                    }
                    let name = format!("figure-{}.{}", position + 1, extension);
                    let dir = root.join("figures");
                    std::fs::create_dir_all(&dir).map_err(|error| err(&dir, error))?;
                    std::fs::copy(&source, dir.join(&name)).map_err(|error| err(&source, error))?;
                    writeln!(body, "\\begin{{figure}}[htbp]\n\\centering\n\\includegraphics[width=0.9\\linewidth]{{figures/{name}}}\n\\caption{{{}}}\n\\label{{figure:{}}}\n\\end{{figure}}\n", escape(caption), position + 1).unwrap();
                }
            }
        }
        let mut keys = BTreeSet::new();
        for key in bibliography.values().map(|(_, key)| key) {
            if !keys.insert(key) {
                return Err(Error::Invalid(format!("Duplicate BibTeX key {key}.")));
            }
        }
        let mut tex =
            String::from("\\documentclass{article}\n\\usepackage{amsmath,amssymb,amsthm,graphicx,hyperref}\n");
        for env in markdown::ENVS.iter().filter(|env| **env != "proof") {
            let mut label = env.to_string();
            label[..1].make_ascii_uppercase();
            writeln!(tex, "\\newtheorem{{{env}}}{{{label}}}\n\\newtheorem*{{{env}*}}{{{label}}}").unwrap();
        }
        writeln!(
            tex,
            "\\title{{{}}}\n\\author{{{}}}\n\\begin{{document}}\n\\maketitle",
            escape(&self.title),
            escape(&self.author)
        )
        .unwrap();
        tex.push_str(&body);
        if !bibliography.is_empty() {
            tex.push_str("\\bibliographystyle{plain}\n\\bibliography{references}\n");
            let path = root.join("references.bib");
            std::fs::write(&path, literature::bibliography(bibliography.values().map(|(record, _)| *record)))
                .map_err(|error| err(&path, error))?;
        }
        tex.push_str("\\end{document}\n");
        let path = root.join("manuscript.tex");
        std::fs::write(&path, tex).map_err(|error| err(&path, error))?;
        if target.exists() {
            return Err(Error::Conflict(target.display().to_string()));
        }
        std::fs::rename(root, target).map_err(|error| err(target, error))
    }
}

fn escape(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\\' => r"\textbackslash{}".into(),
            '~' => r"\textasciitilde{}".into(),
            '^' => r"\textasciicircum{}".into(),
            '{' | '}' | '&' | '%' | '$' | '#' | '_' => format!("\\{ch}"),
            '\r' | '\n' => " ".into(),
            ch => ch.to_string(),
        })
        .collect()
}

type Bibliography<'a> = BTreeMap<String, (&'a Reference, String)>;

fn citation<'a>(index: &'a Index, id: &str, bib: &mut Bibliography<'a>) -> Option<String> {
    // Keep the key supplied by a local BibTeX entry.
    let Record::Reference(reference) = index.get(id)?.as_ref() else { return None };
    let entry = literature::bibtex(reference);
    let at = entry.find(['{', '('])?;
    let key = entry[at + 1..].split_once(',')?.0.trim();
    if key.is_empty() || !key.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | ':' | '/'))
    {
        return None;
    }
    bib.insert(id.into(), (reference, key.into()));
    Some(key.into())
}

fn latex_refs(text: &str, scope: &str, literal: bool) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((at, command)) = ["\\label{", "\\eqref{", "\\ref{"]
        .into_iter()
        .filter_map(|command| rest.find(command).map(|at| (at, command)))
        .min_by_key(|(at, _)| *at)
    {
        let after = &rest[at + command.len()..];
        let Some(end) = after.find('}') else { break };
        let label = &after[..end];
        let valid = !label.is_empty()
            && label.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | ':'));
        let prefix = &rest[..at];
        if literal {
            result.push_str(prefix);
        } else {
            result.push_str(&escape(prefix));
        }
        if valid {
            result.push_str(command);
            if !label.starts_with("record:") && !label.starts_with("figure:") {
                result.push_str(scope);
                result.push(':');
            }
            result.push_str(label);
            result.push('}');
        } else if literal {
            result.push_str(&rest[at..at + command.len() + end + 1]);
        } else {
            result.push_str(&escape(&rest[at..at + command.len() + end + 1]));
        }
        rest = &after[end + 1..];
    }
    if literal {
        result.push_str(rest);
    } else {
        result.push_str(&escape(rest));
    }
    result
}

fn render<'a>(
    text: &str,
    scope: &str,
    index: &'a Index,
    included: &BTreeSet<&str>,
    bib: &mut Bibliography<'a>,
    out: &mut String,
) {
    blocks(&markdown::parse_for_export(text), scope, index, included, bib, out, false);
}

fn inlines<'a>(
    items: &[Inline],
    scope: &str,
    index: &'a Index,
    included: &BTreeSet<&str>,
    bib: &mut Bibliography<'a>,
    out: &mut String,
) {
    for item in items {
        match item {
            Inline::Text(text, style) => {
                if style.bold {
                    out.push_str("\\textbf{");
                }
                if style.italic {
                    out.push_str("\\emph{");
                }
                if style.code {
                    out.push_str("\\texttt{");
                }
                out.push_str(&if style.code { escape(text) } else { latex_refs(text, scope, false) });
                for active in [style.code, style.italic, style.bold] {
                    if active {
                        out.push('}');
                    }
                }
            }
            Inline::Math(tex) => write!(out, "\\({}\\)", latex_refs(tex, scope, true)).unwrap(),
            Inline::Break => out.push_str("\\newline{}\n"),
            Inline::Link { text, target, wiki } => {
                if *wiki && included.contains(target.as_str()) {
                    write!(out, "\\hyperref[record:{target}]{{{}}}", escape(text)).unwrap();
                } else if let Some(id) = target
                    .strip_prefix("mathledger-ref:")
                    .and_then(|link| link.split_once('#').map(|(id, _)| id))
                    .or_else(|| wiki.then_some(target.as_str()))
                {
                    if let Some(key) = citation(index, id, bib) {
                        write!(out, "\\cite{{{key}}}").unwrap();
                    } else {
                        let label = index.get(id).map_or_else(|| text.clone(), |record| record.title());
                        out.push_str(&escape(&label));
                    }
                } else if (target.starts_with("https://") || target.starts_with("http://"))
                    && !target.contains(['\\', '{', '}', '%', '#', '\n', '\r'])
                {
                    write!(out, "\\href{{{target}}}{{{}}}", escape(text)).unwrap();
                } else {
                    out.push_str(&escape(text));
                }
            }
        }
    }
}

fn blocks<'a>(
    items: &[Block],
    scope: &str,
    index: &'a Index,
    included: &BTreeSet<&str>,
    bib: &mut Bibliography<'a>,
    out: &mut String,
    wrapped_proof: bool,
) {
    for item in items {
        match item {
            Block::Para(items) => {
                inlines(items, scope, index, included, bib, out);
                out.push_str("\n\n");
            }
            Block::Heading(level, items) => {
                out.push_str(match level {
                    1 => "\\section{",
                    2 => "\\subsection{",
                    3 => "\\subsubsection{",
                    _ => "\\paragraph{",
                });
                inlines(items, scope, index, included, bib, out);
                out.push_str("}\n");
            }
            Block::Code(code) => {
                // A literal end marker in source code must not terminate the enclosing verbatim block.
                if code.contains("\\end{verbatim}") {
                    writeln!(out, "\\texttt{{{}}}\n", escape(code)).unwrap();
                } else {
                    writeln!(out, "\\begin{{verbatim}}\n{code}\n\\end{{verbatim}}\n").unwrap();
                }
            }
            Block::Quote(inner) => {
                out.push_str("\\begin{quote}\n");
                blocks(inner, scope, index, included, bib, out, wrapped_proof);
                out.push_str("\\end{quote}\n");
            }
            Block::List(start, rows) => {
                let env = if start.is_some() { "enumerate" } else { "itemize" };
                writeln!(out, "\\begin{{{env}}}").unwrap();
                if let Some(first) = start.filter(|start| *start > 1) {
                    writeln!(out, "\\setcounter{{enumi}}{{{}}}", first - 1).unwrap();
                }
                for row in rows {
                    out.push_str("\\item ");
                    blocks(row, scope, index, included, bib, out, wrapped_proof);
                }
                writeln!(out, "\\end{{{env}}}").unwrap();
            }
            Block::Math { tex, number } => {
                let env = if number.is_some() { "equation" } else { "equation*" };
                writeln!(out, "\\begin{{{env}}}\n{}\n\\end{{{env}}}", latex_refs(tex, scope, true)).unwrap();
            }
            Block::Table(rows) => {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                if columns == 0 {
                    continue;
                }
                writeln!(out, "\\begin{{tabular}}{{{}}}", "l".repeat(columns)).unwrap();
                for row in rows {
                    for col in 0..columns {
                        if col != 0 {
                            out.push_str(" & ");
                        }
                        if let Some(cell) = row.get(col) {
                            inlines(cell, scope, index, included, bib, out);
                        }
                    }
                    out.push_str(" \\\\\n");
                }
                out.push_str("\\end{tabular}\n");
            }
            Block::Rule => out.push_str("\\par\\noindent\\rule{\\linewidth}{0.4pt}\\par\n"),
            Block::Env { kind, title, number, body } => {
                let nested_proof = kind == "proof" && wrapped_proof;
                let env = if kind != "proof" && number.is_none() { format!("{kind}*") } else { kind.clone() };
                if !nested_proof {
                    write!(out, "\\begin{{{env}}}").unwrap();
                    if !title.is_empty() {
                        write!(out, "[{{{}}}]", escape(title)).unwrap();
                    }
                    out.push('\n');
                }
                blocks(body, scope, index, included, bib, out, wrapped_proof || kind == "proof");
                if !nested_proof {
                    writeln!(out, "\\end{{{env}}}").unwrap();
                }
            }
        }
    }
}
