use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, Url, header};
use tokio::{
    task::JoinSet,
    time::{Instant, timeout_at},
};

use crate::search::ResultItem;

const MAX_THUMBNAILS: usize = 40;
const CONCURRENT_THUMBNAILS: usize = 12;
const PREVIEW_BUDGET: Duration = Duration::from_secs(4);
const MAX_BYTES: usize = 96 * 1024;
const MAX_WIKIMEDIA_BYTES: usize = 256 * 1024;

pub async fn attach(client: &Client, results: &mut [ResultItem]) {
    let mut pending = candidates(results.iter().map(|item| item.hit.preview.as_ref())).into_iter();
    let mut tasks = JoinSet::new();
    let deadline = Instant::now() + PREVIEW_BUDGET;
    loop {
        while tasks.len() < CONCURRENT_THUMBNAILS && Instant::now() < deadline {
            let Some((index, url)) = pending.next() else {
                break;
            };
            let client = client.clone();
            tasks.spawn(async move { (index, download(&client, url, MAX_BYTES).await) });
        }
        let Ok(Some(task)) = timeout_at(deadline, tasks.join_next()).await else {
            break;
        };
        if let Ok((index, preview)) = task {
            results[index].thumbnail = preview;
        }
    }
}

fn candidates<'a>(previews: impl Iterator<Item = Option<&'a Url>>) -> Vec<(usize, Url)> {
    previews
        .take(MAX_THUMBNAILS)
        .enumerate()
        .filter_map(|(index, url)| {
            url.filter(|url| allowed(url))
                .map(|url| (index, url.clone()))
        })
        .collect()
}

pub fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && (url.path() == "/th"
            || url.path().strip_prefix("/th/id/").is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 150
                    && id.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')
                    })
            }))
        && matches!(
            url.host_str(),
            Some(
                "th.bing.com"
                    | "www.bing.com"
                    | "ts1.mm.bing.net"
                    | "ts2.mm.bing.net"
                    | "ts3.mm.bing.net"
                    | "ts4.mm.bing.net"
                    | "tse1.mm.bing.net"
                    | "tse2.mm.bing.net"
                    | "tse3.mm.bing.net"
                    | "tse4.mm.bing.net"
            )
        )
}

fn allowed_wikimedia(url: &Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("upload.wikimedia.org" | "thumb.wikimedia.org")
        )
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && (url.path().starts_with("/wikipedia/commons/")
            || url.path().starts_with("/wikipedia/en/"))
}

pub async fn wikimedia_thumbnail(client: &Client, url: Url) -> Option<String> {
    if !allowed_wikimedia(&url) {
        return None;
    }
    download(client, url, MAX_WIKIMEDIA_BYTES).await
}

async fn download(client: &Client, url: Url, max_bytes: usize) -> Option<String> {
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(2))
        .header(header::ACCEPT, "image/webp,image/png,image/jpeg")
        .send()
        .await
        .ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > max_bytes as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > max_bytes - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    inline_raster(&bytes)
}

fn inline_raster(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/preview.rs");
}
