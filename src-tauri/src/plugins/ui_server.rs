//! Serves plugin pages on loopback, one origin per plugin (`http://<id>.localhost:<port>`).
//! A separate origin keeps pages away from Lumi's own window, its IPC and other plugins.

use super::package::{is_safe_relative, valid_id};
use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Router,
};
use std::path::{Path, PathBuf};
use tokio::net::TcpListener;

/// Fixed so that `localStorage` of plugin pages survives a restart; any free port otherwise.
const PREFERRED_PORT: u16 = 47_831;

pub async fn start(root: PathBuf) -> std::io::Result<u16> {
    let listener = match TcpListener::bind(("127.0.0.1", PREFERRED_PORT)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    let port = listener.local_addr()?.port();
    let app = Router::new().fallback(serve).with_state(root);
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(port)
}

async fn serve(State(root): State<PathBuf>, req: Request) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let id = host.split(':').next().and_then(|h| h.strip_suffix(".localhost")).unwrap_or_default();
    // Requiring the plugin host name also defeats DNS rebinding.
    if !valid_id(id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match load(&root.join(id).join("pkg/ui"), req.uri().path()) {
        Some((mime, body)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            body,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn load(ui: &Path, url_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let path = percent_decode(url_path.trim_start_matches('/'))?;
    if !is_safe_relative(&path) {
        return None;
    }
    let file = ui.join(&path).canonicalize().ok()?;
    if !file.starts_with(ui.canonicalize().ok()?) {
        return None; // a link pointing out of the package
    }
    let body = std::fs::read(&file).ok()?;
    let ext = file.extension()?.to_str()?.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "html" | "htm" => return Some(("text/html; charset=utf-8", inject(&body))),
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    };
    Some((mime, body))
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Puts the bridge and theme before any of the page's own code.
fn inject(html: &[u8]) -> Vec<u8> {
    let html = String::from_utf8_lossy(html);
    let head = format!("<style>{}</style><script>{}</script>", include_str!("theme.css"), include_str!("bridge.js"));
    let lower = html.to_ascii_lowercase();
    let at = ["<head", "<html", "<!doctype"]
        .iter()
        .find_map(|tag| {
            let start = lower.find(tag)?;
            // "<header" is not "<head".
            let next = lower.as_bytes().get(start + tag.len())?;
            (!next.is_ascii_alphabetic()).then_some(())?;
            Some(start + lower[start..].find('>')? + 1)
        })
        .unwrap_or(0);
    format!("{}{head}{}", &html[..at], &html[at..]).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_is_injected_first() {
        let out = String::from_utf8(inject(b"<!doctype html><html><head><title>x</title></head></html>")).unwrap();
        assert!(out.find("window.astra").unwrap() < out.find("<title>").unwrap());
        assert!(out.starts_with("<!doctype html><html><head><style>"));
        let bare = String::from_utf8(inject(b"<header>hi</header>")).unwrap();
        assert!(bare.starts_with("<style>"));
    }

    #[test]
    fn only_files_inside_ui_are_served() {
        let dir = std::env::temp_dir().join(format!("lumi-ui-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(dir.join("ui/a b.css"), "x").unwrap();
        std::fs::write(dir.join("secret.txt"), "s").unwrap();
        assert!(load(&dir.join("ui"), "/a%20b.css").is_some());
        assert!(load(&dir.join("ui"), "/../secret.txt").is_none());
        assert!(load(&dir.join("ui"), "/%2e%2e/secret.txt").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
