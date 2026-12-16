//! Slug generation: derived from the title, unique, changing with the title.

/// Builds the base slug for a title: lowercased, non-alphanumeric runs become
/// single hyphens, trimmed of leading/trailing hyphens.
pub fn base_slug(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    let mut pending_hyphen = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            if pending_hyphen && !slug.is_empty() {
                slug.push('-');
            }
            pending_hyphen = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            pending_hyphen = true;
        }
    }
    if slug.is_empty() {
        slug.push_str("article");
    }
    slug
}

/// Derives a unique slug: the base slug alone when unused, otherwise with an
/// incrementing numeric suffix (`title`, `title-2`, `title-3`, ...).
pub fn unique_slug(base: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(base) {
        return base.to_string();
    }
    let mut candidate = format!("{base}-2");
    while exists(&candidate) {
        let suffix = candidate
            .rsplit_once('-')
            .and_then(|(_, n)| n.parse::<u64>().ok());
        candidate = match suffix {
            Some(n) => format!("{base}-{}", n + 1),
            None => format!("{base}-2"),
        };
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn base_slug_lowercases_and_hyphenates() {
        assert_eq!(base_slug("Hello, World!"), "hello-world");
        assert_eq!(base_slug("  Multiple   spaces  "), "multiple-spaces");
        assert_eq!(base_slug("Rust 1.0 is out"), "rust-1-0-is-out");
        // Non-ASCII characters are stripped entirely.
        assert_eq!(base_slug("Ünïcödé Títle"), "n-c-d-t-tle");
    }

    #[test]
    fn base_slug_of_pure_punctuation_is_fallback() {
        assert_eq!(base_slug("!!!"), "article");
    }

    #[test]
    fn unique_slug_appends_numeric_suffix() {
        let taken: HashSet<String> = ["hello-world", "hello-world-2", "hello-world-3"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            unique_slug("hello-world", |s| taken.contains(s)),
            "hello-world-4"
        );
        assert_eq!(
            unique_slug("fresh-title", |s| taken.contains(s)),
            "fresh-title"
        );
    }
}
