use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Instant;

use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use eidolon_core::{
    animation::{AnimationPreset, LoopMode},
    back_equipment::BackEquipmentKind,
    body::SkinType,
    camera::{Projection, ViewPreset},
    output::StaticFormat,
    spec::{SceneSpec, SpecOverrides, Viewport},
};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::oneshot;

use crate::error::{AppError, Json, Query};
use crate::fetcher::{GlobalByteBudget, SceneLimits, TextureFetcher};
use crate::resolver::{apply_auto_skin_types, resolve_spec_textures};
use crate::translate::spec;
use crate::worker::{JobPayload, RenderJob, RenderWorkerPool};

pub struct AppState {
    pub fetcher: TextureFetcher,
    pub worker_pool: RenderWorkerPool,
    pub scene_limits: SceneLimits,
    pub byte_budget: GlobalByteBudget,
    pub api_keys: Option<Arc<HashSet<String>>>,
    pub start_time: Instant,
}

pub async fn root_handler() -> impl IntoResponse {
    axum::Json(json!({
        "status": 200,
        "msg": "SkinRenderMC"
    }))
}

/// Flat camelCase query parameters for `GET /render`, mapped onto [`SpecOverrides`] via
/// [`SceneSpec::with_overrides`]. No snake_case aliases are accepted.
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RenderQuery {
    pub texture: Option<String>,
    pub skin_type: Option<String>,
    pub animation: Option<String>,
    pub loop_mode: Option<String>,
    pub nametag: Option<String>,
    pub cape: Option<String>,
    pub elytra: Option<String>,

    pub width: Option<u32>,
    pub height: Option<u32>,

    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub zoom: Option<f32>,
    pub projection: Option<String>,
    pub view_preset: Option<String>,

    pub format: Option<String>,
}

impl RenderQuery {
    /// Whether the single character's skin type must be auto-detected from its fetched texture.
    pub fn auto_skin_type(&self) -> bool {
        self.skin_type.is_none()
    }

    pub fn resolve_format(&self) -> Result<StaticFormat, AppError> {
        parse_format(self.format.as_deref())
    }

    fn to_overrides(&self) -> Result<SpecOverrides, AppError> {
        let mut overrides = SpecOverrides::default();
        overrides.camera.yaw = self.yaw;
        overrides.camera.pitch = self.pitch;
        overrides.camera.zoom = self.zoom;
        overrides.camera.projection = self
            .projection
            .as_deref()
            .map(|value| {
                Projection::from_str(value.trim())
                    .map_err(|_| invalid_enum("projection", value, "perspective or orthographic"))
            })
            .transpose()?;
        overrides.camera.view_preset = self
            .view_preset
            .as_deref()
            .map(|value| {
                ViewPreset::from_str(value.trim()).map_err(|_| {
                    invalid_enum(
                        "viewPreset",
                        value,
                        "front, back, left, right, top, or isometric",
                    )
                })
            })
            .transpose()?;

        if let Some(value) = self.skin_type.as_deref() {
            overrides.character.skin_type = Some(
                SkinType::from_str(value.trim())
                    .map_err(|_| invalid_enum("skinType", value, "classic or slim"))?,
            );
        }
        if let Some(value) = self.animation.as_deref() {
            overrides.character.animation =
                Some(AnimationPreset::from_str(value.trim()).map_err(|_| {
                    invalid_enum("animation", value, "idle, walk, run, wave, or fly")
                })?);
        }
        if let Some(value) = self.loop_mode.as_deref() {
            overrides.character.loop_mode = Some(
                LoopMode::from_str(value.trim())
                    .map_err(|_| invalid_enum("loopMode", value, "loop or once"))?,
            );
        }
        overrides.character.nametag = self.nametag.clone().filter(|v| !v.trim().is_empty());

        if let Some(cape) = self.cape.as_deref().filter(|v| !v.trim().is_empty()) {
            overrides.character.back_equipment = Some(spec(json!({
                "texture": cape,
                "kind": BackEquipmentKind::Cape
            })));
        } else if let Some(elytra) = self.elytra.as_deref().filter(|v| !v.trim().is_empty()) {
            overrides.character.back_equipment = Some(spec(json!({
                "texture": elytra,
                "kind": BackEquipmentKind::Elytra
            })));
        }

        Ok(overrides)
    }
}

fn invalid_enum(field: &'static str, value: &str, expected: &str) -> AppError {
    AppError::BadRequest(format!("Invalid {field} '{value}', expected {expected}"))
}

fn parse_format(raw: Option<&str>) -> Result<StaticFormat, AppError> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(StaticFormat::Png),
        Some(value) => StaticFormat::from_str(value).map_err(|_| {
            AppError::BadRequest(format!(
                "Invalid format '{value}', expected 'png' or 'webp'"
            ))
        }),
    }
}

/// `?format=webp` on POST endpoints.
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct FormatQuery {
    pub format: Option<String>,
}

pub async fn render_get_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RenderQuery>,
) -> Result<Response, AppError> {
    let texture = query
        .texture
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Missing required 'texture' parameter".to_string()))?;

    let format = query.resolve_format()?;
    let auto_skin_type = query.auto_skin_type();
    let overrides = query.to_overrides()?;
    let vp = Viewport::new(query.width.unwrap_or(512), query.height.unwrap_or(512));
    let spec = SceneSpec::single_skin(texture, vp).with_overrides(overrides);

    render_spec(state, spec, vec![auto_skin_type], format, true).await
}

pub async fn render_post_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<FormatQuery>,
    Json(spec): Json<SceneSpec>,
) -> Result<Response, AppError> {
    let format = parse_format(query.format.as_deref())?;
    let auto = vec![false; spec.characters.len()];
    render_spec(state, spec, auto, format, false).await
}

pub async fn render_scene_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<FormatQuery>,
    Json(spec): Json<SceneSpec>,
) -> Result<Response, AppError> {
    let format = parse_format(query.format.as_deref())?;
    let auto = vec![false; spec.characters.len()];
    render_spec(state, spec, auto, format, false).await
}

/// Shared path for the native SceneSpec endpoints: validate, fetch textures, auto-detect any
/// flagged skin types, submit to a render worker, and return the encoded image.
async fn render_spec(
    state: Arc<AppState>,
    mut spec: SceneSpec,
    auto_skin_types: Vec<bool>,
    format: StaticFormat,
    cacheable: bool,
) -> Result<Response, AppError> {
    let start = Instant::now();

    // Reject a malformed spec before fetching any textures for it.
    spec.validate().map_err(AppError::Core)?;

    let resolved = resolve_spec_textures(
        &state.fetcher,
        &state.byte_budget,
        state.scene_limits,
        &spec,
    )
    .await?;
    apply_auto_skin_types(&mut spec, &auto_skin_types, &resolved);

    let (tx, rx) = oneshot::channel();
    let job = RenderJob {
        payload: JobPayload::Scene {
            spec,
            textures: resolved,
            format,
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
        cache_control_header(cacheable).parse().unwrap(),
    );
    headers.insert("X-Render-Time-Ms", elapsed_ms.to_string().parse().unwrap());

    Ok((StatusCode::OK, headers, bytes).into_response())
}

/// Cache-Control for render responses. Responses to POST renders depend on the request body, so
/// shared caches keyed only on the URL must not store and replay them across different bodies.
fn cache_control_header(cacheable: bool) -> &'static str {
    if cacheable {
        "public, max-age=86400"
    } else {
        "no-store, no-cache, must-revalidate"
    }
}

pub async fn health_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let alive = state.worker_pool.alive_workers();
    let uptime_secs = state.start_time.elapsed().as_secs();

    if alive == 0 {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            axum::Json(json!({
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
        axum::Json(json!({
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
        assert_eq!(cache_control_header(true), "public, max-age=86400");
        assert_eq!(
            cache_control_header(false),
            "no-store, no-cache, must-revalidate"
        );
    }

    #[test]
    fn format_parses_strictly() {
        assert_eq!(parse_format(None).unwrap(), StaticFormat::Png);
        assert_eq!(parse_format(Some("png")).unwrap(), StaticFormat::Png);
        assert_eq!(parse_format(Some("WEBP")).unwrap(), StaticFormat::WebP);
        assert!(parse_format(Some("gif")).is_err());
    }

    #[test]
    fn render_query_unknown_fields_are_rejected() {
        let query = "texture=a&skin_type=slim&bogus=1";
        let parsed = serde_urlencoded::from_str::<RenderQuery>(query);
        assert!(parsed.is_err(), "deny_unknown_fields must reject 'bogus'");
    }

    #[test]
    fn render_query_maps_onto_spec_overrides() {
        let query: RenderQuery = serde_urlencoded::from_str(
            "texture=skin:a&skinType=slim&animation=wave&loopMode=once&yaw=42&cape=cape:a&nametag=Steve",
        )
        .unwrap();
        assert!(!query.auto_skin_type(), "skinType is explicit");
        let overrides = query.to_overrides().unwrap();
        assert_eq!(overrides.character.skin_type, Some(SkinType::Slim));
        assert_eq!(overrides.character.animation, Some(AnimationPreset::Wave));
        assert_eq!(overrides.character.loop_mode, Some(LoopMode::Once));
        assert_eq!(overrides.camera.yaw, Some(42.0));
        let be = overrides.character.back_equipment.unwrap();
        assert_eq!(be.kind, BackEquipmentKind::Cape);
        assert_eq!(be.texture, "cape:a");
    }

    #[test]
    fn render_query_rejects_invalid_enums() {
        for (field, value) in [
            ("skinType", "wide"),
            ("animation", "dance"),
            ("loopMode", "sometimes"),
            ("projection", "fisheye"),
            ("viewPreset", "bottom"),
        ] {
            let query = format!("texture=a&{field}={value}");
            let query: RenderQuery = serde_urlencoded::from_str(&query).unwrap();
            assert!(query.to_overrides().is_err(), "{field}={value}");
        }
    }
}
