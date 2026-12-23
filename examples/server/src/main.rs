mod error;
mod fetcher;
mod handlers;
mod model;
mod target;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::{
    routing::{get, post},
    Router,
};
use clap::Parser;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::fetcher::{TextureAccess, TextureFetcher};
use crate::handlers::{
    health_handler, littleskin_image_handler, mojang_image_handler, render_get_handler,
    render_post_handler, render_scene_handler, root_handler, url_image_get_handler,
    url_image_post_handler, url_json_all_handler, AppState,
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

    /// Texture cache time-to-live in seconds
    #[arg(long, default_value_t = 3600, env = "EIDOLON_CACHE_TTL")]
    cache_ttl: u64,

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
    let fetcher =
        TextureFetcher::new(args.cache_entries, args.cache_ttl).with_access(TextureAccess {
            networks: NetworkPolicy::new(args.allowed_networks),
            local_root,
        });
    let worker_pool = RenderWorkerPool::new(args.workers.max(1), args.queue_capacity.max(1));

    let state = Arc::new(AppState {
        fetcher,
        worker_pool,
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

    #[tokio::test]
    async fn test_all_endpoints_reject_disallowed_texture_targets() {
        let state = Arc::new(AppState {
            fetcher: TextureFetcher::new(100, 60),
            worker_pool: RenderWorkerPool::new(0, 10),
            start_time: Instant::now(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind ephemeral test port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, create_app(state)).await;
        });

        let client = reqwest::Client::new();
        // Embedded so the tests need no network; the skin always precedes the target under test.
        let valid_skin = "data:image/png;base64,AAAA";
        let targets = [
            (
                "http://169.254.169.254/latest/meta-data/",
                "disallowed address",
            ),
            ("http://10.0.0.5:6379/", "disallowed address"),
            ("http://localhost:1/", "disallowed address"),
            ("/etc/passwd", "Target must be"),
            ("Cargo.toml", "Target must be"),
        ];
        for (target, expected) in targets {
            let mut requests = Vec::new();
            for path in ["/render", "/url/image/front", "/url/json/all"] {
                let url = reqwest::Url::parse_with_params(
                    &format!("{base}{path}"),
                    [("skinUrl", target)],
                )
                .unwrap();
                requests.push((path, client.get(url)));
                for accessory in ["capeUrl", "elytraUrl"] {
                    let url = reqwest::Url::parse_with_params(
                        &format!("{base}{path}"),
                        [("skinUrl", valid_skin), (accessory, target)],
                    )
                    .unwrap();
                    requests.push((path, client.get(url)));
                }
            }
            for path in ["/render", "/url/image/front"] {
                let body = serde_json::json!({ "skinUrl": target }).to_string();
                requests.push((path, client.post(format!("{base}{path}")).body(body)));
            }
            for character in [
                serde_json::json!({ "skinUrl": target }),
                serde_json::json!({ "skin": valid_skin, "cape": target }),
                serde_json::json!({ "skin": valid_skin, "elytra": target }),
            ] {
                let body = serde_json::json!({ "characters": [character] }).to_string();
                let request = client
                    .post(format!("{base}/scene/render"))
                    .header("Content-Type", "application/json")
                    .body(body);
                requests.push(("/scene/render", request));
            }

            for (path, request) in requests {
                let res = request.send().await.unwrap();
                let status = res.status();
                let body = String::from_utf8(res.bytes().await.unwrap().to_vec()).unwrap();
                assert_eq!(
                    status,
                    reqwest::StatusCode::BAD_REQUEST,
                    "{path} {target}: {body}"
                );
                assert!(body.contains(expected), "{path} {target}: {body}");
            }
        }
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

    #[tokio::test]
    async fn test_http_api_endpoints() {
        let fetcher = TextureFetcher::new(100, 60);
        let worker_pool = RenderWorkerPool::new(0, 10);
        let state = Arc::new(AppState {
            fetcher,
            worker_pool,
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

        // 2. GET /health
        let res = client
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let body_bytes = res.bytes().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert_eq!(body["status"], "ok");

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
}
