use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::oneshot;

use crate::error::AppError;
use crate::fetcher::TextureFetcher;
use crate::model::{RenderQuery, SceneCharacterQuery, SceneRenderQuery};
use crate::worker::{JobPayload, RenderJob, RenderMode, RenderWorkerPool, SceneCharacterTextures};

pub struct AppState {
    pub fetcher: TextureFetcher,
    pub worker_pool: RenderWorkerPool,
    pub scene_limits: SceneLimits,
    pub start_time: Instant,
}

pub async fn root_handler() -> impl IntoResponse {
    Json(json!({
        "status": 200,
        "msg": "SkinRenderMC"
    }))
}

pub async fn render_get_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RenderQuery>,
) -> Result<Response, AppError> {
    handle_render(state, query, RenderMode::Single, true).await
}

pub async fn render_post_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<RenderQuery>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    let resolved_query = parse_post_query(query, &headers, body)?;
    handle_render(state, resolved_query, RenderMode::Single, false).await
}

fn parse_post_query(
    query: RenderQuery,
    headers: &HeaderMap,
    bytes: axum::body::Bytes,
) -> Result<RenderQuery, AppError> {
    if bytes.is_empty() {
        return Ok(query);
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let trimmed = bytes.iter().find(|&&b| !b.is_ascii_whitespace());
    if content_type.contains("application/json") || trimmed == Some(&b'{') {
        // Deserialize via an explicit `Deserializer` to keep serde_json's
        // recursion limit (default 128), which rejects deeply nested input
        // that could otherwise exhaust the stack.
        let mut de = serde_json::Deserializer::from_slice(&bytes);
        let body_q = RenderQuery::deserialize(&mut de)
            .map_err(|e| AppError::BadRequest(format!("Invalid JSON body: {e}")))?;
        de.end()
            .map_err(|e| AppError::BadRequest(format!("Invalid JSON body: {e}")))?;
        Ok(query.merge_with(body_q))
    } else {
        // Parse as application/x-www-form-urlencoded
        let body_str = std::str::from_utf8(&bytes)
            .map_err(|e| AppError::BadRequest(format!("Invalid UTF-8 body: {e}")))?;
        let uri = format!("/?{body_str}")
            .parse()
            .map_err(|e| AppError::BadRequest(format!("Invalid form query format: {e}")))?;
        match axum::extract::Query::<RenderQuery>::try_from_uri(&uri) {
            Ok(axum::extract::Query(form_q)) => Ok(query.merge_with(form_q)),
            Err(e) => Err(AppError::BadRequest(format!("Invalid form body data: {e}"))),
        }
    }
}

fn parse_view_mode(view: &str) -> Result<RenderMode, AppError> {
    match view.to_ascii_lowercase().as_str() {
        "front" => Ok(RenderMode::Front),
        "back" => Ok(RenderMode::Back),
        "both" => Ok(RenderMode::Both),
        other => Err(AppError::BadRequest(format!(
            "Invalid view '{other}', expected 'front', 'back', or 'both'"
        ))),
    }
}

/// Handler for GET /url/image/:view (front, back, both)
pub async fn url_image_get_handler(
    State(state): State<Arc<AppState>>,
    Path(view): Path<String>,
    Query(mut query): Query<RenderQuery>,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    query.format = Some("png".to_string());
    handle_render(state, query, mode, true).await
}

/// Handler for POST /url/image/:view
pub async fn url_image_post_handler(
    State(state): State<Arc<AppState>>,
    Path(view): Path<String>,
    headers: HeaderMap,
    Query(query): Query<RenderQuery>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let mut resolved_query = parse_post_query(query, &headers, body)?;
    resolved_query.format = Some("png".to_string());
    handle_render(state, resolved_query, mode, false).await
}

/// Handler for GET /url/json/all
pub async fn url_json_all_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RenderQuery>,
) -> Result<Response, AppError> {
    handle_render(state, query, RenderMode::JsonAll, true).await
}

#[derive(Debug, serde::Deserialize)]
pub struct UsernameQuery {
    pub name: Option<String>,
    #[serde(flatten)]
    pub render_query: RenderQuery,
}

/// Handler for GET /mojang/image/:view?name=...
pub async fn mojang_image_handler(
    State(state): State<Arc<AppState>>,
    Path(view): Path<String>,
    Query(query): Query<UsernameQuery>,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let name = query
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Missing required 'name' parameter".to_string()))?;

    let (skin_url, cape_url, official_name, is_slim) =
        state.fetcher.resolve_mojang_player(name).await?;
    let mut rq = query.render_query;
    rq.skin_url = Some(skin_url);
    if rq.cape_url.is_none() {
        rq.cape_url = cape_url;
    }
    if rq.nametag.is_none() {
        rq.nametag = Some(official_name);
    }
    if rq.slim.is_none() {
        rq.slim = Some(is_slim);
    }
    rq.format = Some("png".to_string());
    handle_render(state, rq, mode, true).await
}

/// Handler for GET /littleskin/image/:view?name=...
pub async fn littleskin_image_handler(
    State(state): State<Arc<AppState>>,
    Path(view): Path<String>,
    Query(query): Query<UsernameQuery>,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let name = query
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Missing required 'name' parameter".to_string()))?;

    let (skin_url, cape_url, official_name, is_slim) =
        state.fetcher.resolve_littleskin_player(name).await?;
    let mut rq = query.render_query;
    rq.skin_url = Some(skin_url);
    if rq.cape_url.is_none() {
        rq.cape_url = cape_url;
    }
    if rq.nametag.is_none() {
        rq.nametag = Some(official_name);
    }
    if rq.slim.is_none() {
        rq.slim = Some(is_slim);
    }
    rq.format = Some("png".to_string());
    handle_render(state, rq, mode, true).await
}

/// Cache-Control for render responses. Responses to POST renders depend on
/// the request body (skinUrl/capeUrl/pose), so shared caches keyed only on
/// the URL must not store and replay them across different bodies.
fn cache_control_header(cacheable: bool) -> &'static str {
    if cacheable {
        "public, max-age=86400"
    } else {
        "no-store, no-cache, must-revalidate"
    }
}

async fn handle_render(
    state: Arc<AppState>,
    query: RenderQuery,
    mode: RenderMode,
    cacheable: bool,
) -> Result<Response, AppError> {
    let start = Instant::now();

    let skin_target = query
        .resolved_skin_url()
        .ok_or_else(|| AppError::BadRequest("Missing required 'skinUrl' parameter".to_string()))?;

    let cape_target = query.resolved_cape_url();
    let elytra_target = query.resolved_elytra_url();

    // Fetch required skin texture and optional accessories concurrently
    let skin_fut = state.fetcher.fetch(skin_target);
    let cape_fut = async {
        match cape_target {
            Some(t) => state.fetcher.fetch(t).await.map(Some),
            None => Ok(None),
        }
    };
    let elytra_fut = async {
        match elytra_target {
            Some(t) => state.fetcher.fetch(t).await.map(Some),
            None => Ok(None),
        }
    };

    let (skin_res, cape_res, elytra_res) = tokio::join!(skin_fut, cape_fut, elytra_fut);
    let skin_bytes = skin_res?;
    let cape_bytes = cape_res?;
    let elytra_bytes = elytra_res?;

    let (tx, rx) = oneshot::channel();
    let job = RenderJob {
        payload: crate::worker::JobPayload::Single {
            skin_bytes,
            cape_bytes,
            elytra_bytes,
            query: Box::new(query),
            mode,
        },
        responder: tx,
    };

    state.worker_pool.submit(job)?;

    let (bytes, content_type) = rx
        .await
        .map_err(|_| AppError::Internal("Worker dropped render task".to_string()))??;

    let elapsed_ms = start.elapsed().as_millis();

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    // JsonAll carries user-provided URLs/values and is never cached; every
    // other mode is only publicly cacheable for GET renders.
    let cache_control = cache_control_header(cacheable && mode != RenderMode::JsonAll);
    headers.insert(header::CACHE_CONTROL, cache_control.parse().unwrap());
    headers.insert("X-Render-Time-Ms", elapsed_ms.to_string().parse().unwrap());

    Ok((StatusCode::OK, headers, bytes).into_response())
}

/// Maximum number of characters allowed in a single scene render request.
const MAX_SCENE_CHARACTERS: usize = 64;

/// Bounds of what a single scene request may fetch.
#[derive(Clone, Copy, Debug)]
pub struct SceneLimits {
    /// Textures fetched at a time, so that one scene cannot take every download slot.
    pub max_downloads: NonZeroUsize,
    /// Combined size of all textures.
    pub max_mb: usize,
}

impl Default for SceneLimits {
    fn default() -> Self {
        Self {
            max_downloads: NonZeroUsize::new(8).unwrap(),
            max_mb: 64,
        }
    }
}

/// Skin, cape, and elytra bytes of one scene character.
type CharacterTextures = [Option<Vec<u8>>; 3];

/// Fetch the textures of all `characters`, in order. Stops at the first failure, or as soon as
/// the textures exceed `limits.max_mb`.
async fn fetch_scene_textures(
    fetcher: &TextureFetcher,
    limits: SceneLimits,
    characters: &[SceneCharacterQuery],
) -> Result<Vec<CharacterTextures>, AppError> {
    let mut targets = Vec::new();
    for (idx, character) in characters.iter().enumerate() {
        let skin = character.resolved_skin_url().ok_or_else(|| {
            AppError::BadRequest("Each character must have a 'skin' or 'skinUrl'".to_string())
        })?;
        let slots = [
            Some(skin),
            character.resolved_cape_url(),
            character.resolved_elytra_url(),
        ];
        for (slot, target) in slots.into_iter().enumerate() {
            if let Some(target) = target {
                targets.push((idx, slot, target.to_string()));
            }
        }
    }

    let mut textures = vec![CharacterTextures::default(); characters.len()];
    let mut total_bytes = 0;
    let mut targets = targets.into_iter();
    // Returning early drops the set, which aborts the fetches still running.
    let mut fetches = tokio::task::JoinSet::new();
    loop {
        while fetches.len() < limits.max_downloads.get() {
            let Some((idx, slot, target)) = targets.next() else {
                break;
            };
            let fetcher = fetcher.clone();
            fetches.spawn(async move {
                let bytes = fetcher.fetch(&target).await?;
                Ok::<_, AppError>((idx, slot, bytes))
            });
        }
        let Some(fetched) = fetches.join_next().await else {
            return Ok(textures);
        };
        let (idx, slot, bytes) =
            fetched.map_err(|e| AppError::Internal(format!("Fetch task failed: {e}")))??;
        total_bytes += bytes.len();
        if total_bytes > limits.max_mb.saturating_mul(1024 * 1024) {
            return Err(AppError::BadRequest(format!(
                "Scene textures exceed a combined size of {}MB",
                limits.max_mb
            )));
        }
        textures[idx][slot] = Some(bytes);
    }
}

pub async fn render_scene_handler(
    State(state): State<Arc<AppState>>,
    Json(query): Json<SceneRenderQuery>,
) -> Result<Response, AppError> {
    let start = Instant::now();

    if query.characters.is_empty() {
        return Err(AppError::BadRequest(
            "Scene must contain at least one character in 'characters'".to_string(),
        ));
    }

    // Bound the allocations and the number of fetches below.
    let num_characters = query.characters.len();
    if num_characters > MAX_SCENE_CHARACTERS {
        return Err(AppError::BadRequest(format!(
            "Scene contains {num_characters} characters, maximum is {MAX_SCENE_CHARACTERS}"
        )));
    }

    let textures =
        fetch_scene_textures(&state.fetcher, state.scene_limits, &query.characters).await?;

    let mut scene_characters = Vec::with_capacity(num_characters);
    for (char_q, [skin, cape_bytes, elytra_bytes]) in query.characters.iter().zip(textures) {
        let skin_bytes =
            skin.ok_or_else(|| AppError::Internal("Missing skin bytes for character".to_string()))?;
        scene_characters.push(SceneCharacterTextures {
            skin_bytes,
            cape_bytes,
            elytra_bytes,
            query: char_q.clone(),
        });
    }

    let (tx, rx) = oneshot::channel();
    let job = RenderJob {
        payload: JobPayload::Scene {
            characters: scene_characters,
            query: Box::new(query),
        },
        responder: tx,
    };

    state.worker_pool.submit(job)?;

    let (bytes, content_type) = rx
        .await
        .map_err(|_| AppError::Internal("Worker dropped render task".to_string()))??;

    let elapsed_ms = start.elapsed().as_millis();

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    headers.insert(
        header::CACHE_CONTROL,
        cache_control_header(false).parse().unwrap(),
    );
    headers.insert("X-Render-Time-Ms", elapsed_ms.to_string().parse().unwrap());

    Ok((StatusCode::OK, headers, bytes).into_response())
}

pub async fn health_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let alive = state.worker_pool.alive_workers();
    let uptime_secs = state.start_time.elapsed().as_secs();

    if alive == 0 {
        // All workers either failed to initialize or exited; report the
        // service as unavailable instead of claiming health (issue #50).
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
                "reason": "no render workers available",
                "workers": 0,
                "uptime_secs": uptime_secs,
            })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "workers": alive,
            "uptime_secs": uptime_secs,
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_control_policy_for_get_and_post_renders() {
        // GET renders may be cached publicly; POST renders depend on the
        // request body and must never be stored by shared caches.
        assert_eq!(cache_control_header(true), "public, max-age=86400");
        assert_eq!(
            cache_control_header(false),
            "no-store, no-cache, must-revalidate"
        );
    }
}
