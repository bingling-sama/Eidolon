mod error;
mod fetcher;
mod handlers;
mod model;
mod target;
#[cfg(test)]
mod test_fixtures;
mod worker;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    routing::{get, post},
    Router,
};
use clap::Parser;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::fetcher::{CacheLimits, TextureAccess, TextureFetcher};
use crate::handlers::{
    health_handler, littleskin_image_handler, mojang_image_handler, render_get_handler,
    render_post_handler, render_scene_handler, root_handler, url_image_get_handler,
    url_image_post_handler, url_json_all_handler, AppState, SceneLimits,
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

    let state = Arc::new(AppState {
        fetcher: fetcher.with_max_downloads(args.max_downloads),
        worker_pool,
        scene_limits: SceneLimits {
            concurrent_downloads: args.scene_downloads,
            max_mb: args.scene_max_mb,
        },
        start_time: Instant::now(),
    });

    let app = create_app(state);

    let bind_addr = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    info!(
        "Eidolon HTTP server ready and listening on http://{}",
        bind_addr
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    info!("Eidolon HTTP server gracefully stopped");
    Ok(())
}

pub fn create_app(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/", get(root_handler))
        .route("/health", get(health_handler))
        .route("/render", get(render_get_handler).post(render_post_handler))
        .route("/scene/render", post(render_scene_handler))
        .route(
            "/url/image/{view}",
            get(url_image_get_handler).post(url_image_post_handler),
        )
        .route("/url/json/all", get(url_json_all_handler))
        .route("/mojang/image/{view}", get(mojang_image_handler))
        .route("/littleskin/image/{view}", get(littleskin_image_handler))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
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
    use crate::test_fixtures::{encode_png, wrap_ico};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind ephemeral test port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        base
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
                body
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
                    let textures = slots.iter().map(|slot| {
                        let url = format!("{}/{name}-{i}-{slot}", self.url);
                        (slot.to_string(), serde_json::Value::from(url))
                    });
                    serde_json::Value::Object(textures.collect())
                })
                .collect();
            serde_json::json!({ "characters": characters }).to_string()
        }
    }

    /// Server without render workers that may load textures from 127.0.0.1. A request whose
    /// textures were all fetched ends in 503.
    async fn serve_without_workers(max_downloads: usize, scene_limits: SceneLimits) -> String {
        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        serve(create_app(Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, access)
                .with_max_downloads(NonZeroUsize::new(max_downloads).unwrap()),
            worker_pool: RenderWorkerPool::new(0, 10),
            scene_limits,
            start_time: Instant::now(),
        })))
        .await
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
        let slots = ["skin", "cape", "elytra"];

        // A single scene stays below the limit, however many textures it has.
        let response = post_scene(base.clone(), host.full_scene("alone", &slots)).await;
        assert_eq!(response.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(host.requests.load(Ordering::SeqCst), 64 * slots.len());
        assert_eq!(host.peak.load(Ordering::SeqCst), 6);

        // Scenes and single renders together do not exceed it either.
        let mut requests = tokio::task::JoinSet::new();
        for i in 0..6 {
            let body = host.full_scene(&format!("scene{i}"), &["skin"]);
            requests.spawn(post_scene(base.clone(), body));
        }
        for i in 0..40 {
            let url = format!("{base}/render?skinUrl={}/single-{i}", host.url);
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
        // The fifth texture exceeds 45 MB, with up to two more in progress by then.
        assert!((5..=7).contains(&requests), "{requests} textures requested");

        // The remaining fetches are not continued in the background.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(host.requests.load(Ordering::SeqCst), requests);
    }

    /// Identity provider for both the Mojang and LittleSkin routes. The player name selects the
    /// `[skin, cape]` pair of texture URLs in the returned profile.
    fn profile_fixture(profiles: Vec<[String; 2]>) -> Router {
        use axum::extract::Path;
        use base64::Engine;

        let lookup = get(|Path(index): Path<usize>| async move {
            serde_json::json!({ "id": format!("{index:032x}"), "name": "Player" }).to_string()
        });
        let session = get(move |Path(id): Path<String>| async move {
            let [skin, cape] = &profiles[usize::from_str_radix(&id, 16).unwrap()];
            let textures = serde_json::json!({
                "textures": { "SKIN": { "url": skin }, "CAPE": { "url": cape } }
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
    async fn test_all_endpoints_reject_disallowed_texture_targets() {
        let skin_host = serve(Router::new().route("/skin.png", get(|| async { "skin" }))).await;
        let allowed = format!("{skin_host}/skin.png");
        let targets = [&allowed, "http://10.0.0.5:6379/", "/etc/passwd"];

        // Players 0 and 1 carry the first target as skin and cape, players 2 and 3 the second, ...
        let profiles = targets
            .iter()
            .flat_map(|target| {
                [
                    [target.to_string(), allowed.clone()],
                    [allowed.clone(), target.to_string()],
                ]
            })
            .collect();
        let profile_host = serve(profile_fixture(profiles)).await;

        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        let base = serve(create_app(Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, access).with_profile_api_base(&profile_host),
            worker_pool: RenderWorkerPool::new(0, 10),
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        })))
        .await;

        let client = reqwest::Client::new();
        let get_request = |path: &str, params: &[(&str, &str)]| {
            let url = reqwest::Url::parse_with_params(&format!("{base}{path}"), params).unwrap();
            (format!("GET {url}"), client.get(url))
        };
        let post_request = |path: &str, body: serde_json::Value| {
            let request = client
                .post(format!("{base}{path}"))
                .header("Content-Type", "application/json")
                .body(body.to_string());
            (format!("POST {path} {body}"), request)
        };

        for (index, target) in targets.into_iter().enumerate() {
            let mut requests = Vec::new();
            for path in ["/render", "/url/image/front", "/url/json/all"] {
                requests.push(get_request(path, &[("skinUrl", target)]));
                for accessory in ["capeUrl", "elytraUrl"] {
                    requests.push(get_request(
                        path,
                        &[("skinUrl", &allowed), (accessory, target)],
                    ));
                }
            }
            for path in ["/render", "/url/image/front"] {
                requests.push(post_request(path, serde_json::json!({ "skinUrl": target })));
            }
            for character in [
                serde_json::json!({ "skin": target }),
                serde_json::json!({ "skin": allowed, "cape": target }),
                serde_json::json!({ "skin": allowed, "elytra": target }),
            ] {
                let body = serde_json::json!({ "characters": [character] });
                requests.push(post_request("/scene/render", body));
            }
            for path in ["/mojang/image/front", "/littleskin/image/front"] {
                for player in [index * 2, index * 2 + 1] {
                    requests.push(get_request(path, &[("name", &player.to_string())]));
                }
                requests.push(get_request(path, &[("name", "0"), ("elytraUrl", target)]));
            }

            // Without render workers, a request whose textures were all fetched ends in 503.
            let expected = if target == allowed {
                reqwest::StatusCode::SERVICE_UNAVAILABLE
            } else {
                reqwest::StatusCode::BAD_REQUEST
            };
            for (description, request) in requests {
                let status = request.send().await.unwrap().status();
                assert_eq!(status, expected, "{description}");
            }
        }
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

        // Zero would make downloads wait forever, or reject every scene.
        for option in [
            "--max-downloads=0",
            "--scene-downloads=0",
            "--scene-max-mb=0",
        ] {
            assert!(parse(&[option]).is_err(), "{option}");
        }
    }

    #[tokio::test]
    async fn test_http_api_endpoints() {
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        let worker_pool = RenderWorkerPool::new(0, 10);
        let state = Arc::new(AppState {
            fetcher,
            worker_pool,
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        });

        let app = create_app(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind ephemeral test port");
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // 1. GET /
        let res = client.get(format!("http://{addr}/")).send().await.unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let body_bytes = res.bytes().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert_eq!(body["status"], 200);
        assert_eq!(body["msg"], "SkinRenderMC");

        // 2. GET /health without render workers reports 503 (issue #50)
        let res = client
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        let body_bytes = res.bytes().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert_eq!(body["status"], "unavailable");

        // 3. GET /url/image/invalid
        let res = client
            .get(format!("http://{addr}/url/image/unknown_view"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 4. GET /mojang/image/front without name parameter
        let res = client
            .get(format!("http://{addr}/mojang/image/front"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 5. GET /littleskin/image/both without name parameter
        let res = client
            .get(format!("http://{addr}/littleskin/image/both"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 6. POST /url/image/front with JSON body missing skinUrl
        let res = client
            .post(format!("http://{addr}/url/image/front"))
            .header("Content-Type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 7. POST /url/image/both with form urlencoded body missing skinUrl
        let res = client
            .post(format!("http://{addr}/url/image/both"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body("definition=2.0")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 8. POST /url/image/front with mixed query and JSON body
        let res = client
            .post(format!("http://{addr}/url/image/front?definition=2.0"))
            .header("Content-Type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 9. POST /url/image/front with malformed JSON body returns 400
        let res = client
            .post(format!("http://{addr}/url/image/front"))
            .header("Content-Type", "application/json")
            .body("{invalid-json}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 10. POST /url/image/front with malformed form urlencoded body returns 400
        let res = client
            .post(format!("http://{addr}/url/image/front"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body("%ZZ%invalid")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 11. POST /url/image/front with leading whitespace JSON without header
        let res = client
            .post(format!("http://{addr}/url/image/front"))
            .body("   \n\t {\"definition\": 2.0}")
            .send()
            .await
            .unwrap();
        // Missing skinUrl still parsed from JSON body and correctly yields 400 (not form decode error)
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 12. POST /scene/render with empty characters list returns 400
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body("{\"characters\": []}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 13. POST /scene/render with character missing skin returns 400
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body("{\"characters\": [{}]}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);

        // 14. POST /scene/render with more than 64 characters returns 400
        let characters = vec!["{\"skin\":\"https://example.com/skin.png\"}"; 65].join(",");
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body(format!("{{\"characters\":[{characters}]}}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
    }

    /// Extractor rejections (bad query/JSON) must use the same JSON error body
    /// as business errors instead of axum's plain-text rejection body.
    #[tokio::test]
    async fn test_extractor_rejections_use_json_error_body() {
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        let state = Arc::new(AppState {
            fetcher,
            worker_pool: RenderWorkerPool::new(0, 10),
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        });
        let app = create_app(state);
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
            .get(format!("http://{addr}/render?width=abc"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
        let body_bytes = res.bytes().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert_eq!(body["code"], "bad_request");
        assert!(body["message"].is_string());
        assert!(body.get("error").is_none(), "legacy error field leaked");

        // A syntactically invalid JSON body for the scene endpoint.
        let res = client
            .post(format!("http://{addr}/scene/render"))
            .header("Content-Type", "application/json")
            .body("{invalid-json}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
        let body_bytes = res.bytes().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert_eq!(body["code"], "bad_request");
        assert!(body["message"].is_string());
        assert!(body.get("error").is_none(), "legacy error field leaked");
    }

    /// /health reports ok once at least one render worker has finished
    /// initializing. Skipped where a headless renderer cannot be created.
    #[tokio::test]
    async fn test_health_ok_with_live_worker() {
        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        let worker_pool = RenderWorkerPool::new(1, 10);
        let state = Arc::new(AppState {
            fetcher: TextureFetcher::new(TEST_CACHE, TextureAccess::default()),
            worker_pool,
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        });
        let app = create_app(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind server listener");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // Worker initialization is asynchronous: poll until /health flips to ok.
        for _ in 0..200 {
            let res = client
                .get(format!("http://{addr}/health"))
                .send()
                .await
                .unwrap();
            if res.status() == reqwest::StatusCode::OK {
                let body_bytes = res.bytes().await.unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
                assert_eq!(body["status"], "ok");
                assert_eq!(body["workers"], 1);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("render worker never became alive");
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

    async fn fixture_ico_handler() -> axum::response::Response {
        fixture_bytes(wrap_ico(&encode_png(&image::DynamicImage::new_rgba8(
            64, 64,
        ))))
        .await
    }

    async fn fixture_amp_handler() -> axum::response::Response {
        fixture_bytes(amplification_png_fixture()).await
    }

    async fn fixture_valid_skin_handler() -> axum::response::Response {
        fixture_bytes(encode_png(&image::DynamicImage::new_rgba8(64, 64))).await
    }

    #[tokio::test]
    async fn test_render_rejects_texture_amplification_attacks() {
        // Skip when a headless renderer cannot be initialized (no llvmpipe /
        // OSMesa), matching the sibling worker tests: otherwise the worker
        // thread exits and every request would return 503 instead of 400.
        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        // Local fixture server serving malicious skin bytes.
        let fixture_app = Router::new()
            .route("/skin-ico", get(fixture_ico_handler))
            .route("/skin-amp", get(fixture_amp_handler))
            .route("/skin-ok", get(fixture_valid_skin_handler));
        let fixture_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fixture listener");
        let fixture_addr = fixture_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(fixture_listener, fixture_app).await;
        });

        // Real server with a single render worker.
        let access = TextureAccess {
            networks: NetworkPolicy::new(vec!["127.0.0.1".parse().unwrap()]),
            local_root: None,
        };
        let fetcher = TextureFetcher::new(TEST_CACHE, access);
        let worker_pool = RenderWorkerPool::new(1, 10);
        let state = Arc::new(AppState {
            fetcher,
            worker_pool,
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        });
        let app = create_app(state);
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
            let skin_url = format!("http://{fixture_addr}/{path}");

            let res = client
                .post(format!("http://{addr}/render"))
                .header("Content-Type", "application/json")
                .body(format!(r#"{{"skinUrl":"{skin_url}"}}"#))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                reqwest::StatusCode::BAD_REQUEST,
                "POST /render with {path} should fail decode with 400, got {}",
                res.status()
            );

            let res = client
                .post(format!("http://{addr}/scene/render"))
                .header("Content-Type", "application/json")
                .body(format!(r#"{{"characters":[{{"skinUrl":"{skin_url}"}}]}}"#))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                reqwest::StatusCode::BAD_REQUEST,
                "POST /scene/render with {path} should fail decode with 400, got {}",
                res.status()
            );
        }

        // Cape / elytra network paths run the same bounded decode: a valid
        // skin combined with a malicious cape or elytra must still fail 400.
        for (param, path) in [("capeUrl", "skin-ico"), ("elytraUrl", "skin-amp")] {
            let accessory_url = format!("http://{fixture_addr}/{path}");

            let res = client
                .post(format!("http://{addr}/render"))
                .header("Content-Type", "application/json")
                .body(format!(
                    r#"{{"skinUrl":"{ok_url}","{param}":"{accessory_url}"}}"#
                ))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                reqwest::StatusCode::BAD_REQUEST,
                "POST /render with {param}={path} should fail decode with 400, got {}",
                res.status()
            );

            let res = client
                .post(format!("http://{addr}/scene/render"))
                .header("Content-Type", "application/json")
                .body(format!(
                    r#"{{"characters":[{{"skinUrl":"{ok_url}","{param}":"{accessory_url}"}}]}}"#
                ))
                .send()
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                reqwest::StatusCode::BAD_REQUEST,
                "POST /scene/render with {param}={path} should fail decode with 400, got {}",
                res.status()
            );
        }
    }

    /// POST renders depend on the request body, so their responses must not
    /// declare `public` cacheability: a shared cache keyed on the URL could
    /// replay one user's result for another user's body. GET renders keep
    /// their public cache policy.
    #[tokio::test]
    async fn test_post_renders_are_not_publicly_cacheable() {
        if eidolon_core::renderer::Renderer::new().is_err() {
            return;
        }

        // Local fixture server serving a valid skin.
        let fixture_app = Router::new().route("/skin-ok", get(fixture_valid_skin_handler));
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
        let fetcher = TextureFetcher::new(TEST_CACHE, access);
        let worker_pool = RenderWorkerPool::new(1, 10);
        let state = Arc::new(AppState {
            fetcher,
            worker_pool,
            scene_limits: SceneLimits::default(),
            start_time: Instant::now(),
        });
        let app = create_app(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind server listener");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let skin_url = format!("http://{fixture_addr}/skin-ok");

        for (path, body) in [
            ("/render", format!(r#"{{"skinUrl":"{skin_url}"}}"#)),
            (
                "/scene/render",
                format!(r#"{{"characters":[{{"skinUrl":"{skin_url}"}}]}}"#),
            ),
        ] {
            let res = client
                .post(format!("http://{addr}{path}"))
                .header("Content-Type", "application/json")
                .body(body)
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), reqwest::StatusCode::OK, "POST {path}");
            let cache_control = res
                .headers()
                .get(reqwest::header::CACHE_CONTROL)
                .expect("POST response must carry Cache-Control")
                .to_str()
                .unwrap();
            assert!(
                !cache_control.contains("public"),
                "POST {path} must not be publicly cacheable, got: {cache_control}"
            );
        }

        let res = client
            .get(format!("http://{addr}/render?skinUrl={skin_url}"))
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
}
