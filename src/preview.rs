use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, Url, header};
use tokio::task::JoinSet;

use crate::search::ResultItem;

const MAX_THUMBNAILS: usize = 12;
const MAX_BYTES: usize = 96 * 1024;

pub async fn attach(client: &Client, results: &mut [ResultItem]) {
    let mut tasks = JoinSet::new();
    for (index, thumbnail) in results
        .iter()
        .enumerate()
        .filter_map(|(index, result)| {
            result
                .hit
                .preview
                .as_ref()
                .filter(|url| allowed(url))
                .map(|url| (index, url))
        })
        .take(MAX_THUMBNAILS)
    {
        let (client, thumbnail) = (client.clone(), thumbnail.clone());
        tasks.spawn(async move { (index, download(&client, thumbnail).await) });
    }
    while let Some(task) = tasks.join_next().await {
        if let Ok((index, preview)) = task {
            results[index].thumbnail = preview;
        }
    }
}

fn allowed(url: &Url) -> bool {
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

async fn download(client: &Client, url: Url) -> Option<String> {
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
            .is_some_and(|length| length > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fetches_fixed_https_thumbnail_hosts_and_paths() -> Result<(), Box<dyn std::error::Error>>
    {
        for url in [
            "https://ts2.mm.bing.net/th?id=preview",
            "https://tse1.mm.bing.net/th?id=preview",
            "https://th.bing.com/th/id/OPHS.sample",
        ] {
            assert!(allowed(&Url::parse(url)?));
        }
        for url in [
            "https://tse1.mm.bing.net.example.test/th",
            "https://127.0.0.1/th",
            "http://tse1.mm.bing.net/th",
            "https://tse1.mm.bing.net:444/th",
            "https://example.test@tse1.mm.bing.net/th",
            "https://www.bing.com/search?q=private",
        ] {
            assert!(!allowed(&Url::parse(url)?));
        }
        Ok(())
    }

    #[test]
    fn inline_previews_are_raster_only() {
        assert!(inline_raster(b"<svg></svg>").is_none());
        assert!(
            inline_raster(b"RIFF1234WEBP")
                .is_some_and(|url| url.starts_with("data:image/webp;base64,"))
        );
    }
}
