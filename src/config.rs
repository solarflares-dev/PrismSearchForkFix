use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::SocketAddr,
    num::NonZeroU16,
    os::unix::fs::MetadataExt as _,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use reqwest::{Url, header::HeaderValue};
use serde::{Deserialize, Serialize};

use crate::providers::{DEFAULT_PROVIDERS, Provider};

#[derive(Deserialize, Serialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Default,
    Mango,
}

#[derive(Deserialize, Serialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FaviconMode {
    #[default]
    Local,
    #[serde(rename = "duckduckgo")]
    DuckDuckGo,
}

#[derive(Deserialize, Serialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiOverview {
    #[default]
    Off,
    Groq,
    Local,
}

#[derive(Deserialize, Serialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BrowserSearch {
    #[default]
    PostOnly,
    Url,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bind: SocketAddr,
    pub sources: Vec<Provider>,
    pub brave_search_api_key: Option<String>,
    pub marginalia_api_key: Option<String>,
    pub merriam_webster_api_key: Option<String>,
    pub groq_api_key: Option<String>,
    pub ai_overview: AiOverview,
    pub local_ai_port: NonZeroU16,
    pub local_ai_model: Option<String>,
    pub local_ai_api_key: Option<String>,
    pub yacy_port: NonZeroU16,
    pub theme: Theme,
    pub theme_css: Option<String>,
    pub i2p_proxy: Option<String>,
    pub require_i2p: bool,
    pub browser_search: BrowserSearch,
    pub result_limit: usize,
    pub timeout_seconds: u64,
    pub concurrent_searches: usize,
    pub weather: bool,
    pub map_previews: bool,
    pub favicon_mode: FaviconMode,
    #[serde(skip)]
    pub custom_css: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([127, 0, 0, 1], 8080)),
            sources: DEFAULT_PROVIDERS.to_vec(),
            brave_search_api_key: None,
            marginalia_api_key: None,
            merriam_webster_api_key: None,
            groq_api_key: None,
            ai_overview: AiOverview::Off,
            local_ai_port: NonZeroU16::new(11434).expect("nonzero default local AI port"),
            local_ai_model: None,
            local_ai_api_key: None,
            yacy_port: NonZeroU16::new(8090).expect("nonzero default YaCy port"),
            theme: Theme::Default,
            theme_css: None,
            i2p_proxy: None,
            require_i2p: false,
            browser_search: BrowserSearch::PostOnly,
            result_limit: 24,
            timeout_seconds: 7,
            concurrent_searches: 2,
            weather: false,
            map_previews: false,
            favicon_mode: FaviconMode::Local,
            custom_css: String::new(),
        }
    }
}

impl Config {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let file = path.unwrap_or_else(|| Path::new("prism.toml"));
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if path.is_none() && error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{}: {error}", file.display()),
                ));
            }
        };
        let mut config = Self::parse(&text)?;
        config.load_css(file)?;
        Ok(config)
    }

    pub fn load_css(&mut self, file: &Path) -> io::Result<()> {
        self.custom_css.clear();
        if let Some(css) = &self.theme_css {
            let css = file.parent().unwrap_or_else(|| Path::new("")).join(css);
            let css = fs::canonicalize(css)?;
            let metadata = fs::metadata(&css)?;
            // This file is served publicly. Never publish the configuration as CSS.
            if css.extension().is_none_or(|ext| ext != "css")
                || !metadata.is_file()
                || fs::metadata(file).is_ok_and(|config| {
                    (config.dev(), config.ino()) == (metadata.dev(), metadata.ino())
                })
            {
                return Err(invalid(
                    "theme_css must refer to a separate regular .css file",
                ));
            }
            File::open(css)?
                .take(65_537)
                .read_to_string(&mut self.custom_css)?;
            if self.custom_css.len() > 65_536 {
                return Err(invalid("theme_css exceeds 64 KiB"));
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt as _;
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let text = toml::to_string(self).map_err(io::Error::other)?;
        let temp = path.with_extension(format!(
            "toml.{}.{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub fn parse(text: &str) -> io::Result<Self> {
        let config: Self = toml::from_str(text).map_err(|error: toml::de::Error| {
            invalid(&format!(
                "Invalid configuration TOML at byte {}",
                error.span().map_or(0, |span| span.start)
            ))
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> io::Result<()> {
        if self
            .brave_search_api_key
            .as_deref()
            .is_some_and(|key| api_key_header(key).is_none())
        {
            return Err(invalid("Invalid Brave Search API key format."));
        }
        if self
            .marginalia_api_key
            .as_deref()
            .is_some_and(|key| api_key_header(key).is_none())
        {
            return Err(invalid("Invalid Marginalia Search API key format."));
        }
        if self
            .merriam_webster_api_key
            .as_deref()
            .is_some_and(|key| api_key_header(key).is_none())
        {
            return Err(invalid("Invalid Merriam-Webster API key format."));
        }
        if self
            .groq_api_key
            .as_deref()
            .is_some_and(|key| api_key_header(key).is_none())
        {
            return Err(invalid("Invalid Groq API key format."));
        }
        if self
            .local_ai_api_key
            .as_deref()
            .is_some_and(|key| api_key_header(key).is_none())
        {
            return Err(invalid("Invalid local AI API key format."));
        }
        if self.local_ai_model.as_deref().is_some_and(|model| {
            model.trim().is_empty()
                || model.chars().count() > 128
                || model.chars().any(char::is_control)
        }) || (self.ai_overview == AiOverview::Local && self.local_ai_model.is_none())
        {
            return Err(invalid(
                "Local AI Overview needs a model name of 1–128 characters.",
            ));
        }
        if self.sources.is_empty()
            || self
                .sources
                .iter()
                .enumerate()
                .any(|(index, source)| self.sources[..index].contains(source))
        {
            return Err(invalid(
                "sources must contain at least one provider and no duplicates",
            ));
        }
        if !(1..=40).contains(&self.result_limit)
            || !(1..=60).contains(&self.timeout_seconds)
            || !(1..=16).contains(&self.concurrent_searches)
        {
            return Err(invalid(
                "result_limit must be 1–40, timeout_seconds 1–60, and concurrent_searches 1–16",
            ));
        }
        if let Some(proxy) = &self.i2p_proxy {
            let proxy = Url::parse(proxy).map_err(|_| invalid("invalid i2p_proxy URL"))?;
            if !matches!(proxy.scheme(), "http" | "https")
                || !proxy.has_host()
                || proxy.path() != "/"
                || proxy.query().is_some()
                || proxy.fragment().is_some()
                || !proxy.username().is_empty()
                || proxy.password().is_some()
            {
                return Err(invalid(
                    "i2p_proxy must be an HTTP proxy URL with no credentials, path, query, or fragment",
                ));
            }
        } else if self.require_i2p {
            return Err(invalid("require_i2p needs i2p_proxy"));
        }
        Ok(())
    }
}

pub fn api_key_header(key: &str) -> Option<HeaderValue> {
    if key.is_empty() || key.len() > 512 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let mut header = HeaderValue::from_str(key).ok()?;
    header.set_sensitive(true);
    Some(header)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_load_and_mango_is_opt_in() -> io::Result<()> {
        let normal = Config::parse(include_str!("../examples/default.toml"))?;
        let mango = Config::parse(include_str!("../examples/mango.toml"))?;
        assert!(normal.theme == Theme::Default && mango.theme == Theme::Mango);
        assert_eq!(mango.sources, DEFAULT_PROVIDERS);
        assert!(mango.i2p_proxy.is_none() && !mango.require_i2p);
        Ok(())
    }

    #[test]
    fn invalid_settings_fail_startup() {
        for text in [
            "require_i2p=true",
            "i2p_proxy='socks5://127.0.0.1:4444'",
            "i2p_proxy='http://user@127.0.0.1:4444'",
            "i2p_proxy='http://127.0.0.1:4444/path'",
            "sources=['bing','bing']",
            "sources=[]",
            "ai_overview='local'",
            "local_ai_port=0",
            "concurrent_searches=0",
            "typo=1",
        ] {
            assert!(Config::parse(text).is_err(), "accepted {text}");
        }
        assert!(Config::parse("i2p_proxy='http://127.0.0.1:4444'\nrequire_i2p=true").is_ok());
    }
}
