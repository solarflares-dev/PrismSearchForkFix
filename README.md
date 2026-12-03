<div align="center">
  <img src="assets/prism.svg" width="88" height="88" alt="">
  <h1>PrismSearch</h1>
  <p><strong>Multiple sources, one search.</strong></p>
  <p>A self-hosted metasearch engine for personal use. One Rust binary, no database, and no account to set up.</p>
  <p><a href="#linux-setup">Linux</a> · <a href="#windows-setup-wsl-2">Windows (WSL 2)</a> · <a href="#use-as-a-browser-search-engine">Browser search</a> · <a href="#privacy-and-hosting">Privacy</a></p>
</div>

# AI USAGE DISCLAIMER
This was a blow off project that i made for personal usage originally thus extreme AI usage. I did not care too much about this project beyond being usable and replacing SearXNG with something prettier and a bit more feature dense. Its pretty decent for what it is and does give me pretty good search results while looking okay so it gets the job done. This is like literally the only thing that hasn't been done by Chatgpt 6.2 Sol is this little notice, i didn't intend to publish this originally.

## What you get

- **Merged Web results.** Search DuckDuckGo, Bing, Startpage, and Yahoo in parallel. Duplicate URLs are merged and results show their sources. Brave Search, Wikipedia, Marginalia, and a local YaCy index are optional.
- **More ways to search.** Browse images, videos, news, shopping, and maps. Try Rich Results for calculations, conversions, timers, and colors.
- **Your instance, your settings.** Pick sources and themes from the local web UI. Add an I2P proxy, an optional AI Overview, or a custom browser search shortcut.

PrismSearch listens on localhost by default. It does not save search history, but enabled providers still receive your query.

## Linux setup

**1. Install build prerequisites.** Use a current stable Rust toolchain from [rustup.rs](https://rustup.rs/) and install the system packages for your distribution:

| Distribution | Command |
| --- | --- |
| Debian / Ubuntu | `sudo apt update && sudo apt install build-essential pkg-config libssl-dev ca-certificates` |
| Fedora | `sudo dnf install gcc pkgconf-pkg-config openssl-devel ca-certificates` |
| Arch Linux | `sudo pacman -S --needed base-devel openssl ca-certificates` |
| Alpine Linux | `sudo apk add build-base pkgconf openssl-dev ca-certificates` |
| Void Linux | `sudo xbps-install -S base-devel pkg-config openssl-devel ca-certificates` |

**2. Build and run.** Clone the repository or download and extract it from **Code → Download ZIP**. Open a terminal in the directory with `Cargo.toml` and run:

```sh
cargo build --release --locked
[ -e prism.toml ] || install -m 600 examples/default.toml prism.toml
./target/release/prism-search prism.toml
```

**3. Open [PrismSearch](http://127.0.0.1:8080)** and use **Settings** to choose your providers. Press `Ctrl+C` in the terminal to stop the server. Try `/healthz` on the same address to check that it’s running without contacting providers.

### Run at login with systemd

On a systemd-based Linux distribution, stop the foreground server first. From the repository root, install the binary, your config, and the example user service:

```sh
install -D -m 755 target/release/prism-search "$HOME/.local/bin/prism-search"
config_dir="$HOME/.config/prism-search"
install -d -m 700 "$config_dir"
[ -e "$config_dir/config.toml" ] || install -m 600 prism.toml "$config_dir/config.toml"
install -D -m 644 examples/prism-search.service "$HOME/.config/systemd/user/prism-search.service"
systemctl --user daemon-reload
systemctl --user enable --now prism-search.service
```

Check it with `systemctl --user status prism-search.service`. To stop it and disable startup at login, run `systemctl --user disable --now prism-search.service`.

### Run at boot with OpenRC or runit

Stop the foreground server first. From the repository root, create a dedicated service account. On Alpine, use `doas` instead of `sudo` if that is how you run administrative commands. Run the account commands only on the first install.

**Alpine Linux:**

```sh
sudo addgroup -S prism-search
sudo adduser -S -D -H -s /bin/false -G prism-search prism-search
```

**Distributions with `useradd`, including Void:**

```sh
sudo useradd --system --user-group --no-create-home --shell /bin/false prism-search
```

Install the binary and configuration. The service account needs to own the config directory so Settings can save changes. If your configuration uses a custom CSS file, put it where the service account can read it and update `theme_css` for the new location.

```sh
sudo install -D -m 755 target/release/prism-search /usr/local/bin/prism-search
sudo install -d -m 700 -o prism-search -g prism-search /etc/prism-search
sudo test -e /etc/prism-search/config.toml || \
  sudo install -m 600 -o prism-search -g prism-search prism.toml /etc/prism-search/config.toml
```

**OpenRC:** Install the [OpenRC service](examples/prism-search.openrc) and add it to the default runlevel:

```sh
sudo install -m 755 examples/prism-search.openrc /etc/init.d/prism-search
sudo rc-update add prism-search default
sudo rc-service prism-search start
sudo rc-service prism-search status
```

To stop it and disable startup, run `sudo rc-service prism-search stop` and `sudo rc-update del prism-search default`.

**runit on Void Linux:** Install the [runit service](examples/prism-search.runit) and enable it in the current runsvdir:

```sh
sudo install -D -m 755 examples/prism-search.runit /etc/sv/prism-search/run
sudo ln -s /etc/sv/prism-search /var/service/prism-search
sudo sv status prism-search
```

To stop it and disable startup, run `sudo sv down prism-search` and `sudo unlink /var/service/prism-search`.

With either service, open [PrismSearch](http://127.0.0.1:8080) once it is running. Both examples keep the app unprivileged and preserve the localhost bind from the default config.

## Windows setup (WSL 2)

PrismSearch currently uses Unix filesystem APIs. **Use WSL 2; there is no native Windows executable.**

1. In **PowerShell as Administrator**, run `wsl --install -d Ubuntu`. Restart Windows if prompted, then launch Ubuntu and finish setting up its Linux user account. If you already have Ubuntu on WSL 2, use it. See [Microsoft’s WSL setup guide](https://learn.microsoft.com/windows/wsl/install) if needed.
2. In the **Ubuntu terminal**, put the source under your Linux home directory (for example, `~/PrismSearch`). Follow [Linux setup](#linux-setup) using the Debian / Ubuntu packages. Install Rust and run `cargo` inside Ubuntu, not PowerShell.
3. Leave PrismSearch running in Ubuntu and open [http://127.0.0.1:8080](http://127.0.0.1:8080) in your Windows browser. WSL forwards localhost access; you shouldn’t need to expose PrismSearch to your LAN.

If the Windows browser can’t connect, check `/healthz` from inside Ubuntu first. If it works there, check [WSL localhost networking](https://learn.microsoft.com/windows/wsl/networking) rather than changing PrismSearch to listen on all interfaces.

## Search features

The category tabs use POST. Images, Videos, News, and Shopping show in-page Bing cards. PrismSearch fetches bounded raster thumbnails from allowlisted Bing hosts through the configured search route; the browser does not contact the thumbnail hosts. If a preview is unavailable, the result still links to its source. Provider links use your browser's connection.

Web, Images, Videos, and News load the next results as you scroll. A Load more form still works without JavaScript. Requests are bounded to 20 pages, and duplicate results are not appended. Continuation requests keep the query in a POST body. Web, Images, and News request upstream continuation; Videos paginates the ranked cards returned by Bing’s public video page. Shopping and Maps do not have a verified paging contract. Web ranking combines provider position and agreement with local, field-weighted term scoring. Distinctive terms and exact title phrases get more weight than generic snippet matches. It ranks the current batch of unique results without storing an index or rewriting queries. Identical canonical HTTP and HTTPS results merge, with HTTPS preferred.

Every result link has a local site initial by default. To load real favicons, choose **DuckDuckGo favicons** in **Settings → Appearance**. This sends only public result hostnames to DuckDuckGo through the search route. Icons are loaded by PrismSearch, not by the browser, and unavailable icons keep their initials.

For interactive place maps, enable **Interactive map previews** in Settings. It sends the searched place to Open-Meteo and loads a sandboxed OpenStreetMap frame in your browser. Maps previews are disabled by default and never load on the I2P route.

## Use as a browser search engine

Enable **URL search** under **Settings → Search behavior**. In Zen, add a custom search engine named **PrismSearch** with this search URL:

```text
http://127.0.0.1:8080/search?q=%s
```

Use your instance’s origin if it is different. The template opens the first page of Web results and honors required I2P. The Web search box also uses GET when enabled. Other categories, category changes, infinite scroll, and MCP still use POST. Browser searches put the query in the address bar, where it may be saved in browser history or proxy logs. This setting is off by default.

## Configure

Copy [`examples/default.toml`](examples/default.toml) to `prism.toml` or pass your own path. Open `/settings` over localhost to change providers or other settings without signing in. Search and MCP both use the saved providers. Web changes are saved atomically and take effect immediately, except a listen address change requires a restart. Do not forward `/settings` through a public reverse proxy; use direct localhost access or an SSH tunnel for administration.

| Key | Default | Purpose |
| --- | --- | --- |
| `bind` | `"127.0.0.1:8080"` | Local IP and port to listen on. |
| `sources` | DuckDuckGo, Bing, Startpage, Yahoo | Enabled providers, in preference order for equal scores. Each search can use a subset. |
| `favicon_mode` | `"local"` | `"duckduckgo"` opts into remote favicons; `"local"` uses no network for icons. |
| `theme` | `"default"` | System light/dark, or `"mango"` for an opt-in dark desktop theme. |
| `theme_css` | Unset | Local `.css` file loaded after the built-in theme; relative paths resolve beside the config. |
| `browser_search` | `"post_only"` | Set `"url"` to allow `/search?q=%s` for browser address bars. |
| `result_limit` | `24` | Merged results per search (1–40). |
| `timeout_seconds` | `7` | Deadline per upstream request (1–60 seconds). |
| `concurrent_searches` | `2` | Active searches per process (1–16); excess searches get a busy response instead of queuing. |
| `i2p_proxy` | Unset | HTTP(S) proxy URL for the I2P route. |
| `require_i2p` | `false` | Force all upstream requests through the configured proxy. |
| `weather` | `false` | Enable weather Rich Results for named places using Open-Meteo. |
| `map_previews` | `false` | Enable interactive place previews using Open-Meteo and OpenStreetMap, Direct only. |
| `yacy_port` | `8090` | HTTP port of a local YaCy instance. PrismSearch only connects to `127.0.0.1`, on the Direct route. |

## Optional search sources

- **Wikipedia** adds English encyclopedia results using Wikimedia’s documented API. It needs no API key and is best for reference queries.
- **Brave Search** adds general web results using the [official Search API](https://brave.com/search/api/), with up to ten pages per query. Paste the key in **Settings → Search providers → Brave Search**. Saving takes effect immediately. The key is stored in plaintext in the local config file (written with mode `600`); Settings never displays the saved value. Treat the file as a secret and don’t commit it. If no key is saved there, Brave uses `BRAVE_SEARCH_API_KEY` from the service environment. With the example systemd unit, you can set that in `~/.config/prism-search/search.env` with mode `600` and restart.

- **Marginalia Search** finds smaller, independent sites and blogs via its [documented API](https://about.marginalia-search.com/article/api/). Its shared `public` key is for experimentation and may be rate-limited. Request a free noncommercial key from Marginalia and enter it under **Settings → Search providers → Marginalia Search**, or set `MARGINALIA_API_KEY` in the service environment as a fallback. Saved keys have the same storage and visibility rules as Brave keys.
- **YaCy** searches your own [YaCy](https://yacy.net/) index. Run YaCy separately, keep its HTTP port private and reachable at `127.0.0.1` from PrismSearch, and populate the index in YaCy before searching. For example, run a private YaCy instance and add sites you want indexed using its crawl controls. Set **YaCy → Local port** in PrismSearch if it is not `8090`. PrismSearch requests local-only results and cache-only verification using [YaCy’s JSON interface](https://wiki.yacy.net/index.php/Dev:APIyacysearch). YaCy is skipped on I2P searches; there is no direct fallback.

Enable these providers under **Settings → Search providers** for Web results. Existing provider selections are unchanged. A challenged provider is temporarily paused on the affected route; PrismSearch does not retry or solve its challenge. Other enabled sources can still return results.

## AI Overview

AI Overview is off by default. Choose **Groq** under **Settings → Search behavior → AI Overview** and save a free-plan Groq API key in the **Groq** section. You can also use `GROQ_API_KEY` from the service environment. Like other keys entered in Settings, the saved key is write-only in the UI and stored in the local config with mode `600`.

For a self-hosted model, choose **Local (OpenAI-compatible)** instead. Set **Local API port** and the exact **Model name** served by Ollama, llama.cpp, LM Studio, or another compatible server. PrismSearch uses `http://127.0.0.1:<port>/v1/chat/completions` (port `11434` by default). If the server requires a bearer key, use **Local model authentication** or set `LOCAL_AI_API_KEY`. A model server in another container must be reachable on PrismSearch’s loopback interface. Local mode has a 15-second deadline and no fallback to Groq. Configure your model server to run inference locally if you want to keep queries on the machine.

Both modes use short excerpts from up to four public results on eligible first-page Direct Web searches. Result URLs are not included as fields, and YaCy excerpts are not sent. I2P, API/MCP, and later pages do not call the model. The overview links to the original search results; it does not fetch those pages or guarantee the generated claims are correct. If the API is busy, rate-limited or unavailable, or evidence is insufficient, normal results still appear. PrismSearch never retries a generation automatically. The Groq mode uses `openai/gpt-oss-20b`.

[Groq’s published free limits](https://console.groq.com/docs/rate-limits) for this model are 30 requests/minute, 1,000 requests/day, 8,000 tokens/minute and 200,000 tokens/day. The token caps can be reached before the request caps. Check your account for actual limits and use a free-plan key; PrismSearch cannot identify billable keys. See [Groq’s data controls](https://console.groq.com/docs/your-data) for retention details.

## Rich Results

| Try searching | What you get |
| --- | --- |
| `(12 + 8) / 4` | An editable calculator with a keypad and a button to reuse the result. |
| `10 km to mi` | A converter with a reusable amount field and unit selectors. |
| `timer 5 min` | A countdown you can set, start, pause, and reset without leaving the results. |
| `color #89a1e2` | A color picker with editable hex and live RGB values. |
| `weather in Oslo` | Current conditions, feels-like temperature, humidity, wind, and an interactive hourly temperature chart with a table. Enable weather in **Settings → Search behavior**. Open-Meteo receives the named place; PrismSearch doesn’t guess from your IP. |
| `Ada Lovelace` | A short article introduction and source link when **Wikipedia** is enabled under **Search providers** and the query matches an article title. |
| `serendipity` | Definitions and parts of speech from [Merriam-Webster’s Collegiate Dictionary](https://dictionaryapi.com/products/api-collegiate-dictionary). Add a key under **Settings → Search behavior → Merriam-Webster definitions** or set `MERRIAM_WEBSTER_API_KEY`. |

The calculator, converter, timer, and color picker run locally after the first results load. The regular search still sends the query to enabled sources. Wikipedia summaries and definitions run only on first-page Direct Web searches, not I2P, MCP, or later pages. Adding a dictionary key opts into sending eligible single-word queries to Merriam-Webster. Review its [API terms](https://dictionaryapi.com/info/terms-of-service) before use. The saved key is write-only in Settings. If there’s no match or the service is unavailable, regular results still appear.

Add a detector to `src/rich.rs` to extend the local panels. JavaScript enables the interactive controls; ordinary searches and settings do not require it.

[`examples/mango.toml`](examples/mango.toml) matches the Quickshell/MangoWC setup: graphite surfaces, a blue `#89a1e2` accent, 6 px corners, and a local JetBrains Mono Nerd Font with fallbacks. It does not change your desktop or the app defaults. Override tokens such as `--background`, `--surface`, `--accent`, `--font`, `--radius`, and `--content-width` via `theme_css` or see [`assets/site.css`](assets/site.css) for the full set.

## Search over I2P

Run an I2P router with an HTTP proxy and a clearnet outproxy that supports HTTPS CONNECT. In your PrismSearch config:

```toml
i2p_proxy = "http://127.0.0.1:4444"
require_i2p = true
```

Leave `require_i2p = false` if you want a Direct/I2P selector on the form, defaulting to Direct. A search chosen or forced to use I2P never falls back to Direct. I2P does not make the four providers native `.i2p` services. If the outproxy is unavailable or blocked, the affected sources fail. The app's route applies to searches only, not to pages opened by following a result.

## Privacy and hosting

PrismSearch sends the query to each selected provider but does not forward browser cookies, user agents, or client IP headers. Searches use POST by default so their terms do not appear in the page URL. Optional URL search uses GET with origin-only referrers. PrismSearch sends `Cache-Control: no-store` and writes no search history or request log. Result links carry no referrer, and known campaign parameters are removed. Providers still see the query and the server's or outproxy's IP. A reverse proxy, browser, or provider may keep its own records.

Keep it on loopback for personal use. To use it remotely, put it behind a trusted reverse proxy with TLS, access control, and request limits. Preserve the public `Host` header; avoid logging request bodies. The app has no accounts or built-in TLS for inbound requests and is not meant to be an unauthenticated public search endpoint.

The adapters read public HTML, not a guaranteed API. Markup changes, bot checks, or rate limits can cause a source to fail. PrismSearch shows per-source errors and keeps any results from the other sources. It does not bypass challenges or retry blocked requests.

## Local MCP search

[`examples/prism_mcp.py`](examples/prism_mcp.py) provides the `web_search(query, limit)` stdio tool. Run it with a Python environment containing `mcp` and `httpx`. It sends `POST /api/search` with `{"q":"your search"}` (optionally include an integer `page`) to `127.0.0.1:8080`. The API uses the server's configured sources, result cap, and required I2P route. It does not expose a GET endpoint for queries.

## Troubleshooting

- **The server won’t start.** Check the terminal for errors or use `journalctl --user -u prism-search.service -n 30` for the systemd install. If port 8080 is in use, stop the other process or change `bind` to another loopback port in your TOML file. Update any browser shortcut to match.
- **A source says it’s unavailable.** Public HTML providers can rate-limit, challenge, or change their pages. Other enabled providers can still return results. Try an optional source under **Settings → Search providers** if a provider is consistently unavailable.
- **The browser shortcut returns 405.** Enable **URL search** in PrismSearch and make sure the custom search URL ends with `/search?q=%s`.

### Star history

[![Cumulative GitHub stars for PrismSearch over time](https://api.star-history.com/svg?repos=toasty-dev/PrismSearch&type=Date)](https://www.star-history.com/#toasty-dev/PrismSearch&Date)
