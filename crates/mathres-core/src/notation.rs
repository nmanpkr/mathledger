use crate::Manifest;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Notation {
    pub name: String,
    pub tex: String,
    pub aliases: String,
    pub record: String,
}

const FIELD: &str = "x_notation";

pub fn entries(manifest: &Manifest) -> Vec<Notation> {
    manifest.extra.get(FIELD).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default()
}

pub fn lookup(manifest: &Manifest, query: &str) -> Vec<Notation> {
    let plain = query.to_lowercase();
    let plain = plain.trim();
    let punct = |ch: char| !ch.is_alphanumeric() && ch != '_';
    let contains = |text: &str, term: &str| {
        !term.is_empty()
            && text.match_indices(term).any(|(at, _)| {
                let end = at + term.len();
                text[..at].chars().next_back().is_none_or(punct) && text[end..].chars().next().is_none_or(punct)
            })
    };
    let mut found: Vec<_> = entries(manifest)
        .into_iter()
        .filter_map(|item| {
            if item.name.trim().is_empty() || item.tex.trim().is_empty() {
                return None;
            }
            let tex = item.tex.trim();
            let exact_tex = query.trim().trim_matches('$').trim() == tex;
            let name = item.name.to_lowercase();
            let aliases = item.aliases.to_lowercase();
            let exact_name = name.trim() == plain || aliases.split(',').any(|alias| alias.trim() == plain);
            let score = if exact_tex || exact_name {
                3
            } else if contains(query, tex)
                || contains(plain, name.trim())
                || aliases.split(',').any(|alias| contains(plain, alias.trim()))
            {
                2
            } else if plain.is_empty()
                || plain.split_whitespace().all(|word| name.contains(word) || aliases.contains(word))
            {
                1
            } else {
                return None;
            };
            Some((score, item))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.into_iter().map(|(_, item)| item).collect()
}

pub fn set(manifest: &mut Manifest, items: &[Notation]) {
    if items.is_empty() {
        manifest.extra.remove(FIELD);
    } else {
        manifest.extra.insert(FIELD.into(), serde_json::json!(items));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_can_find_its_symbols_without_matching_command_prefixes() {
        let root = tempfile::tempdir().unwrap();
        let (project, _) = crate::Project::init(root.path(), "P", "").unwrap();
        let mut manifest = project.manifest;
        set(
            &mut manifest,
            &[Notation {
                name: "Expansion factor".into(),
                tex: r"\alpha".into(),
                aliases: "multiplier, expansion constant".into(),
                record: "def-factor".into(),
            }],
        );
        assert_eq!(lookup(&manifest, r"$h=\alpha^2$")[0].record, "def-factor");
        assert_eq!(lookup(&manifest, "the expansion constant")[0].tex, r"\alpha");
        assert!(lookup(&manifest, r"\alphabets").is_empty());
    }
}
