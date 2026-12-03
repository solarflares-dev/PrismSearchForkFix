use std::{collections::HashMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, Url, header};
use tokio::task::JoinSet;

use crate::search::ResultItem;

const MAX_HOSTS: usize = 16;
const MAX_BYTES: usize = 16 * 1024;

pub async fn attach(client: &Client, results: &mut [ResultItem]) {
    let mut hosts = Vec::new();
    for result in results.iter() {
        if let Some(host) = public_host(&result.hit.url)
            && !hosts.contains(&host)
            && hosts.len() < MAX_HOSTS
        {
            hosts.push(host);
        }
    }

    let mut icons = HashMap::new();
    for batch in hosts.chunks(8) {
        let mut tasks = JoinSet::new();
        for host in batch {
            let (client, host) = (client.clone(), host.clone());
            tasks.spawn(async move {
                let icon = download(&client, &host).await;
                (host, icon)
            });
        }
        while let Some(task) = tasks.join_next().await {
            if let Ok((host, icon)) = task {
                icons.insert(host, icon);
            }
        }
    }
    for result in results {
        result.favicon =
            public_host(&result.hit.url).and_then(|host| icons.get(&host).cloned().flatten());
    }
}

pub fn public_host(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let domain = url.host_str()?.trim_end_matches('.');
    if domain.len() > 253 || !domain.contains('.') {
        return None;
    }
    if domain.split('.').any(|label| {
        label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }) {
        return None;
    }
    let tld = domain.rsplit('.').next()?;
    if matches!(
        tld,
        "onion"
            | "i2p"
            | "local"
            | "internal"
            | "invalid"
            | "test"
            | "example"
            | "localhost"
            | "lan"
    ) || tld.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(domain.to_owned())
}

async fn download(client: &Client, host: &str) -> Option<String> {
    let mut response = client
        .get(format!("https://icons.duckduckgo.com/ip3/{host}.ico"))
        .timeout(Duration::from_secs(2))
        .header(header::ACCEPT, "image/x-icon,image/png,image/jpeg")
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
    inline_icon(&bytes)
}

fn inline_icon(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(b"\x00\x00\x01\x00") {
        "image/x-icon"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_normalized_and_private_names_are_excluded()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            public_host(&Url::parse(
                "https://user:password@WWW.Rust-Lang.org.:443/a?q=secret#fragment"
            )?),
            Some("www.rust-lang.org".to_owned())
        );
        for url in [
            "https://localhost/",
            "https://a.localhost/",
            "https://a.onion/",
            "https://a.i2p/",
            "https://a.local/",
            "https://a.internal/",
            "https://a.invalid/",
            "https://a.test/",
            "https://a.example/",
            "https://a.lan/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://intranet/",
            "https://a..com/",
            "https://a_b.com/",
            "ftp://example.com/",
        ] {
            assert!(public_host(&Url::parse(url)?).is_none(), "{url}");
        }
        Ok(())
    }

    #[test]
    fn only_known_icon_magic_is_inlined() {
        for (bytes, mime) in [
            (b"\x00\x00\x01\x00rest".as_slice(), "image/x-icon"),
            (b"\x89PNG\r\n\x1a\nrest".as_slice(), "image/png"),
            (b"\xff\xd8\xffrest".as_slice(), "image/jpeg"),
        ] {
            assert!(
                inline_icon(bytes)
                    .is_some_and(|icon| icon.starts_with(&format!("data:{mime};base64,")))
            );
        }
        for bytes in [
            b"<svg/>".as_slice(),
            b"<html/>".as_slice(),
            b"RIFF1234WEBP".as_slice(),
        ] {
            assert!(inline_icon(bytes).is_none());
        }
    }
}
