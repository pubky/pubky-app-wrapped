//! The apps this shell hosts. Each gets its own window, scheme (so its own origin and storage) and write scope.

use include_dir::{Dir, include_dir};
use tauri::http::{Response, StatusCode, header};

pub struct HostedApp {
    pub label: &'static str,
    pub scheme: &'static str,
    pub title: &'static str,
    pub write_prefixes: &'static [&'static str],
    /// The services the export's config names, the only ones `service_fetch` reaches for it.
    pub service_origins: &'static [&'static str],
    files: &'static Dir<'static>,
    /// Per HTML file of the export, the hashes of its inline scripts, sorted by path.
    script_hashes: &'static [(&'static str, &'static str)],
}

static SOCIAL_FILES: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../apps/pubky-app/out");
static SOCIAL_SCRIPT_HASHES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/social_script_hashes.rs"));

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
    // The same variable the export bakes in, so both name one homegate.
    service_origins: &[env!("PUBKY_RUNTIME_HOMEGATE_URL")],
    files: &SOCIAL_FILES,
    script_hashes: SOCIAL_SCRIPT_HASHES,
}];

/// Local media, answered by the page from its index (the service worker's job on the web).
pub const MEDIA_PREFIX: &str = "/_pubky/";

/// Scripts are the export's files and, on HTML pages, the inline ones whose hashes the build listed. No http origin in
/// `connect-src`: everything outside goes through the plugin.
fn csp(script_hashes: &str) -> String {
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' {script_hashes}; style-src 'self' 'unsafe-inline'; \
         connect-src ipc: http://ipc.localhost; img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self'; \
         frame-src 'none'; object-src 'none'; base-uri 'none'"
    )
}

impl HostedApp {
    /// Windows and Android serve custom schemes as `http://<scheme>.localhost`.
    pub fn url(&self) -> String {
        if cfg!(any(windows, target_os = "android")) {
            format!("http://{}.localhost/", self.scheme)
        } else {
            format!("{}://localhost/", self.scheme)
        }
    }

    fn script_hashes(&self, file: &str) -> &'static str {
        self.script_hashes
            .binary_search_by_key(&file, |(path, _)| *path)
            .map_or("", |index| self.script_hashes[index].1)
    }

    /// A file of the export. `/_pubky/` paths go to `media` instead.
    pub fn serve(&self, path: &str) -> Response<Vec<u8>> {
        let path = path.trim_start_matches('/').trim_end_matches('/');
        // A Next static export names a route `x.html` or `x/index.html`.
        let candidates = if path.is_empty() {
            vec!["index.html".to_string()]
        } else {
            vec![path.to_string(), format!("{path}.html"), format!("{path}/index.html")]
        };
        let (status, file) = match candidates.iter().find_map(|c| self.files.get_file(c)) {
            Some(file) => (StatusCode::OK, Some(file)),
            None => (StatusCode::NOT_FOUND, self.files.get_file("404.html")),
        };
        let Some(file) = file else {
            return respond(StatusCode::NOT_FOUND, "text/plain", Vec::new(), "");
        };
        let name = file.path().to_string_lossy().replace('\\', "/");
        respond(status, mime(&name), file.contents().to_vec(), self.script_hashes(&name))
    }

    /// What the page answered for a `/_pubky/` path, with the same headers as the export's files.
    pub fn media(&self, answer: tauri_plugin_pubky::MediaAnswer) -> Response<Vec<u8>> {
        let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY);
        let mime = match header::HeaderValue::from_str(&answer.mime) {
            Ok(_) => answer.mime.as_str(),
            Err(_) => "application/octet-stream",
        };
        respond(status, mime, answer.body, "")
    }
}

fn respond(status: StatusCode, content_type: &str, body: Vec<u8>, script_hashes: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_SECURITY_POLICY, csp(script_hashes))
        .header("Cross-Origin-Opener-Policy", "same-origin")
        .body(body)
        .expect("valid status and headers")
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

#[cfg(test)]
mod tests {
    use super::*;

    fn script_src(response: &Response<Vec<u8>>) -> String {
        let csp = response.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        let directive = csp.split(';').map(str::trim).find(|d| d.starts_with("script-src "));
        directive.expect("a script-src directive").to_string()
    }

    /// Every page of the export is served with the hashes of exactly the inline scripts it carries.
    #[test]
    fn served_pages_list_their_inline_script_hashes() {
        let app = &APPS[0];
        assert!(!app.script_hashes.is_empty(), "the build hashed the export");
        let mut hashed = 0;
        for (page, _) in app.script_hashes {
            let response = app.serve(&format!("/{page}"));
            let script_src = script_src(&response);
            assert!(!script_src.contains("'unsafe-inline'"), "{page}: {script_src}");
            let body = String::from_utf8(response.body().clone()).unwrap();
            let expected = crate::csp::inline_script_hashes(&body);
            for hash in &expected {
                assert!(script_src.contains(hash.as_str()), "{page} misses {hash}");
            }
            assert_eq!(script_src.matches("'sha256-").count(), expected.len(), "{page}");
            hashed += expected.len();
        }
        let index = script_src(&app.serve("/"));
        assert!(
            index.contains("'sha256-"),
            "Next's index page has inline scripts: {index}"
        );
        println!("{} pages, {hashed} inline scripts hashed", app.script_hashes.len());
    }

    #[test]
    fn other_files_and_media_get_no_script_hashes() {
        let app = &APPS[0];
        let answer = tauri_plugin_pubky::MediaAnswer {
            status: 200,
            mime: "image/webp\nx".into(),
            body: vec![1],
        };
        let response = app.media(answer);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/octet-stream");
        assert_eq!(script_src(&response), "script-src 'self' 'wasm-unsafe-eval'");
    }
}
