//! The apps this shell hosts. Each gets its own window, scheme (so its own origin and storage) and write scope.

use include_dir::{Dir, include_dir};
use tauri::http::{Response, StatusCode, header};

pub struct HostedApp {
    pub label: &'static str,
    pub scheme: &'static str,
    pub title: &'static str,
    pub write_prefixes: &'static [&'static str],
    files: &'static Dir<'static>,
}

static SOCIAL_FILES: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../apps/pubky-app/out");

pub static APPS: &[HostedApp] = &[HostedApp {
    label: "social",
    scheme: "pubky-social",
    title: "Pubky",
    write_prefixes: &[
        "/pub/pubky.app/",
        "/pub/social/v1/",
        "/priv/social/",
        "/priv/app.pubky/v1/",
    ],
    files: &SOCIAL_FILES,
}];

/// Local media, answered by the page from its index (the service worker's job on the web).
const MEDIA_PREFIX: &str = "/_pubky/";

// TODO: per-file CSP with the sha256 of each export's inline scripts, generated at build time. Until then Next's
// inline bootstrap scripts need 'unsafe-inline', which the release build must not ship.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' 'unsafe-inline'; \
    style-src 'self' 'unsafe-inline'; connect-src ipc: http://ipc.localhost; img-src 'self' blob: data:; \
    media-src 'self' blob:; font-src 'self'; frame-src 'none'; object-src 'none'; base-uri 'none'";

impl HostedApp {
    /// Windows and Android serve custom schemes as `http://<scheme>.localhost`.
    pub fn url(&self) -> String {
        if cfg!(any(windows, target_os = "android")) {
            format!("http://{}.localhost/", self.scheme)
        } else {
            format!("{}://localhost/", self.scheme)
        }
    }

    pub fn serve(&self, path: &str) -> Response<Vec<u8>> {
        if path.starts_with(MEDIA_PREFIX) {
            // Forwarded to the page as an event and answered through `media_respond`; not wired yet.
            return respond(StatusCode::NOT_IMPLEMENTED, "text/plain", Vec::new());
        }
        let path = path.trim_start_matches('/').trim_end_matches('/');
        // A Next static export names a route `x.html` or `x/index.html`.
        let candidates = if path.is_empty() {
            vec!["index.html".to_string()]
        } else {
            vec![path.to_string(), format!("{path}.html"), format!("{path}/index.html")]
        };
        match candidates.iter().find_map(|c| self.files.get_file(c)) {
            Some(file) => respond(
                StatusCode::OK,
                mime(file.path().to_str().unwrap_or_default()),
                file.contents().to_vec(),
            ),
            None => {
                let body = self
                    .files
                    .get_file("404.html")
                    .map(|f| f.contents().to_vec())
                    .unwrap_or_default();
                respond(StatusCode::NOT_FOUND, "text/html", body)
            }
        }
    }
}

fn respond(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header("Cross-Origin-Opener-Policy", "same-origin")
        .body(body)
        .expect("static status and headers are valid")
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" | "webmanifest" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}
