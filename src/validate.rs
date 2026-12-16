//! Per-field validation with the explicit limits of the specification.
//! Every request payload passes through these validators; limits are enforced
//! server-side and mirrored (for UX only) in the frontend.

use crate::error::{AppError, Result};

pub const USERNAME_MAX: usize = 40;
pub const EMAIL_MAX: usize = 254;
pub const PASSWORD_MIN: usize = 8;
pub const PASSWORD_MAX: usize = 128;
pub const TITLE_MAX: usize = 200;
pub const DESCRIPTION_MAX: usize = 500;
pub const BODY_MAX: usize = 100_000;
pub const TAGS_MAX: usize = 20;
pub const TAG_MAX: usize = 40;
pub const COMMENT_MAX: usize = 5_000;
pub const BIO_MAX: usize = 1_000;
pub const IMAGE_URL_MAX: usize = 2_048;
pub const PAGE_LIMIT_MAX: usize = 100;
pub const PAGE_LIMIT_DEFAULT: usize = 20;
pub const OFFSET_MAX: usize = 1_000_000;

/// Validates a username: 1-40 characters of `[A-Za-z0-9_-]`.
pub fn username(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > USERNAME_MAX {
        return Err(validation(&[("username", cant_be_blank())]));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(validation(&[(
            "username",
            "must contain only letters, digits, underscores or hyphens",
        )]));
    }
    Ok(trimmed.to_string())
}

/// Validates an email address: non-blank, sane length, exactly one `@`,
/// non-empty local and domain parts with a dotted domain.
pub fn email(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(validation(&[("email", cant_be_blank())]));
    }
    if trimmed.chars().count() > EMAIL_MAX || trimmed.chars().any(char::is_whitespace) {
        return Err(validation(&[("email", "must be a valid email address")]));
    }
    let mut parts = trimmed.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    let valid = !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && parts.next().is_none();
    if !valid {
        return Err(validation(&[("email", "must be a valid email address")]));
    }
    Ok(trimmed.to_lowercase())
}

/// Validates a password: 8-128 characters after trimming.
pub fn password(value: &str) -> Result<String> {
    let trimmed = value.trim();
    let length = trimmed.chars().count();
    if !(PASSWORD_MIN..=PASSWORD_MAX).contains(&length) {
        return Err(validation(&[(
            "password",
            format!("must be between {PASSWORD_MIN} and {PASSWORD_MAX} characters"),
        )]));
    }
    Ok(trimmed.to_string())
}

/// Validates an article title: 1-200 characters.
pub fn title(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > TITLE_MAX {
        return Err(validation(&[("title", cant_be_blank())]));
    }
    Ok(trimmed.to_string())
}

/// Validates an article description: 1-500 characters.
pub fn description(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > DESCRIPTION_MAX {
        return Err(validation(&[("description", cant_be_blank())]));
    }
    Ok(trimmed.to_string())
}

/// Validates an article body: 1-100000 characters.
pub fn body(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > BODY_MAX {
        return Err(validation(&[("body", cant_be_blank())]));
    }
    Ok(trimmed.to_string())
}

/// Validates a comment body: 1-5000 characters.
pub fn comment(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > COMMENT_MAX {
        return Err(validation(&[("comment", cant_be_blank())]));
    }
    Ok(trimmed.to_string())
}

/// Validates and normalizes a tag list: at most 20 tags of 1-40 characters,
/// lowercased and trimmed, duplicates removed, sorted alphabetically.
pub fn tags(values: &[String]) -> Result<Vec<String>> {
    if values.len() > TAGS_MAX {
        return Err(validation(&[(
            "tagList",
            format!("must contain at most {TAGS_MAX} tags"),
        )]));
    }
    let mut normalized: Vec<String> = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.chars().count() > TAG_MAX {
            return Err(validation(&[(
                "tagList",
                "each tag must be 1-40 characters",
            )]));
        }
        let lowered = trimmed.to_lowercase();
        if !normalized.contains(&lowered) {
            normalized.push(lowered);
        }
    }
    normalized.sort();
    Ok(normalized)
}

/// Validates an optional bio: at most 1000 characters.
pub fn bio(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.chars().take(BIO_MAX).collect())
}

/// Validates an optional image URL: must be http or https, at most 2048 chars.
pub fn image_url(value: Option<&str>) -> Result<Option<String>> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(url) => {
            if url.chars().count() > IMAGE_URL_MAX {
                return Err(validation(&[(
                    "image",
                    format!("must be at most {IMAGE_URL_MAX} characters"),
                )]));
            }
            if !is_http_url(url) {
                return Err(validation(&[("image", "must be an http or https URL")]));
            }
            Ok(Some(url.to_string()))
        }
    }
}

/// True when the URL uses the http or https scheme with a non-empty host.
pub fn is_http_url(url: &str) -> bool {
    let lowered = url.trim().to_ascii_lowercase();
    let rest = if let Some(r) = lowered.strip_prefix("https://") {
        r
    } else if let Some(r) = lowered.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && host.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// Clamps a pagination `limit` query parameter.
pub fn page_limit(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|v| v.clamp(1, PAGE_LIMIT_MAX))
        .unwrap_or(PAGE_LIMIT_DEFAULT)
}

/// Bounds a pagination `offset` query parameter.
pub fn page_offset(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(OFFSET_MAX)
}

fn validation<T1, T2>(fields: &[(T1, T2)]) -> AppError
where
    T1: AsRef<str>,
    T2: AsRef<str>,
{
    AppError::Validation(
        fields
            .iter()
            .map(|(f, m)| ((f.as_ref()).to_string(), (m.as_ref()).to_string()))
            .collect(),
    )
}

fn cant_be_blank() -> &'static str {
    "can't be blank"
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn username_accepts_valid_and_trims() {
        assert_eq!(username("Alice_9").unwrap(), "Alice_9");
        assert_eq!(username("  bob-1  ").unwrap(), "bob-1");
    }

    #[test]
    fn username_rejects_invalid() {
        assert!(username("").is_err());
        assert!(username("   ").is_err());
        assert!(username(&"a".repeat(USERNAME_MAX + 1)).is_err());
        assert!(username("has space").is_err());
        assert!(username("emoji😀").is_err());
    }

    #[test]
    fn email_lowercase_and_validation() {
        assert_eq!(email("Foo@Example.COM").unwrap(), "foo@example.com");
        assert!(email("no-at-sign").is_err());
        assert!(email("a@b").is_err());
        assert!(email("a@@b.com").is_err());
        assert!(email("@example.com").is_err());
    }

    #[test]
    fn password_length_bounds() {
        assert!(password("short1").is_err());
        assert!(password(&"a".repeat(PASSWORD_MIN)).is_ok());
        assert!(password(&"a".repeat(PASSWORD_MAX)).is_ok());
        assert!(password(&"a".repeat(PASSWORD_MAX + 1)).is_err());
    }

    #[test]
    fn tags_are_lowercased_deduped_sorted() {
        let mixed = ["Rust", "rust", "API", "sqlite"]
            .iter()
            .map(|tag| (*tag).to_string())
            .collect::<Vec<String>>();
        let normalized = super::tags(&mixed).unwrap();
        assert_eq!(
            normalized,
            vec!["api".to_string(), "rust".to_string(), "sqlite".to_string()]
        );
        assert!(super::tags(&vec!["x".to_string(); TAGS_MAX + 1]).is_err());
    }

    #[test]
    fn image_url_requires_http() {
        assert!(image_url(Some("https://example.com/a.png")).is_ok());
        assert!(image_url(Some("http://example.com/a.png")).is_ok());
        assert!(image_url(Some("javascript:alert(1)")).is_err());
        assert!(image_url(Some("not a url")).is_err());
        assert!(image_url(None).is_ok());
    }
}
