//! Stable identifiers: filename-safe, globally unique within a project.

/// Ids double as default file names, so they must be portable path components.
pub fn check(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("identifier is empty".into());
    }
    if id.len() > 120 {
        let head: String = id.chars().take(20).collect();
        return Err(format!("identifier `{head}…` is longer than 120 characters"));
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(format!("identifier `{id}` may only contain ASCII letters, digits, `-`, `_` and `.`"));
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return Err(format!("identifier `{id}` has misplaced dots"));
    }
    let stem = id.split('.').next().unwrap_or("").to_ascii_lowercase();
    let numbered =
        |p: &str| stem.strip_prefix(p).is_some_and(|r| r.len() == 1 && r.as_bytes()[0].is_ascii_digit());
    if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt") {
        return Err(format!("identifier `{id}` is a reserved file name on Windows"));
    }
    Ok(())
}

pub fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 48 {
            break;
        }
    }
    s.trim_matches('-').to_string()
}

/// `<prefix>-<slug>`, with a short random suffix if the name is taken or has no usable letters.
pub fn generate(prefix: &str, title: &str, taken: impl Fn(&str) -> bool) -> String {
    let s = slug(title);
    let base = if s.is_empty() {
        format!("{prefix}-{}", short())
    } else if s.starts_with(&format!("{prefix}-")) {
        s
    } else {
        format!("{prefix}-{s}")
    };
    if !taken(&base) {
        return base;
    }
    loop {
        let c = format!("{base}-{}", short());
        if !taken(&c) {
            return c;
        }
    }
}

pub fn short() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..6].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unsafe_ids() {
        for bad in ["", "../x", "a/b", "a\\b", ".hidden", "a..b", "CON", "nul.json", "com1", "é", "a b", "x."] {
            assert!(check(bad).is_err(), "{bad}");
        }
        for ok in ["lem-a", "L1.2", "console", "com10x", "thm_main"] {
            assert!(check(ok).is_ok(), "{ok}");
        }
    }
    #[test]
    fn generated_ids_are_unique_and_valid() {
        assert_eq!(generate("lem", "Poincaré bound!", |_| false), "lem-poincar-bound");
        let g = generate("lem", "a", |s| s == "lem-a");
        assert!(g.starts_with("lem-a-") && check(&g).is_ok());
        assert!(check(&generate("lem", "∀∃", |_| false)).is_ok());
    }
}
