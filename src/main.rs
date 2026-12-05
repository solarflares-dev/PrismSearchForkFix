mod config;
mod cooldown;
mod favicon;
mod knowledge;
mod official;
mod overview;
mod preview;
mod providers;
mod rich;
mod search;
mod settings;
mod view;
mod weather;
mod web_transport;

use std::{
    env,
    error::Error,
    io,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Form, Json, Router,
    extract::{
        DefaultBodyLimit, Query, State,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use config::{AiOverview, BrowserSearch, Config, FaviconMode, api_key_header};
use providers::{Category, Hit, Provider};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use tokio::{
    net::TcpListener,
    sync::{Mutex, RwLock, Semaphore},
};

struct Server {
    app: RwLock<Arc<App>>,
    config_path: PathBuf,
    bind: SocketAddr,
}

struct App {
    config: Config,
    direct: Client,
    i2p: Option<Client>,
    searches: Semaphore,
    brave_key: Option<HeaderValue>,
    overview: Option<overview::Generator>,
    cooldown: Mutex<cooldown::Cooldown>,
}

#[derive(Deserialize)]
struct SearchForm {
    q: String,
    #[serde(default)]
    i2p: bool,
    category: Option<Category>,
    #[serde(default)]
    current_category: Category,
    page: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddressQuery {
    q: String,
    #[serde(default)]
    i2p: bool,
}

#[derive(Deserialize)]
struct ApiQuery {
    q: String,
    page: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverviewQuery {
    q: String,
    sources: Vec<OverviewSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverviewSource {
    title: String,
    url: String,
    snippet: String,
}

#[derive(Serialize)]
struct ApiHit<'a> {
    title: &'a str,
    url: &'a str,
    content: &'a str,
}

#[derive(Serialize, Default)]
struct ApiResponse<'a> {
    results: Vec<ApiHit<'a>>,
    unavailable: Vec<&'static str>,
    error: Option<&'static str>,
}

impl App {
    async fn search(
        &self,
        query: &str,
        i2p: bool,
        category: Category,
        browser_view: bool,
        page: usize,
    ) -> Result<(search::Results, Option<String>), (StatusCode, &'static str)> {
        if query.is_empty() || query.chars().count() > 300 || query.chars().any(char::is_control) {
            return Err((
                StatusCode::BAD_REQUEST,
                "Enter a query between 1 and 300 characters.",
            ));
        }
        if !(1..=search::MAX_PAGE).contains(&page) || (page > 1 && !search::pageable(category)) {
            return Err((
                StatusCode::BAD_REQUEST,
                "This search page is not available.",
            ));
        }
        let i2p = self.config.require_i2p || i2p;
        let client = if i2p {
            self.i2p.as_ref().ok_or((
                StatusCode::BAD_REQUEST,
                "I2P is not configured. No search was sent.",
            ))?
        } else {
            &self.direct
        };
        let _permit = self.searches.try_acquire().map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Search is busy. Try again shortly.",
            )
        })?;
        let widget = async {
            if browser_view
                && page == 1
                && category == Category::Maps
                && self.config.map_previews
                && !i2p
            {
                return weather::map_preview(client, query).await;
            }
            if browser_view && page == 1 && category == Category::Web {
                if let Some(widget) = rich::render(query) {
                    return Some(widget);
                }
                if self.config.weather
                    && let Some(weather) = weather::render(client, query).await
                {
                    return Some(weather);
                }
            }
            None
        };
        let search = search::Query {
            text: query,
            limit: self.config.result_limit,
            category,
            page,
            timeout: Duration::from_secs(self.config.timeout_seconds),
        };
        let (results, widget) =
            tokio::join!(self.results(client, search, i2p, browser_view), widget);
        if browser_view && page == 1 && category == Category::Web && !i2p && widget.is_none() {
            if let Some(top) = results.items.first()
                && let Some(card) = knowledge::render(client, &top.hit).await
            {
                return Ok((results, Some(card)));
            }
            if self.overview.is_some() && results.items.len() >= 2 {
                return Ok((results, Some(overview::request_card(query))));
            }
        }
        Ok((results, widget))
    }

    async fn results(
        &self,
        client: &Client,
        search: search::Query<'_>,
        i2p: bool,
        browser_view: bool,
    ) -> search::Results {
        let (active, paused): (Vec<Provider>, Vec<Provider>) = {
            let cooldown = self.cooldown.lock().await;
            let now = Instant::now();
            self.config
                .sources
                .iter()
                .copied()
                .filter(|provider| provider.supports(search.category))
                .partition(|provider| !cooldown.paused(*provider, i2p, now))
        };
        let backends = search::Backends {
            client,
            brave_key: self.brave_key.as_ref(),
        };
        let mut results = search::run(&backends, &active, search).await;
        if !results.failed.is_empty() {
            let mut cooldown = self.cooldown.lock().await;
            for &(source, error) in &results.failed {
                cooldown.observe(source, i2p, error, Instant::now());
            }
        }
        results.failed.extend(
            paused
                .into_iter()
                .map(|source| (source, "Temporarily paused after a provider block")),
        );
        if browser_view && self.config.favicon_mode == FaviconMode::DuckDuckGo {
            favicon::attach(client, &mut results.items).await;
        }
        results
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let config_path = args.next();
    if config_path.as_deref().is_some_and(|arg| arg == "--help") {
        println!(
            "Usage: prism-search [path/to/config.toml]\nDefault config: ./prism.toml if present"
        );
        return Ok(());
    }
    if args.next().is_some() {
        return Err(io::Error::other("expected one optional config path").into());
    }
    let config = Config::load(config_path.as_deref().map(std::path::Path::new))?;
    let listener = TcpListener::bind(config.bind).await?;
    let path = config_path.map_or_else(|| PathBuf::from("prism.toml"), PathBuf::from);
    let app = application(config, path)?;
    println!("PrismSearch listening on http://{}", listener.local_addr()?);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn build_app(config: Config) -> Result<App, reqwest::Error> {
    let client = || {
        Client::builder()
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .pool_max_idle_per_host(1)
            .timeout(Duration::from_secs(config.timeout_seconds))
            .user_agent("LocalSearch/1.0")
    };
    let i2p = config
        .i2p_proxy
        .as_ref()
        .map(|proxy| {
            client()
                .proxy(reqwest::Proxy::https(proxy.clone())?)
                .build()
        })
        .transpose()?;
    let key = |saved: Option<&str>, variable| {
        saved.and_then(api_key_header).or_else(|| {
            env::var(variable)
                .ok()
                .and_then(|key| api_key_header(key.trim()))
        })
    };
    let brave_key = key(
        config.brave_search_api_key.as_deref(),
        "BRAVE_SEARCH_API_KEY",
    );
    let loopback = (config.ai_overview == AiOverview::Local)
        .then(|| client().https_only(false).build())
        .transpose()?;
    let direct = client().build()?;
    let overview = match config.ai_overview {
        AiOverview::Off => None,
        AiOverview::Groq => key(config.groq_api_key.as_deref(), "GROQ_API_KEY")
            .map(|key| overview::Generator::new(direct.clone(), overview::Target::Groq, Some(key))),
        AiOverview::Local => {
            loopback
                .as_ref()
                .zip(config.local_ai_model.as_ref())
                .map(|(client, model)| {
                    overview::Generator::new(
                        client.clone(),
                        overview::Target::Local {
                            port: config.local_ai_port,
                            model: model.clone(),
                        },
                        key(config.local_ai_api_key.as_deref(), "LOCAL_AI_API_KEY"),
                    )
                })
        }
    };
    Ok(App {
        direct,
        i2p,
        searches: Semaphore::new(config.concurrent_searches),
        brave_key,
        overview,
        cooldown: Mutex::new(cooldown::Cooldown::default()),
        config,
    })
}

fn application(config: Config, config_path: PathBuf) -> Result<Router, reqwest::Error> {
    let bind = config.bind;
    let server = Arc::new(Server {
        app: RwLock::new(Arc::new(build_app(config)?)),
        config_path,
        bind,
    });
    Ok(Router::new()
        .route("/", get(home))
        .route("/search", get(address_bar_search).post(run_search))
        .route("/api/search", post(api_search))
        .route(
            "/api/overview",
            post(api_overview).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/settings", get(settings::show).post(settings::save))
        .route("/rich.js", get(rich_script))
        .route("/overview.js", get(overview_script))
        .route("/scroll.js", get(scroll_script))
        .route("/style.css", get(stylesheet))
        .route("/prism.svg", get(logo))
        .route("/healthz", get(|| async { "ok\n" }))
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(private_headers))
        .with_state(server))
}

async fn home(State(server): State<Arc<Server>>) -> Response {
    let app = server.app.read().await;
    view::Page::new(&app.config).render(StatusCode::OK)
}

async fn address_bar_search(
    State(server): State<Arc<Server>>,
    method: Method,
    headers: HeaderMap,
    query: Result<Query<AddressQuery>, QueryRejection>,
) -> Response {
    let app = Arc::clone(&*server.app.read().await);
    let mut page = view::Page::new(&app.config);
    let url_enabled = app.config.browser_search == BrowserSearch::Url;
    if !url_enabled || method != Method::GET {
        if !url_enabled {
            page.notice = Some("Browser address-bar search is off in Settings.");
        }
        let allow = if url_enabled { "GET, POST" } else { "POST" };
        return (
            [(header::ALLOW, allow)],
            page.render(StatusCode::METHOD_NOT_ALLOWED),
        )
            .into_response();
    }
    if !same_site(&headers)
        || headers
            .get("sec-fetch-mode")
            .is_some_and(|mode| mode != "navigate")
        || headers
            .get("sec-fetch-dest")
            .is_some_and(|dest| dest != "document")
        || headers.contains_key("purpose")
        || headers.contains_key("sec-purpose")
    {
        page.notice = Some("URL searches are available for direct browser navigation only.");
        return page.render(StatusCode::FORBIDDEN);
    }
    let Ok(Query(query)) = query else {
        page.notice = Some("Expected a search query in q.");
        return page.render(StatusCode::BAD_REQUEST);
    };
    page.query = query.q.trim();
    page.i2p |= query.i2p;
    render_search(&app, page).await
}

async fn run_search(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    form: Result<Form<SearchForm>, FormRejection>,
) -> Response {
    let app = Arc::clone(&*server.app.read().await);
    let mut page = view::Page::new(&app.config);
    if !same_site(&headers) {
        page.notice = Some("Cross-origin searches are not accepted.");
        return page.render(StatusCode::FORBIDDEN);
    }
    let Ok(Form(form)) = form else {
        page.notice = Some("Invalid search form.");
        let status = form
            .err()
            .map_or(StatusCode::BAD_REQUEST, |err| err.status());
        return page.render(status);
    };
    page.query = form.q.trim();
    page.i2p = app.config.require_i2p || form.i2p;
    page.category = form.category.unwrap_or(form.current_category);
    page.number = form.page.unwrap_or(1);
    render_search(&app, page).await
}

async fn render_search(app: &App, mut page: view::Page<'_>) -> Response {
    match app
        .search(page.query, page.i2p, page.category, true, page.number)
        .await
    {
        Ok((results, widget)) => {
            page.results = Some(&results);
            page.widget = widget.as_deref();
            let source_count = app
                .config
                .sources
                .iter()
                .filter(|source| source.supports(page.category))
                .count();
            let status = if page.category == Category::Maps && widget.is_some() {
                StatusCode::OK
            } else {
                search_status(&results, source_count)
            };
            page.render(status)
        }
        Err((status, message)) => {
            page.notice = Some(message);
            page.render(status)
        }
    }
}

async fn api_search(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    payload: Result<Json<ApiQuery>, JsonRejection>,
) -> Response {
    let error = |status, message| {
        (
            status,
            Json(ApiResponse {
                error: Some(message),
                ..ApiResponse::default()
            }),
        )
            .into_response()
    };
    if !same_site(&headers) {
        return error(
            StatusCode::FORBIDDEN,
            "Cross-origin searches are not accepted.",
        );
    }
    let Ok(Json(payload)) = payload else {
        return error(
            payload
                .err()
                .map_or(StatusCode::BAD_REQUEST, |err| err.status()),
            "Expected JSON with a search query in q.",
        );
    };
    let app = Arc::clone(&*server.app.read().await);
    let sources = &app.config.sources;
    let results = match app
        .search(
            payload.q.trim(),
            app.config.require_i2p,
            Category::Web,
            false,
            payload.page.unwrap_or(1),
        )
        .await
    {
        Ok((results, _)) => results,
        Err((status, message)) => return error(status, message),
    };
    let status = search_status(&results, sources.len());
    let response = ApiResponse {
        results: results
            .items
            .iter()
            .map(|item| ApiHit {
                title: &item.hit.title,
                url: item.hit.url.as_str(),
                content: &item.hit.snippet,
            })
            .collect(),
        unavailable: results
            .failed
            .iter()
            .map(|(source, _)| source.label())
            .collect(),
        error: (status == StatusCode::BAD_GATEWAY)
            .then_some("No enabled source returned a usable response."),
    };
    (status, Json(response)).into_response()
}

async fn api_overview(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    payload: Result<Json<OverviewQuery>, JsonRejection>,
) -> Response {
    if !same_site(&headers) {
        return (
            StatusCode::FORBIDDEN,
            "Cross-origin requests are not accepted.",
        )
            .into_response();
    }
    let Ok(Json(payload)) = payload else {
        return (
            StatusCode::BAD_REQUEST,
            "Expected JSON with a query and result excerpts.",
        )
            .into_response();
    };
    let app = Arc::clone(&*server.app.read().await);
    let Some(generator) = &app.overview else {
        return (StatusCode::NOT_FOUND, "AI Overview is off in Settings.").into_response();
    };
    let query = payload.q.trim();
    if query.is_empty() || query.chars().count() > 300 || query.chars().any(char::is_control) {
        return (
            StatusCode::BAD_REQUEST,
            "Enter a query between 1 and 300 characters.",
        )
            .into_response();
    }
    let hits: Vec<Hit> = payload
        .sources
        .iter()
        .take(8)
        .filter_map(|source| {
            let title: String = source.title.trim().chars().take(120).collect();
            let snippet: String = source.snippet.trim().chars().take(280).collect();
            if title.is_empty() || snippet.is_empty() {
                return None;
            }
            Some(Hit {
                title,
                url: Url::parse(source.url.trim()).ok()?,
                snippet,
                preview: None,
            })
        })
        .collect();
    if hits.len() < 2 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Not enough result excerpts to generate an overview.",
        )
            .into_response();
    }
    generator.render(query, &hits).await.map_or_else(
        || {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "AI Overview is unavailable. Normal results are still available.",
            )
                .into_response()
        },
        |html| ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response(),
    )
}

const fn search_status(results: &search::Results, source_count: usize) -> StatusCode {
    if source_count != 0 && results.failed.len() == source_count {
        StatusCode::BAD_GATEWAY
    } else {
        StatusCode::OK
    }
}

fn same_site(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site")
        && site != "same-origin"
        && site != "none"
    {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let origin = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"));
    match (
        origin,
        headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok()),
    ) {
        (Some(("https" | "http", authority)), Some(host)) => authority.eq_ignore_ascii_case(host),
        _ => false,
    }
}

async fn stylesheet(State(server): State<Arc<Server>>) -> impl IntoResponse {
    let app = server.app.read().await;
    let mut css = concat!(
        include_str!("../assets/site.css"),
        "\n",
        include_str!("../assets/rich.css"),
        "\n",
        include_str!("../assets/weather.css"),
        "\n",
        include_str!("../assets/settings.css"),
        "\n"
    )
    .to_owned();
    css.push_str(&app.config.custom_css);
    drop(app);
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], css)
}

async fn scroll_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/scroll.js"),
    )
}

async fn rich_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        concat!(
            include_str!("../assets/rich.js"),
            "\n",
            include_str!("../assets/weather.js")
        ),
    )
}

async fn overview_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/overview.js"),
    )
}

async fn logo() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        include_str!("../assets/prism.svg"),
    )
}

async fn private_headers(req: axum::extract::Request, next: Next) -> Response {
    let referrer = if req.method() == Method::GET && req.uri().path() == "/search" {
        "strict-origin"
    } else {
        "same-origin"
    };
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static(referrer));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
        "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self'; img-src 'self' data:; frame-src https://www.openstreetmap.org; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
    ));
    response
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/web.rs");
}
