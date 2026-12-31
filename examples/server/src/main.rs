mod error;
mod fetcher;
mod handlers;
mod resolver;
mod skinrendermc;
mod target;
#[cfg(test)]
mod test_fixtures;
mod translate;
mod worker;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    extract::ConnectInfo,
    http::{header, HeaderMap, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use clap::Parser;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::KeyExtractor;
use tower_governor::{GovernorError, GovernorLayer};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::fetcher::{CacheLimits, GlobalByteBudget, SceneLimits, TextureAccess, TextureFetcher};
use crate::handlers::{
    health_handler, render_get_handler, render_post_handler, render_scene_handler, root_handler,
    AppState,
};
use crate::skinrendermc::{
    littleskin_image_handler, mojang_image_handler, url_image_get_handler, url_image_post_handler,
    url_json_all_handler,
};
use crate::target::{CidrBlock, LocalTextureRoot, NetworkPolicy};
use crate::worker::RenderWorkerPool;

#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about = "High-performance HTTP skin rendering daemon for Eidolon"
)]
struct CliArgs {
    /// Host address to bind
    #[arg(long, default_value = "0.0.0.0", env = "EIDOLON_HOST")]
    host: String,

    /// Port to listen on
    #[arg(short, long, default_value_t = 8080, env = "EIDOLON_PORT")]
    port: u16,

    /// Number of dedicated GPU render worker threads
    #[arg(short, long, default_value_t = 2, env = "EIDOLON_WORKERS")]
    workers: usize,

    /// Maximum pending render queue capacity
    #[arg(long, default_value_t = 256, env = "EIDOLON_QUEUE_CAPACITY")]
    queue_capacity: usize,

    /// Maximum in-memory texture cache entries
    #[arg(long, default_value_t = 2048, env = "EIDOLON_CACHE_ENTRIES")]
    cache_entries: u64,

    /// Maximum memory for cached textures in MB
    #[arg(long, default_value_t = 256, env = "EIDOLON_CACHE_MAX_MB")]
    cache_max_mb: u64,

    /// Texture cache time-to-live in seconds
    #[arg(long, default_value_t = 3600, env = "EIDOLON_CACHE_TTL")]
    cache_ttl: u64,

    /// Maximum concurrent texture downloads across all requests
    #[arg(long, default_value_t = fetcher::DEFAULT_MAX_DOWNLOADS, env = "EIDOLON_MAX_DOWNLOADS")]
    max_downloads: NonZeroUsize,

    /// Maximum concurrent texture downloads for a single scene
    #[arg(
        long,
        default_value_t = SceneLimits::default().concurrent_downloads,
        env = "EIDOLON_SCENE_DOWNLOADS"
    )]
    scene_downloads: NonZeroUsize,

    /// Maximum combined size of a scene's textures in MB
    #[arg(long, default_value_t = SceneLimits::default().max_mb, env = "EIDOLON_SCENE_MAX_MB")]
    scene_max_mb: NonZeroUsize,

    /// Global budget over in-flight texture bytes across all requests, in MB
    #[arg(long, default_value_t = NonZeroUsize::new(512).unwrap(), env = "EIDOLON_MAX_TOTAL_TEXTURE_MB")]
    max_total_texture_mb: NonZeroUsize,

    /// Maximum HTTP request body size in bytes (must fit the largest data-URI texture)
    #[arg(long, default_value_t = 16 * 1024 * 1024, env = "EIDOLON_MAX_BODY_BYTES")]
    max_body_bytes: usize,

    /// Directory local texture paths may be read from; local paths are rejected when unset
    #[arg(long, value_name = "DIR", env = "EIDOLON_TEXTURE_DIR")]
    texture_dir: Option<PathBuf>,

    /// Non-public addresses texture URLs may point to, as comma-separated IPs or CIDR blocks
    #[arg(
        long,
        value_name = "CIDR",
        value_delimiter = ',',
        env = "EIDOLON_ALLOWED_NETWORKS"
    )]
    allowed_networks: Vec<CidrBlock>,

    /// Bearer API keys accepted by render routes, as comma-separated values; unset disables auth
    #[arg(
        long,
        value_name = "KEY",
        value_delimiter = ',',
        env = "EIDOLON_API_KEYS"
    )]
    api_keys: Vec<String>,

    /// Requests replenished per second per IP/key (0 disables rate limiting)
    #[arg(long, default_value_t = 0, env = "EIDOLON_RATE_LIMIT_PER_SECOND")]
    rate_limit_per_second: u64,

    /// Maximum burst per IP/key before requests are rejected
    #[arg(long, default_value_t = 30, env = "EIDOLON_RATE_LIMIT_BURST")]
    rate_limit_burst: u32,

    /// Allowed CORS origins, comma-separated; unset allows any origin
    #[arg(
        long,
        value_name = "ORIGIN",
        value_delimiter = ',',
        env = "EIDOLON_CORS_ORIGINS"
    )]
    cors_origins: Vec<String>,
}

/// Non-secret deployment settings that shape the router.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub rate_limit_per_second: u64,
    pub rate_limit_burst: u32,
    pub cors_origins: Option<Vec<String>>,
    pub max_body_bytes: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            rate_limit_per_second: 0,
            rate_limit_burst: 30,
            cors_origins: None,
            max_body_bytes: 16 * 1024 * 1024,
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "eidolon_server=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let args = CliArgs::parse();

    info!(
        "Starting Eidolon HTTP Server on {}:{} with {} render worker(s)",
        args.host, args.port, args.workers
    );

    let local_root = match &args.texture_dir {
        Some(dir) => Some(
            LocalTextureRoot::new(dir)
                .map_err(|e| format!("Cannot use texture directory '{}': {e}", dir.display()))?,
        ),
        None => None,
    };
    let access = TextureAccess {
        networks: NetworkPolicy::new(args.allowed_networks),
        local_root,
    };
    let cache = CacheLimits {
        max_entries: args.cache_entries,
        max_bytes: args.cache_max_mb.saturating_mul(1024 * 1024),
        ttl: Duration::from_secs(args.cache_ttl),
    };
    let fetcher = TextureFetcher::new(cache, access);
    let worker_pool = RenderWorkerPool::new(args.workers.max(1), args.queue_capacity.max(1));

    let api_keys = if args.api_keys.is_empty() {
        None
    } else {
        Some(Arc::new(args.api_keys.into_iter().collect::<HashSet<_>>()))
    };

    let state = Arc::new(AppState {
        fetcher: fetcher.with_max_downloads(args.max_downloads),
        worker_pool,
        scene_limits: SceneLimits {
            concurrent_downloads: args.scene_downloads,
            max_mb: args.scene_max_mb,
        },
        byte_budget: GlobalByteBudget::new(args.max_total_texture_mb),
        api_keys: api_keys.clone(),
        start_time: Instant::now(),
    });

    let config = ServerConfig {
        rate_limit_per_second: args.rate_limit_per_second,
        rate_limit_burst: args.rate_limit_burst,
        cors_origins: (!args.cors_origins.is_empty()).then_some(args.cors_origins.clone()),
        max_body_bytes: args.max_body_bytes,
    };

    let app = create_app(state, config);

    let bind_addr = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    info!(
        "Eidolon HTTP server ready and listening on http://{}",
        bind_addr
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    info!("Eidolon HTTP server gracefully stopped");
    Ok(())
}

/// Require a valid `Authorization: Bearer <key>` when API keys are configured; otherwise pass.
async fn require_api_key(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, crate::error::AppError> {
    if let Some(keys) = &state.api_keys {
        let authorized = bearer_token(request.headers())
            .map(|token| keys.contains(token))
            .unwrap_or(false);
        if !authorized {
            return Err(crate::error::AppError::Unauthorized(
                "Missing or invalid API key".to_string(),
            ));
        }
    }
    Ok(next.run(request).await)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

/// Rate-limit key: the presented API key when configured, otherwise the peer IP.
#[derive(Clone)]
struct RateLimitKeyExtractor {
    api_keys: Option<Arc<HashSet<String>>>,
}

impl RateLimitKeyExtractor {
    fn new(api_keys: Option<Arc<HashSet<String>>>) -> Self {
        Self { api_keys }
    }
}

impl KeyExtractor for RateLimitKeyExtractor {
    type Key = String;

    fn extract<T>(&self, request: &Request<T>) -> Result<Self::Key, GovernorError> {
        if let Some(keys) = &self.api_keys {
            if let Some(token) = bearer_token(request.headers()) {
                // Only a valid key gets its own bucket; an invalid token falls through to the
                // peer IP, so swapping tokens cannot bypass the per-IP limit.
                if keys.contains(token) {
                    return Ok(format!("key:{token}"));
                }
            }
        }
        if let Some(ip) = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
        {
            return Ok(format!("ip:{ip}"));
        }
        Err(GovernorError::UnableToExtractKey)
    }
}

/// `DefaultBodyLimit` rejects oversized bodies with a plain-text 413; rewrite it to the uniform
/// JSON error body so every entry point reports the same shape.
async fn payload_too_large_json(
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    let response = next.run(request).await;
    if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
        let body = axum::Json(serde_json::json!({
            "error": {
                "code": "payload_too_large",
                "message": "request body too large",
            }
        }));
        return (StatusCode::PAYLOAD_TOO_LARGE, body).into_response();
    }
    response
}

fn rate_limit_response(_: GovernorError) -> Response<axum::body::Body> {
    (
        StatusCode::TOO_MANY_REQUESTS,
        axum::Json(serde_json::json!({
            "error": {
                "code": "rate_limited",
                "message": "Too many requests, please retry later",
            }
        })),
    )
        .into_response()
}

pub fn create_app(state: Arc<AppState>, config: ServerConfig) -> Router {
    let cors = match &config.cors_origins {
        Some(origins) if !origins.is_empty() => CorsLayer::new()
            .allow_origin(AllowOrigin::list(
                origins
                    .iter()
                    .filter_map(|origin| origin.parse::<HeaderValue>().ok()),
            ))
            .allow_methods(Any)
            .allow_headers(Any),
        _ => CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any),
    };

    let render_routes = Router::new()
        .route("/render", get(render_get_handler).post(render_post_handler))
        .route("/scene/render", post(render_scene_handler))
        .route(
            "/url/image/{view}",
            get(url_image_get_handler).post(url_image_post_handler),
        )
        .route("/url/json/all", get(url_json_all_handler))
        .route("/mojang/image/{view}", get(mojang_image_handler))
        .route("/littleskin/image/{view}", get(littleskin_image_handler))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_api_key,
        ));

    let mut app = Router::new()
        .route("/", get(root_handler))
        .route("/health", get(health_handler))
        .merge(render_routes)
        .layer(axum::extract::DefaultBodyLimit::max(config.max_body_bytes))
        // `DefaultBodyLimit` rejects oversized bodies with a plain-text 413; convert it to the
        // uniform JSON error body so every entry point reports the same shape.
        .layer(middleware::from_fn(payload_too_large_json))
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    if config.rate_limit_per_second > 0 {
        let mut builder = GovernorConfigBuilder::default()
            .const_per_second(config.rate_limit_per_second)
            .const_burst_size(config.rate_limit_burst);
        let governor_config = builder
            .key_extractor(RateLimitKeyExtractor::new(state.api_keys.clone()))
            .finish()
            .expect("valid rate limit configuration");
        app = app.layer(GovernorLayer::new(governor_config).error_handler(rate_limit_response));
    }

    app.with_state(state)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("Failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::TEST_CACHE;
    use crate::test_fixtures::{encode_png, wrap_ico, SKINRENDERMC_DIMENSIONS};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind ephemeral test port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });
        base
    }

    fn test_state(workers: usize) -> Arc<AppState> {
        Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, TextureAccess::default()),
            worker_pool: RenderWorkerPool::new(workers, 10),
            scene_limits: SceneLimits::default(),
            byte_budget: GlobalByteBudget::new(NonZeroUsize::new(512).unwrap()),
            api_keys: None,
            start_time: Instant::now(),
        })
    }

    /// A minimal, valid single-character [`SceneSpec`] body.
    fn spec_json(texture: &str) -> serde_json::Value {
        json!({
            "viewport": { "width": 64, "height": 64 },
            "characters": [character_json(texture)]
        })
    }

    fn character_json(texture: &str) -> serde_json::Value {
        json!({
            "texture": texture,
            "skinType": "classic",
            "animation": "idle",
            "loopMode": "loop",
            "visibility": {
                "head": { "inner": true, "outer": true },
                "body": { "inner": true, "outer": true },
                "rightArm": { "inner": true, "outer": true },
                "leftArm": { "inner": true, "outer": true },
                "rightLeg": { "inner": true, "outer": true },
                "leftLeg": { "inner": true, "outer": true }
            },
            "position": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0]
        })
    }

    /// Texture host that serves `body` after `delay` and counts its requests.
    struct TextureHost {
        url: String,
        requests: Arc<AtomicUsize>,
        peak: Arc<AtomicUsize>,
    }

    impl TextureHost {
        async fn start(body: Vec<u8>, delay: Duration) -> Self {
            let body = axum::body::Bytes::from(body);
            let requests = Arc::new(AtomicUsize::new(0));
            let active = Arc::new(AtomicUsize::new(0));
            let peak = Arc::new(AtomicUsize::new(0));
            let (request_count, peak_count) = (requests.clone(), peak.clone());
            let handler = get(move || async move {
                request_count.fetch_add(1, Ordering::SeqCst);
                let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak_count.fetch_max(now_active, Ordering::SeqCst);
                tokio::time::sleep(delay).await;
                active.fetch_sub(1, Ordering::SeqCst);
                body.clone()
            });
            Self {
                url: serve(Router::new().route("/{texture}", handler)).await,
                requests,
                peak,
            }
        }

        /// Scene of 64 characters whose `slots` all have a URL of their own.
        fn full_scene(&self, name: &str, slots: &[&str]) -> String {
            let characters: Vec<_> = (0..64)
                .map(|i| {
                    let mut character = character_json("");
                    for slot in slots {
                        let url = format!("{}/{name}-{i}-{slot}", self.url);
                        if *slot == "skin" {
                            character["texture"] = json!(url);
                        } else if *slot == "cape" {
                            character["backEquipment"] = json!({ "texture": url, "kind": "cape" });
                        } else if *slot == "elytra" {
                            character["backEquipment"] =
                                json!({ "texture": url, "kind": "elytra" });
                        }
                    }
                    character
                })
                .collect();
            json!({ "viewport": { "width": 64, "height": 64 }, "characters": characters })
                .to_string()
        }
    }

    /// Server without render workers that may load textures from 127.0.0.1. A request whose
    /// textures were all fetched ends in 503.
    async fn serve_without_workers(max_downloads: usize, scene_limits: SceneLimits) -> String {
        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        let state = Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, access)
                .with_max_downloads(NonZeroUsize::new(max_downloads).unwrap()),
            worker_pool: RenderWorkerPool::new(0, 10),
            scene_limits,
            byte_budget: GlobalByteBudget::new(NonZeroUsize::new(512).unwrap()),
            api_keys: None,
            start_time: Instant::now(),
        });
        serve(create_app(state, ServerConfig::default())).await
    }

    async fn post_scene(base: String, body: String) -> reqwest::Response {
        reqwest::Client::new()
            .post(format!("{base}/scene/render"))
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap()
    }

    fn scene_limits(concurrent_downloads: usize, max_mb: usize) -> SceneLimits {
        SceneLimits {
            concurrent_downloads: NonZeroUsize::new(concurrent_downloads).unwrap(),
            max_mb: NonZeroUsize::new(max_mb).unwrap(),
        }
    }

    #[tokio::test]
    async fn test_texture_downloads_share_a_global_limit() {
        let host = TextureHost::start(b"texture".to_vec(), Duration::from_millis(50)).await;
        let base = serve_without_workers(20, scene_limits(6, 64)).await;
        let slots = ["skin", "cape"];

        let response = post_scene(base.clone(), host.full_scene("alone", &slots)).await;
        assert_eq!(response.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(host.requests.load(Ordering::SeqCst), 64 * slots.len());
        assert_eq!(host.peak.load(Ordering::SeqCst), 6);

        let mut requests = tokio::task::JoinSet::new();
        for i in 0..6 {
            let body = host.full_scene(&format!("scene{i}"), &["skin"]);
            requests.spawn(post_scene(base.clone(), body));
        }
        for i in 0..40 {
            let url = format!("{base}/render?texture={}/single-{i}", host.url);
            requests.spawn(async move { reqwest::get(url).await.unwrap() });
        }
        while let Some(response) = requests.join_next().await {
            assert_eq!(
                response.unwrap().status(),
                reqwest::StatusCode::SERVICE_UNAVAILABLE
            );
        }
        assert_eq!(host.peak.load(Ordering::SeqCst), 20);
    }

    #[tokio::test]
    async fn test_scene_stops_fetching_once_over_the_size_limit() {
        let texture = vec![0; 10 * 1024 * 1024];
        let host = TextureHost::start(texture, Duration::ZERO).await;
        let base = serve_without_workers(20, scene_limits(3, 45)).await;

        let response = post_scene(base, host.full_scene("large", &["skin"])).await;
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let requests = host.requests.load(Ordering::SeqCst);
        assert!((5..=7).contains(&requests), "{requests} textures requested");

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(host.requests.load(Ordering::SeqCst), requests);
    }

    #[test]
    fn test_cli_parses_cache_limits() {
        let args = CliArgs::try_parse_from(["eidolon-server"]).unwrap();
        assert_eq!((args.cache_entries, args.cache_max_mb), (2048, 256));
        let args = CliArgs::try_parse_from(["eidolon-server", "--cache-max-mb", "64"]).unwrap();
        assert_eq!(args.cache_max_mb, 64);
    }

    #[test]
    fn test_cli_parses_texture_access_options() {
        let args = CliArgs::try_parse_from([
            "eidolon-server",
            "--texture-dir",
            "/srv/skins",
            "--allowed-networks",
            "192.168.1.0/24,fd00::/8",
        ])
        .unwrap();
        assert_eq!(args.texture_dir, Some(PathBuf::from("/srv/skins")));
        assert_eq!(args.allowed_networks.len(), 2);

        assert!(
            CliArgs::try_parse_from(["eidolon-server", "--allowed-networks", "intranet"]).is_err()
        );
    }

    #[test]
    fn test_cli_parses_download_limits() {
        let parse = |args: &[&str]| CliArgs::try_parse_from([&["eidolon-server"], args].concat());
        let limits = |args: CliArgs| {
            let downloads = (args.max_downloads.get(), args.scene_downloads.get());
            (downloads, args.scene_max_mb.get())
        };
        assert_eq!(limits(parse(&[]).unwrap()), ((32, 8), 64));

        let args = [
            "--max-downloads=100",
            "--scene-downloads=20",
            "--scene-max-mb=128",
        ];
        assert_eq!(limits(parse(&args).unwrap()), ((100, 20), 128));

        for option in [
            "--max-downloads=0",
            "--scene-downloads=0",
            "--scene-max-mb=0",
        ] {
            assert!(parse(&[option]).is_err(), "{option}");
        }
    }

    #[test]
    fn test_cli_parses_security_options() {
        let args = CliArgs::try_parse_from([
            "eidolon-server",
            "--api-keys",
            "a,b",
            "--cors-origins",
            "https://a.example,https://b.example",
            "--rate-limit-per-second",
            "5",
            "--rate-limit-burst",
            "10",
            "--max-total-texture-mb",
            "128",
        ])
        .unwrap();
        assert_eq!(args.api_keys, vec!["a", "b"]);
        assert_eq!(
            args.cors_origins,
            vec!["https://a.example", "https://b.example"]
        );
        assert_eq!(args.rate_limit_per_second, 5);
        assert_eq!(args.rate_limit_burst, 10);
        assert_eq!(args.max_total_texture_mb.get(), 128);
    }

    #[tokio::test]
    async fn test_http_api_endpoints() {
        let state = test_state(0);
        let app = create_app(state, ServerConfig::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind ephemeral test port");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // GET /
        let res = client.get(format!("http://{addr}/")).send().await.unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(body["status"], 200);
        assert_eq!(body["msg"], "SkinRenderMC");

        // GET /health without render workers reports 503 (issue #50)
        let res = client
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);

        // GET /render missing texture
        let res = client
            .get(format!("http://{addr}/render"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // GET /render invalid enum -> 400
        let res = client
            .get(format!("http://{addr}/render?texture=a&skinType=wide"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // POST /render with unknown field -> 400 (deny_unknown_fields)
        let res = client
            .post(format!("http://{addr}/render"))
            .header("Content-Type", "application/json")
            .body(json!({ "bogus": true }).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // POST /scene/render empty characters -> 400
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body(r#"{"viewport":{"width":64,"height":64},"characters":[]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // POST /scene/render invalid skinType -> 400
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body(
                json!({
                    "viewport": { "width": 64, "height": 64 },
                    "characters": [{
                        "texture": "a", "skinType": "wide", "animation": "idle", "loopMode": "loop",
                        "visibility": { "head": {"inner":true,"outer":true}, "body": {"inner":true,"outer":true}, "rightArm": {"inner":true,"outer":true}, "leftArm": {"inner":true,"outer":true}, "rightLeg": {"inner":true,"outer":true}, "leftLeg": {"inner":true,"outer":true} },
                        "position": [0,0,0], "rotation": [0,0,0]
                    }]
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // GET /mojang/image/front without name -> 400
        let res = client
            .get(format!("http://{addr}/mojang/image/front"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_extractor_rejections_use_json_error_body() {
        let state = test_state(0);
        let app = create_app(state, ServerConfig::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind server listener");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // A query value that cannot deserialize into `RenderQuery` (u32 field).
        let res = client
            .get(format!("http://{addr}/render?texture=a&width=abc"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], "bad_request");
        assert!(body["error"]["message"].is_string());
        assert!(body.get("error").is_some(), "legacy error field leaked");

        // A syntactically invalid JSON body for the scene endpoint.
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body("{invalid-json}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], "bad_request");
        assert!(body["error"]["message"].is_string());
        assert!(body.get("error").is_some(), "legacy error field leaked");
    }

    #[tokio::test]
    async fn test_api_key_enforcement_switches_on_and_off() {
        let base = serve(create_app(test_state(0), ServerConfig::default())).await;
        let client = reqwest::Client::new();

        // No key configured: an unauthenticated request reaches the handler, which rejects the
        // unsupported texture target with 400 — not 401.
        let res = client
            .get(format!("{base}/render?texture=a"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // With a key configured, the same request is rejected before reaching the handler.
        let mut state = test_state(0);
        Arc::get_mut(&mut state).unwrap().api_keys =
            Some(Arc::new(["secret".to_string()].into_iter().collect()));
        let app = create_app(state, ServerConfig::default());
        let base = serve(app).await;

        let res = client
            .get(format!("{base}/render?texture=a"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], "unauthorized");

        // A valid bearer key passes the middleware and reaches the handler (400, bad target).
        let res = client
            .get(format!("{base}/render?texture=a"))
            .header("Authorization", "Bearer secret")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_rate_limiting_rejects_after_burst() {
        let config = ServerConfig {
            rate_limit_per_second: 1,
            rate_limit_burst: 2,
            ..ServerConfig::default()
        };
        let base = serve(create_app(test_state(0), config)).await;
        let client = reqwest::Client::new();

        // The first two requests fit the burst; the third is rejected.
        let statuses = [
            client.get(format!("{base}/render?texture=a")).send().await,
            client.get(format!("{base}/render?texture=a")).send().await,
            client.get(format!("{base}/render?texture=a")).send().await,
        ];
        let first = statuses[0].as_ref().unwrap().status();
        assert_eq!(
            first,
            reqwest::StatusCode::BAD_REQUEST,
            "texture 'a' is unsupported"
        );
        let third = statuses[2].as_ref().unwrap().status();
        assert_eq!(third, reqwest::StatusCode::TOO_MANY_REQUESTS);
    }

    /// 8x8192 grayscale PNG: tiny on disk, huge as decoded RGBA.
    fn amplification_png_fixture() -> Vec<u8> {
        encode_png(&image::DynamicImage::new_luma8(8, 8192))
    }

    async fn fixture_bytes(bytes: Vec<u8>) -> axum::response::Response {
        use axum::response::IntoResponse;
        (
            [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response()
    }

    #[tokio::test]
    async fn test_render_rejects_texture_amplification_attacks() {
        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        let fixture_app = Router::new()
            .route(
                "/skin-ico",
                get(|| async {
                    fixture_bytes(wrap_ico(&encode_png(&image::DynamicImage::new_rgba8(
                        64, 64,
                    ))))
                    .await
                }),
            )
            .route(
                "/skin-amp",
                get(|| async { fixture_bytes(amplification_png_fixture()).await }),
            )
            .route(
                "/skin-ok",
                get(|| async {
                    fixture_bytes(encode_png(&image::DynamicImage::new_rgba8(64, 64))).await
                }),
            );
        let fixture_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fixture listener");
        let fixture_addr = fixture_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(fixture_listener, fixture_app).await;
        });

        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        let state = Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, access),
            worker_pool: RenderWorkerPool::new(1, 10),
            scene_limits: SceneLimits::default(),
            byte_budget: GlobalByteBudget::new(NonZeroUsize::new(512).unwrap()),
            api_keys: None,
            start_time: Instant::now(),
        });
        let app = create_app(state, ServerConfig::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind server listener");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let ok_url = format!("http://{fixture_addr}/skin-ok");
        for path in ["skin-ico", "skin-amp"] {
            let url = format!("http://{fixture_addr}/{path}");
            for endpoint in ["/render", "/scene/render"] {
                let res = client
                    .post(format!("http://{addr}{endpoint}"))
                    .header("Content-Type", "application/json")
                    .body(spec_json(&url).to_string())
                    .send()
                    .await
                    .unwrap();
                assert_eq!(
                    res.status(),
                    reqwest::StatusCode::BAD_REQUEST,
                    "POST {endpoint} with {path} should fail decode with 400"
                );
            }
        }
        // A valid skin still renders.
        let res = client
            .post(format!("http://{addr}/render"))
            .header("Content-Type", "application/json")
            .body(spec_json(&ok_url).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_post_renders_are_not_publicly_cacheable() {
        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        let fixture_app = Router::new().route(
            "/skin-ok",
            get(|| async {
                fixture_bytes(encode_png(&image::DynamicImage::new_rgba8(64, 64))).await
            }),
        );
        let fixture_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fixture listener");
        let fixture_addr = fixture_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(fixture_listener, fixture_app).await;
        });

        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        let state = Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, access),
            worker_pool: RenderWorkerPool::new(1, 10),
            scene_limits: SceneLimits::default(),
            byte_budget: GlobalByteBudget::new(NonZeroUsize::new(512).unwrap()),
            api_keys: None,
            start_time: Instant::now(),
        });
        let app = create_app(state, ServerConfig::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind server listener");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let skin_url = format!("http://{fixture_addr}/skin-ok");

        for endpoint in ["/render", "/scene/render"] {
            let res = client
                .post(format!("http://{addr}{endpoint}"))
                .header("Content-Type", "application/json")
                .body(spec_json(&skin_url).to_string())
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), reqwest::StatusCode::OK, "POST {endpoint}");
            let cache_control = res
                .headers()
                .get(reqwest::header::CACHE_CONTROL)
                .expect("POST response must carry Cache-Control")
                .to_str()
                .unwrap();
            assert!(
                !cache_control.contains("public"),
                "POST {endpoint} must not be publicly cacheable, got: {cache_control}"
            );
        }

        let res = client
            .get(format!("http://{addr}/render?texture={skin_url}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK, "GET /render");
        let cache_control = res
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .expect("GET response must carry Cache-Control")
            .to_str()
            .unwrap();
        assert_eq!(cache_control, "public, max-age=86400", "GET /render");
    }

    /// Identity provider for the Mojang/LittleSkin routes: `name` selects a profile index.
    fn profile_fixture() -> Router {
        use axum::extract::Path;
        use base64::Engine;

        let lookup = get(|Path(name): Path<String>| async move {
            let index = name.parse::<usize>().unwrap_or(0);
            serde_json::json!({ "id": format!("{index:032x}"), "name": "Player" }).to_string()
        });
        let session = get(|Path(id): Path<String>| async move {
            let index = usize::from_str_radix(&id, 16).unwrap_or(0);
            let textures = serde_json::json!({
                "textures": { "SKIN": { "url": format!("http://127.0.0.1:1/skin-{index}.png") } }
            });
            let value = base64::engine::general_purpose::STANDARD.encode(textures.to_string());
            serde_json::json!({ "properties": [{ "name": "textures", "value": value }] })
                .to_string()
        });
        Router::new()
            .route("/users/profiles/minecraft/{name}", lookup.clone())
            .route("/session/minecraft/profile/{id}", session.clone())
            .route("/api/users/profiles/minecraft/{name}", lookup)
            .route("/sessionserver/session/minecraft/profile/{id}", session)
    }

    #[tokio::test]
    async fn test_mojang_splits_name_from_numeric_render_params() {
        // Issue #49: numeric render parameters must parse before the name is looked up. A numeric
        // name plus numeric render parameters is a valid query; the request reaches the profile
        // lookup (and then fails on the disallowed texture address, not on query parsing).
        let profile_host = serve(profile_fixture()).await;
        let mut state = test_state(0);
        Arc::get_mut(&mut state).unwrap().fetcher =
            TextureFetcher::new(TEST_CACHE, TextureAccess::default())
                .with_profile_api_base(&profile_host);
        let app = create_app(state, ServerConfig::default());
        let base = serve(app).await;
        let client = reqwest::Client::new();

        let res = client
            .get(format!(
                "{base}/mojang/image/front?name=0&definition=2.5&camYaw=45.5"
            ))
            .send()
            .await
            .unwrap();
        // The profile resolves; the skin URL points at 127.0.0.1 which the default network policy
        // disallows, so the request fails with 400 (disallowed address) — not a query parse error.
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], "bad_request");
    }

    #[tokio::test]
    async fn test_skinrendermc_http_png_and_embedded_image_sizes() {
        use base64::{engine::general_purpose::STANDARD, Engine};

        async fn response_bytes(request: reqwest::RequestBuilder) -> axum::body::Bytes {
            request
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .bytes()
                .await
                .unwrap()
        }

        fn dimensions(png: &[u8]) -> (u32, u32) {
            image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png)
                .into_dimensions()
                .expect("valid PNG header")
        }

        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        let base = serve(create_app(test_state(1), ServerConfig::default())).await;
        let client = reqwest::Client::new();
        let skin = encode_png(&image::DynamicImage::new_rgba8(64, 64));
        let uri = format!("data:image/png;base64,{}", STANDARD.encode(skin));
        for &(definition, width, height) in SKINRENDERMC_DIMENSIONS {
            let definition = definition.to_string();
            let query = serde_urlencoded::to_string([
                ("skinUrl", uri.as_str()),
                ("definition", definition.as_str()),
            ])
            .unwrap();
            let get = |path: &str| response_bytes(client.get(format!("{base}/url/{path}?{query}")));
            let json = get("json/all").await;
            let all: serde_json::Value = serde_json::from_slice(&json).unwrap();
            for (view, expected) in [
                ("front", (width, height)),
                ("back", (width, height)),
                ("both", (2 * width, height)),
            ] {
                let png = get(&format!("image/{view}")).await;
                let embedded = STANDARD
                    .decode(all[format!("{view}_b64")].as_str().unwrap())
                    .unwrap();
                for (source, bytes) in [("PNG", &png[..]), ("JSON", &embedded[..])] {
                    assert_eq!(
                        dimensions(bytes),
                        expected,
                        "{source} {view} at {definition}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn test_form_body_is_not_concatenated_into_a_uri() {
        use base64::Engine;
        // Issue #77: a large data URI submitted as a form body must not fail with "uri too long".
        // Random noise compresses poorly, so its base64 exceeds the historical 64 KiB URI limit
        // while staying under the 10 MB image cap.
        let mut noise = image::RgbaImage::new(512, 512);
        for (index, pixel) in noise.pixels_mut().enumerate() {
            let value = (index as u32).wrapping_mul(2_654_435_761) ^ (index as u32 >> 13);
            *pixel = image::Rgba([value as u8, (value >> 8) as u8, (value >> 16) as u8, 255]);
        }
        let skin = encode_png(&image::DynamicImage::ImageRgba8(noise));
        let payload = base64::engine::general_purpose::STANDARD.encode(&skin);
        assert!(payload.len() > 64 * 1024, "fixture must exceed 64 KiB");
        let data_uri = format!("data:image/png;base64,{payload}");

        let state = test_state(0);
        let app = create_app(state, ServerConfig::default());
        let base = serve(app).await;
        let client = reqwest::Client::new();

        let body = serde_urlencoded::to_string([("skinUrl", data_uri.as_str())]).unwrap();
        let res = client
            .post(format!("{base}/url/image/front"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .unwrap();
        // Without render workers, a request whose texture was fetched ends in 503 — not a 400
        // "uri too long".
        assert_eq!(res.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);

        // Malformed form bodies still return 400.
        let res = client
            .post(format!("{base}/url/image/front"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body("%ZZ%invalid")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
    }
}
