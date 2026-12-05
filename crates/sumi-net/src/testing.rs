//! Offline test doubles.

use crate::{HttpRequest, HttpResponse, NetError, Transport};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;

/// A transport serving canned responses; unknown URLs fail like a dead
/// network. Records every request.
#[derive(Debug, Default)]
pub(crate) struct FakeTransport {
    routes: HashMap<String, (u16, Vec<u8>, bool)>,
    log: Mutex<Vec<HttpRequest>>,
}

impl FakeTransport {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Serves `body` with a `Content-Length`.
    pub(crate) fn with(mut self, url: &str, status: u16, body: Vec<u8>) -> Self {
        self.routes.insert(url.to_owned(), (status, body, true));
        self
    }

    /// Serves `body` without announcing its length.
    pub(crate) fn with_unsized(mut self, url: &str, status: u16, body: Vec<u8>) -> Self {
        self.routes.insert(url.to_owned(), (status, body, false));
        self
    }

    pub(crate) fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }

    pub(crate) fn requested(&self) -> Vec<String> {
        self.requests().into_iter().map(|r| r.url).collect()
    }
}

impl Transport for FakeTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, NetError> {
        if let Ok(mut log) = self.log.lock() {
            log.push(request.clone());
        }
        let (status, body, sized) =
            self.routes
                .get(&request.url)
                .cloned()
                .ok_or_else(|| NetError::Transport {
                    url: request.url.clone(),
                    message: "offline".into(),
                })?;
        Ok(HttpResponse {
            status,
            content_length: sized.then_some(body.len() as u64),
            body: Box::new(Cursor::new(body)),
        })
    }
}

/// Download URL of a release asset in the GitHub layout.
pub(crate) fn asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/wangdiandao/sumi/releases/download/{tag}/{name}")
}

/// One release object of the GitHub "list releases" response.
pub(crate) fn release_json(tag: &str, prerelease: bool, assets: &[&str]) -> String {
    let assets: Vec<serde_json::Value> = assets
        .iter()
        .map(|name| {
            serde_json::json!({
                "name": name,
                "size": 0,
                "browser_download_url": asset_url(tag, name),
            })
        })
        .collect();
    serde_json::json!({
        "tag_name": tag,
        "name": format!("Sumi {tag}"),
        "body": format!("Notes for {tag}"),
        "html_url": format!("https://github.com/wangdiandao/sumi/releases/tag/{tag}"),
        "draft": false,
        "prerelease": prerelease,
        "assets": assets,
    })
    .to_string()
}
