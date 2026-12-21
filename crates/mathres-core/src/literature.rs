use crate::Reference;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotation {
    pub id: String,
    pub locator: String,
    pub note: String,
    pub url: String,
}

const FIELD: &str = "x_annotations";

pub fn annotations(reference: &Reference) -> Vec<Annotation> {
    reference.extra.get(FIELD).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default()
}

pub fn set_annotations(reference: &mut Reference, notes: &[Annotation]) {
    if notes.is_empty() {
        reference.extra.remove(FIELD);
    } else {
        reference.extra.insert(FIELD.into(), serde_json::json!(notes));
    }
}

pub fn link(reference: &str, annotation: &str) -> String {
    format!("[Literature annotation](mathledger-ref:{reference}#{annotation})")
}

fn tex(value: &str) -> String {
    let mut escaped = String::new();
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str(r"\textbackslash{}"),
            '~' => escaped.push_str(r"\textasciitilde{}"),
            '^' => escaped.push_str(r"\textasciicircum{}"),
            '{' | '}' | '&' | '%' | '$' | '#' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            '\r' | '\n' => escaped.push(' '),
            ch => escaped.push(ch),
        }
    }
    escaped
}

pub fn bibtex(reference: &Reference) -> String {
    if !reference.bibtex.trim().is_empty() {
        return reference.bibtex.trim().into();
    }
    let mut entry = format!("@misc{{{},\n", reference.id);
    let mut field = |name: &str, value: &str| {
        if !value.trim().is_empty() {
            entry.push_str(&format!("  {name} = {{{}}},\n", tex(value.trim())));
        }
    };
    field("title", &reference.title);
    field("author", &reference.authors.join(" and "));
    if let Some(year) = reference.year {
        field("year", &year.to_string());
    }
    field("howpublished", &reference.venue);
    field("doi", &reference.doi);
    field("url", &reference.url);
    if !reference.arxiv.trim().is_empty() {
        field("archivePrefix", "arXiv");
        field("eprint", &reference.arxiv);
    }
    entry.push('}');
    entry
}

pub fn bibliography<'a>(references: impl IntoIterator<Item = &'a Reference>) -> String {
    let mut references = references.into_iter().collect::<Vec<_>>();
    references.sort_by(|a, b| a.id.cmp(&b.id));
    let entries = references.into_iter().map(bibtex).collect::<Vec<_>>();
    if entries.is_empty() {
        String::new()
    } else {
        entries.join("\n\n") + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bibliography_preserves_supplied_entries_and_escapes_generated_titles() {
        let generated = Reference {
            id: "ref-abc".into(),
            title: "Sets {A} & {B}".into(),
            year: Some(2020),
            authors: vec!["Ada Lovelace".into(), "Emmy Noether".into()],
            ..Default::default()
        };
        let supplied =
            Reference { id: "ref-z".into(), bibtex: "@book{custom,title={Original}}".into(), ..Default::default() };
        let output = bibliography([&supplied, &generated]);
        assert!(output.starts_with("@misc{ref-abc,"));
        assert!(output.contains(r"title = {Sets \{A\} \& \{B\}}"));
        assert!(output.contains("Ada Lovelace and Emmy Noether"));
        assert!(output.ends_with("@book{custom,title={Original}}\n"));
    }
}
