//! The `/_pubky/` media route: the scheme handler asks the page, which answers from its local index, as the service
//! worker does on the web. Answers are kept on disk, so a restart and Tor mode serve them without asking again.

use std::{
    collections::HashMap,
    fmt::Write,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::ipc::Channel;
use tokio::sync::oneshot;

use crate::{Result, net::random_id};

/// The page's own read may take a minute, plus the profile lookup an avatar needs first.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);
/// Files kept on disk per app; the oldest go first.
const MAX_ENTRIES: usize = 500;
/// The most a v1 file may hold.
pub(crate) const MAX_BYTES: usize = 100 * 1024 * 1024;

/// What the page is asked for.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequest {
    pub id: String,
    pub path: String,
}

/// The answer the scheme handler serves: 404 when the page has nothing, 504 when it did not answer in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaAnswer {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
}

impl MediaAnswer {
    fn empty(status: u16) -> Self {
        Self {
            status,
            mime: "text/plain".into(),
            body: Vec::new(),
        }
    }
}

type Waiter = oneshot::Sender<Option<(String, Vec<u8>)>>;

pub(crate) struct Media {
    /// Per window label, the channel its page serves media on.
    servers: Mutex<HashMap<String, Channel<MediaRequest>>>,
    waiting: Mutex<HashMap<String, (String, Waiter)>>,
    dir: Mutex<Option<PathBuf>>,
}

impl Media {
    pub(crate) fn new() -> Self {
        Self {
            servers: Mutex::new(HashMap::new()),
            waiting: Mutex::new(HashMap::new()),
            dir: Mutex::new(None),
        }
    }

    /// Where answers are kept, one directory per app; without one nothing is kept.
    pub(crate) fn set_dir(&self, dir: PathBuf) {
        *self.dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    fn file(&self, label: &str, path: &str) -> Option<PathBuf> {
        let dir = self.dir.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let mut name = String::with_capacity(64);
        for byte in Sha256::digest(path.as_bytes()) {
            let _ = write!(name, "{byte:02x}");
        }
        Some(dir.join(label).join(name))
    }

    /// A page that reloads serves again on a new channel, which replaces the old one.
    pub(crate) fn serve(&self, label: &str, channel: Channel<MediaRequest>) {
        self.servers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label.to_string(), channel);
    }

    /// The page's answer to request `id`; `None` means it has nothing for that path. Only the window that was asked
    /// may answer.
    pub(crate) fn respond(&self, label: &str, id: &str, answer: Option<(String, Vec<u8>)>) -> Result<()> {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        match waiting.get(id) {
            Some((asked, _)) if asked == label => {
                if let Some((_, waiter)) = waiting.remove(id) {
                    let _ = waiter.send(answer);
                }
                Ok(())
            }
            // Late answers after a timeout are dropped quietly.
            _ => Ok(()),
        }
    }

    pub(crate) async fn request(&self, label: &str, path: &str) -> MediaAnswer {
        if let Some(answer) = self.cached(label, path).await {
            return answer;
        }
        let Some(channel) = self
            .servers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(label)
            .cloned()
        else {
            return MediaAnswer::empty(503);
        };
        let Ok(id) = random_id() else {
            return MediaAnswer::empty(500);
        };
        let (waiter, answer) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), (label.to_string(), waiter));
        let request = MediaRequest {
            id: id.clone(),
            path: path.to_string(),
        };
        if channel.send(request).is_err() {
            self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            self.servers.lock().unwrap_or_else(|e| e.into_inner()).remove(label);
            return MediaAnswer::empty(503);
        }
        match tokio::time::timeout(ANSWER_TIMEOUT, answer).await {
            Ok(Ok(Some((mime, body)))) => {
                self.keep(label, path, &mime, &body).await;
                MediaAnswer {
                    status: 200,
                    mime,
                    body,
                }
            }
            Ok(Ok(None)) => MediaAnswer::empty(404),
            Ok(Err(_)) | Err(_) => {
                self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                MediaAnswer::empty(504)
            }
        }
    }

    /// Stored as the MIME type, a newline, then the bytes.
    async fn cached(&self, label: &str, path: &str) -> Option<MediaAnswer> {
        let file = self.file(label, path)?;
        let bytes = tokio::fs::read(&file).await.ok()?;
        let split = bytes.iter().position(|b| *b == b'\n')?;
        let mime = String::from_utf8(bytes[..split].to_vec()).ok()?;
        Some(MediaAnswer {
            status: 200,
            mime,
            body: bytes[split + 1..].to_vec(),
        })
    }

    async fn keep(&self, label: &str, path: &str, mime: &str, body: &[u8]) {
        let Some(file) = self.file(label, path) else { return };
        if mime.contains('\n') {
            return;
        }
        let mut bytes = Vec::with_capacity(mime.len() + 1 + body.len());
        bytes.extend_from_slice(mime.as_bytes());
        bytes.push(b'\n');
        bytes.extend_from_slice(body);
        let _ = tokio::task::spawn_blocking(move || {
            let dir = file.parent()?;
            std::fs::create_dir_all(dir).ok()?;
            std::fs::write(&file, bytes).ok()?;
            evict(dir);
            Some(())
        })
        .await;
    }

    /// On sign-out, as the web app deletes its media cache then.
    pub(crate) async fn clear(&self) {
        let dir = self.dir.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(dir) = dir {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
    }
}

fn evict(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    if files.len() <= MAX_ENTRIES {
        return;
    }
    files.sort();
    for (_, path) in &files[..files.len() - MAX_ENTRIES] {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tauri::ipc::InvokeResponseBody;

    fn media_in(name: &str) -> Arc<Media> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/test-media-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        let media = Arc::new(Media::new());
        media.set_dir(dir);
        media
    }

    /// A page that answers every request with the path as its body, or nothing for `/_pubky/missing`.
    fn page(media: &Arc<Media>, label: &'static str) -> Arc<Mutex<usize>> {
        let asked = Arc::new(Mutex::new(0));
        let (media_ref, count) = (Arc::downgrade(media), asked.clone());
        media.serve(
            label,
            Channel::new(move |body| {
                let InvokeResponseBody::Json(json) = body else {
                    panic!("a JSON request")
                };
                let request: serde_json::Value = serde_json::from_str(&json).unwrap();
                let (id, path) = (request["id"].as_str().unwrap(), request["path"].as_str().unwrap());
                *count.lock().unwrap() += 1;
                let answer = (path != "/_pubky/missing").then(|| ("image/webp".to_string(), path.as_bytes().to_vec()));
                media_ref.upgrade().unwrap().respond(label, id, answer).unwrap();
                Ok(())
            }),
        );
        asked
    }

    #[tokio::test]
    async fn the_page_answers_once_then_the_disk_does() {
        let media = media_in("answers");
        let asked = page(&media, "social");
        let first = media.request("social", "/_pubky/avatar/abc").await;
        assert_eq!(first.status, 200);
        assert_eq!(first.mime, "image/webp");
        assert_eq!(first.body, b"/_pubky/avatar/abc");
        assert_eq!(media.request("social", "/_pubky/avatar/abc").await, first);
        assert_eq!(*asked.lock().unwrap(), 1);

        assert_eq!(media.request("social", "/_pubky/missing").await.status, 404);
        assert_eq!(media.request("market", "/_pubky/avatar/abc").await.status, 503);

        media.clear().await;
        media.request("social", "/_pubky/avatar/abc").await;
        assert_eq!(*asked.lock().unwrap(), 3);
    }

    #[tokio::test]
    async fn only_the_asked_window_can_answer() {
        let media = media_in("windows");
        let seen: Arc<Mutex<Option<String>>> = Arc::default();
        let id = seen.clone();
        media.serve(
            "social",
            Channel::new(move |body| {
                let InvokeResponseBody::Json(json) = body else {
                    panic!("a JSON request")
                };
                let request: serde_json::Value = serde_json::from_str(&json).unwrap();
                *id.lock().unwrap() = Some(request["id"].as_str().unwrap().to_string());
                Ok(())
            }),
        );
        let asking = tokio::spawn({
            let media = media.clone();
            async move { media.request("social", "/_pubky/file/x").await }
        });
        let id = loop {
            if let Some(id) = seen.lock().unwrap().clone() {
                break id;
            }
            tokio::task::yield_now().await;
        };
        media
            .respond("market", &id, Some(("text/plain".into(), b"forged".to_vec())))
            .unwrap();
        media
            .respond("social", &id, Some(("text/plain".into(), b"real".to_vec())))
            .unwrap();
        assert_eq!(asking.await.unwrap().body, b"real");
    }
}
