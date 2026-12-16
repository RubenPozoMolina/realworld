//! Static frontend serving: assets are embedded into the binary with
//! `include_bytes!`, gzip-compressed once at start (never per request),
//! and served with ETag/304, immutable caching for fingerprinted assets and
//! `no-cache` for the SPA entry point. Path resolution rejects traversal.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::Result;

/// One asset: original bytes, gzip bytes, content type, cacheability.
struct Asset {
    #[allow(dead_code)]
    url_path: String,
    body: Vec<u8>,
    gzip: Vec<u8>,
    content_type: &'static str,
    cacheable: bool,
    etag: String,
}

/// Resolves request paths to embedded (or dev-directory) assets.
pub struct AssetServer {
    assets: HashMap<String, Asset>,
    static_dir: Option<PathBuf>,
}

/// The embedded asset manifest. Adding a file means adding it here; the
/// frontend tests verify every URL referenced by the pages exists.
const EMBEDDED: &[(&str, &[u8])] = &[
    ("/", include_bytes!("../web/index.html")),
    ("/index.html", include_bytes!("../web/index.html")),
    ("/css/index.css", include_bytes!("../web/css/index.css")),
    ("/js/app.js", include_bytes!("../web/js/app.js")),
    ("/js/router.js", include_bytes!("../web/js/router.js")),
    ("/js/api.js", include_bytes!("../web/js/api.js")),
    ("/js/session.js", include_bytes!("../web/js/session.js")),
    ("/js/dom.js", include_bytes!("../web/js/dom.js")),
    ("/js/markdown.js", include_bytes!("../web/js/markdown.js")),
    ("/js/icons.js", include_bytes!("../web/js/icons.js")),
    ("/js/dialog.js", include_bytes!("../web/js/dialog.js")),
    (
        "/js/validation.js",
        include_bytes!("../web/js/validation.js"),
    ),
    (
        "/js/pages/home.js",
        include_bytes!("../web/js/pages/home.js"),
    ),
    (
        "/js/pages/login.js",
        include_bytes!("../web/js/pages/login.js"),
    ),
    (
        "/js/pages/register.js",
        include_bytes!("../web/js/pages/register.js"),
    ),
    (
        "/js/pages/settings.js",
        include_bytes!("../web/js/pages/settings.js"),
    ),
    (
        "/js/pages/editor.js",
        include_bytes!("../web/js/pages/editor.js"),
    ),
    (
        "/js/pages/article.js",
        include_bytes!("../web/js/pages/article.js"),
    ),
    (
        "/js/pages/profile.js",
        include_bytes!("../web/js/pages/profile.js"),
    ),
    (
        "/js/pages/shared.js",
        include_bytes!("../web/js/pages/shared.js"),
    ),
];

impl AssetServer {
    /// Compresses every embedded asset once and indexes it by URL path.
    pub fn new(static_dir: Option<String>) -> Result<Self> {
        let mut assets = HashMap::new();
        for (url_path, bytes) in EMBEDDED {
            let asset = Asset::new(url_path, bytes.to_vec());
            assets.insert((*url_path).to_string(), asset);
        }
        let static_dir = static_dir.map(PathBuf::from).filter(|path| path.is_dir());
        if let Some(dir) = &static_dir {
            log::info!("serving static assets from {dir:?} in addition to embedded ones");
        }
        Ok(AssetServer { assets, static_dir })
    }

    /// Resolves a request path to an asset, rejecting traversal attempts.
    /// Returns the asset bytes when found.
    pub fn resolve(&self, request_path: &str) -> ResolvedAsset {
        let normalized = normalize_request_path(request_path);
        // Try the embedded manifest first (exact allow-list).
        if let Some(asset) = self.assets.get(&normalized) {
            return ResolvedAsset::Found {
                body: asset.body.clone(),
                gzip: asset.gzip.clone(),
                content_type: asset.content_type,
                cacheable: asset.cacheable,
                etag: asset.etag.clone(),
            };
        }
        // Dev override directory: same resolver rules, no dotfiles.
        if let Some(dir) = &self.static_dir {
            if let Some(file) = resolve_in_dir(dir, &normalized) {
                if let Ok(bytes) = std::fs::read(&file) {
                    return ResolvedAsset::Found {
                        body: bytes.clone(),
                        gzip: gzip_bytes(&bytes),
                        content_type: content_type_for(&file),
                        cacheable: false,
                        etag: format!("\"dev-{:x}\"", fast_hash(&bytes)),
                    };
                }
            }
        }
        // The SPA owns hash routing: any unknown non-asset path serves index.html.
        if let Some(asset) = self.assets.get("/index.html") {
            return ResolvedAsset::Found {
                body: asset.body.clone(),
                gzip: asset.gzip.clone(),
                content_type: asset.content_type,
                cacheable: false,
                etag: asset.etag.clone(),
            };
        }
        ResolvedAsset::NotFound
    }
}

/// What the server layer needs to build a response.
pub enum ResolvedAsset {
    Found {
        body: Vec<u8>,
        gzip: Vec<u8>,
        content_type: &'static str,
        cacheable: bool,
        etag: String,
    },
    NotFound,
}

impl Asset {
    fn new(url_path: &str, body: Vec<u8>) -> Self {
        let gzip = gzip_bytes(&body);
        let etag = format!("\"{:x}\"", fast_hash(&body));
        let cacheable = url_path.ends_with(".css") || url_path.ends_with(".js");
        Asset {
            url_path: url_path.to_string(),
            body,
            gzip,
            content_type: content_type_for_path(url_path),
            cacheable,
            etag,
        }
    }
}

/// Normalizes a request path for lookup: percent-decoding already happened;
/// we collapse repeated slashes, reject backslashes and dot segments, and
/// never serve dotfiles.
fn normalize_request_path(request_path: &str) -> String {
    if request_path.is_empty() || request_path == "/" {
        return "/index.html".to_string();
    }
    let mut normalized = String::with_capacity(request_path.len() + 1);
    for component in request_path.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." || component.starts_with('.') || component.contains('\\') {
            // Traversal or dotfile attempt: map to a path that cannot exist,
            // which falls back to index.html (the SPA) — never to real files.
            return "/__rejected__".to_string();
        }
        normalized.push('/');
        normalized.push_str(component);
    }
    if normalized.is_empty() {
        "/".to_string()
    } else {
        normalized
    }
}

/// Resolves a path inside the dev override directory with the same rules:
/// rejects `..`, absolute paths, backslashes and dotfiles.
fn resolve_in_dir(base: &Path, request_path: &str) -> Option<PathBuf> {
    if request_path.contains('\\') || request_path.contains("..") {
        return None;
    }
    let relative = request_path.trim_start_matches('/');
    if relative.split('/').any(|part| part.starts_with('.')) {
        return None;
    }
    let candidate = base.join(relative);
    let candidate = candidate.canonicalize().ok()?;
    let base = base.canonicalize().ok()?;
    if candidate.starts_with(base) && candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn content_type_for(path: &Path) -> &'static str {
    content_type_for_path(&path.to_string_lossy())
}

fn content_type_for_path(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".js") || path.ends_with(".mjs") {
        "text/javascript; charset=utf-8"
    } else if path.ends_with(".json") {
        "application/json"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

/// Gzip level 6, computed once per asset at start.
fn gzip_bytes(data: &[u8]) -> Vec<u8> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    match encoder.write_all(data).and_then(|_| encoder.finish()) {
        Ok(compressed) => compressed,
        Err(error) => {
            log::warn!("gzip compression failed: {error}");
            Vec::new()
        }
    }
}

/// Fast non-cryptographic hash for ETags (FNV-1a).
fn fast_hash(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_attempts_never_escape() {
        for path in [
            "/../etc/passwd",
            "/..%2f..%2fetc/passwd",
            "/%2e%2e/",
            "/..\\..\\windows",
            "/./../secret",
            "/.env",
            "/.git/config",
        ] {
            let normalized = normalize_request_path(path);
            assert!(
                normalized == "/__rejected__" || !normalized.starts_with("/api"),
                "traversal accepted: {path} -> {normalized}"
            );
            assert!(!normalized.contains(".."));
        }
    }

    #[test]
    fn dotfiles_are_never_served() {
        assert_eq!(normalize_request_path("/.env"), "/__rejected__");
        assert_eq!(normalize_request_path("/css/.hidden.css"), "/__rejected__");
    }

    #[test]
    fn embedded_assets_resolve() {
        let server = AssetServer::new(None).unwrap();
        match server.resolve("/css/index.css") {
            ResolvedAsset::Found { content_type, .. } => {
                assert_eq!(content_type, "text/css; charset=utf-8");
            }
            ResolvedAsset::NotFound => panic!("css not found"),
        }
        match server.resolve("/") {
            ResolvedAsset::Found { content_type, .. } => {
                // The SPA shell is served at "/" with an explicit HTML type.
                assert_eq!(content_type, "text/html; charset=utf-8");
            }
            ResolvedAsset::NotFound => panic!("index not found"),
        }
    }
}
