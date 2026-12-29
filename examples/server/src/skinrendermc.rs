//! SkinRenderMC compatibility routes, translated into a [`SceneSpec`].
//!
//! These routes keep SkinRenderMC's external paths and parameter names, but they only translate
//! parameters — parsing and validation of the scene is core's job via [`SceneSpec`]. The player
//! name of the Mojang/LittleSkin routes is parsed separately from the render parameters (issue #49).

use std::str::FromStr;
use std::sync::Arc;
use std::time::Instant;

use axum::{
    extract::{Path, RawQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use eidolon_core::{
    animation::AnimationPreset, body::SkinType, limits::MAX_ANIMATION_DIMENSION, spec::SceneSpec,
};
use serde::{de, Deserialize, Deserializer};
use serde_json::json;
use tokio::sync::oneshot;

use crate::error::AppError;
use crate::resolver::{apply_auto_skin_types, resolve_spec_textures};
use crate::translate::{body_visibility_spec, spec};
use crate::worker::{JobPayload, RenderJob, SkinRenderMcJob, SkinRenderMcMode};

/// Deserialize a boolean or the string/number representations SkinRenderMC accepts.
fn deserialize_flexible_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    struct FlexibleBool;

    impl<'de> de::Visitor<'de> for FlexibleBool {
        type Value = Option<bool>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a boolean or string representation of a boolean")
        }

        fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
            Ok(Some(value))
        }

        fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
            Ok(Some(value != 0))
        }

        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
            Ok(Some(value != 0))
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            match value.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Ok(Some(true)),
                "false" | "0" | "no" | "off" => Ok(Some(false)),
                _ => Err(de::Error::unknown_variant(
                    value,
                    &["true", "false", "1", "0"],
                )),
            }
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D2>(self, deserializer: D2) -> Result<Self::Value, D2::Error>
        where
            D2: Deserializer<'de>,
        {
            deserializer.deserialize_any(FlexibleBool)
        }
    }

    deserializer.deserialize_any(FlexibleBool)
}

/// SkinRenderMC query/body parameters, camelCase (plus the `skin`/`cape`/`elytra` shorthands).
/// No snake_case aliases are accepted.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinRenderMcParams {
    #[serde(alias = "skin")]
    pub skin_url: Option<String>,
    #[serde(alias = "cape")]
    pub cape_url: Option<String>,
    #[serde(alias = "elytra")]
    pub elytra_url: Option<String>,

    #[serde(deserialize_with = "deserialize_flexible_bool")]
    pub slim: Option<bool>,
    pub skin_type: Option<String>,

    #[serde(alias = "nameTag")]
    pub nametag: Option<String>,
    #[serde(deserialize_with = "deserialize_flexible_bool")]
    pub disable_nametag_see_through: Option<bool>,

    pub posture: Option<String>,

    #[serde(deserialize_with = "deserialize_flexible_bool")]
    pub hide_inner: Option<bool>,
    #[serde(deserialize_with = "deserialize_flexible_bool")]
    pub hide_outer: Option<bool>,
    pub hide_parts: Option<String>,

    pub cam_yaw: Option<f32>,
    pub cam_pitch: Option<f32>,
    pub cam_zoom: Option<f32>,

    pub definition: Option<f32>,
    #[serde(deserialize_with = "deserialize_flexible_bool")]
    pub transparent: Option<bool>,

    /// Accepted for compatibility with the shared SkinRenderMC parameter set; sizing is derived
    /// from `definition`, matching SkinRenderMC's convention.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl SkinRenderMcParams {
    fn resolved_skin_url(&self) -> Option<&str> {
        self.skin_url.as_deref().filter(|s| !s.trim().is_empty())
    }

    fn resolved_cape_url(&self) -> Option<&str> {
        self.cape_url.as_deref().filter(|s| !s.trim().is_empty())
    }

    fn resolved_elytra_url(&self) -> Option<&str> {
        self.elytra_url.as_deref().filter(|s| !s.trim().is_empty())
    }

    fn resolved_nametag(&self) -> Option<&str> {
        self.nametag.as_deref().filter(|s| !s.trim().is_empty())
    }

    /// Merge `self` (query) with `other` (body); a `Some` body field overwrites the query.
    fn merge_with(mut self, other: SkinRenderMcParams) -> Self {
        macro_rules! merge {
            ($($field:ident),* $(,)?) => {
                $( if other.$field.is_some() { self.$field = other.$field; } )*
            };
        }
        merge!(
            skin_url,
            cape_url,
            elytra_url,
            slim,
            skin_type,
            nametag,
            disable_nametag_see_through,
            posture,
            hide_inner,
            hide_outer,
            hide_parts,
            cam_yaw,
            cam_pitch,
            cam_zoom,
            definition,
            transparent,
            width,
            height,
        );
        self
    }
}

fn parse_view_mode(view: &str) -> Result<SkinRenderMcMode, AppError> {
    match view.to_ascii_lowercase().as_str() {
        "front" => Ok(SkinRenderMcMode::Front),
        "back" => Ok(SkinRenderMcMode::Back),
        "both" => Ok(SkinRenderMcMode::Both),
        other => Err(AppError::BadRequest(format!(
            "Invalid view '{other}', expected 'front', 'back', or 'both'"
        ))),
    }
}

/// The output dimensions SkinRenderMC derives strictly from `definition` (base 350x670).
fn single_dimensions(definition: f32) -> (u32, u32) {
    let width = ((350.0 * definition).round() as u32).clamp(32, MAX_ANIMATION_DIMENSION);
    let height = ((670.0 * definition).round() as u32).clamp(32, MAX_ANIMATION_DIMENSION);
    (width, height)
}

fn both_dimensions(definition: f32) -> (u32, u32) {
    let (width, height) = single_dimensions(definition);
    (width.saturating_mul(2), height)
}

fn resolved_definition(definition: Option<f32>) -> f32 {
    definition.unwrap_or(2.0).clamp(0.8, 3.5)
}

/// Resolve the arm geometry: `slim` wins, then `skinType`, then auto-detect from the texture.
fn resolve_skin_type(params: &SkinRenderMcParams) -> Result<(Option<SkinType>, bool), AppError> {
    if let Some(slim) = params.slim {
        return Ok((
            Some(if slim {
                SkinType::Slim
            } else {
                SkinType::Classic
            }),
            false,
        ));
    }
    if let Some(value) = params.skin_type.as_deref() {
        let skin_type = SkinType::from_str(value.trim()).map_err(|_| {
            AppError::BadRequest(format!(
                "Invalid skinType '{value}', expected 'slim' or 'classic'"
            ))
        })?;
        return Ok((Some(skin_type), false));
    }
    Ok((None, true))
}

/// Translate SkinRenderMC parameters into a [`SceneSpec`] and the bits a spec cannot express.
fn translate(params: &SkinRenderMcParams, mode: SkinRenderMcMode) -> Result<Translated, AppError> {
    let skin_url = params
        .resolved_skin_url()
        .ok_or_else(|| AppError::BadRequest("Missing required 'skinUrl' parameter".to_string()))?;

    let definition = resolved_definition(params.definition);
    let (width, height) = match mode {
        SkinRenderMcMode::Both | SkinRenderMcMode::JsonAll => both_dimensions(definition),
        _ => single_dimensions(definition),
    };

    let (skin_type, auto_skin_type) = resolve_skin_type(params)?;
    let (posture, use_fake_animation) = match params.posture.as_deref() {
        Some(value) => (
            AnimationPreset::from_str(value.trim()).map_err(|_| {
                AppError::BadRequest(format!(
                    "Invalid posture '{value}', expected one of idle, walk, run, wave, fly"
                ))
            })?,
            false,
        ),
        None => (AnimationPreset::Idle, true),
    };

    let visibility = body_visibility_spec(
        params.hide_inner,
        params.hide_outer,
        params.hide_parts.as_deref(),
    )?;

    let mut character = json!({
        "texture": skin_url,
        "skinType": skin_type.unwrap_or(SkinType::Classic),
        "animation": posture,
        "loopMode": eidolon_core::animation::LoopMode::Loop,
        "visibility": visibility,
        "position": [0.0, 0.0, 0.0],
        "rotation": [0.0, 0.0, 0.0],
    });
    if let Some(nametag) = params.resolved_nametag() {
        character["nametag"] = json!(nametag);
    }
    if let Some(cape) = params.resolved_cape_url() {
        character["backEquipment"] = json!({
            "texture": cape,
            "kind": eidolon_core::back_equipment::BackEquipmentKind::Cape,
        });
    } else if let Some(elytra) = params.resolved_elytra_url() {
        character["backEquipment"] = json!({
            "texture": elytra,
            "kind": eidolon_core::back_equipment::BackEquipmentKind::Elytra,
        });
    }

    let mut scene = json!({
        "viewport": { "width": width, "height": height },
        "characters": [character],
    });
    if params.transparent == Some(false) {
        // SkinRenderMC's default opaque background: pure white.
        scene["background"] = json!({ "color": [1.0, 1.0, 1.0, 1.0] });
    }

    Ok(Translated {
        spec: spec(scene),
        auto_skin_type,
        use_fake_animation,
        yaw: params.cam_yaw,
        pitch: params.cam_pitch,
        zoom: params.cam_zoom,
        nametag_see_through: !params.disable_nametag_see_through.unwrap_or(false),
    })
}

struct Translated {
    spec: SceneSpec,
    auto_skin_type: bool,
    use_fake_animation: bool,
    yaw: Option<f32>,
    pitch: Option<f32>,
    zoom: Option<f32>,
    nametag_see_through: bool,
}

// ── Handlers ──

/// Handler for GET /url/image/:view (front, back, both).
pub async fn url_image_get_handler(
    State(state): State<Arc<crate::handlers::AppState>>,
    Path(view): Path<String>,
    crate::error::Query(params): crate::error::Query<SkinRenderMcParams>,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    render_skinrendermc(state, params, mode, true).await
}

/// Handler for POST /url/image/:view.
pub async fn url_image_post_handler(
    State(state): State<Arc<crate::handlers::AppState>>,
    Path(view): Path<String>,
    headers: HeaderMap,
    crate::error::Query(query): crate::error::Query<SkinRenderMcParams>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let params = parse_post_params(query, &headers, body)?;
    render_skinrendermc(state, params, mode, false).await
}

/// Handler for GET /url/json/all.
pub async fn url_json_all_handler(
    State(state): State<Arc<crate::handlers::AppState>>,
    crate::error::Query(params): crate::error::Query<SkinRenderMcParams>,
) -> Result<Response, AppError> {
    render_skinrendermc(state, params, SkinRenderMcMode::JsonAll, false).await
}

/// Parse a POST body (JSON or form) into [`SkinRenderMcParams`], merged over the query parameters.
/// Form bodies are decoded directly — never concatenated into a URI (issue #77).
fn parse_post_params(
    query: SkinRenderMcParams,
    headers: &HeaderMap,
    bytes: axum::body::Bytes,
) -> Result<SkinRenderMcParams, AppError> {
    if bytes.is_empty() {
        return Ok(query);
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let first = bytes.iter().find(|&&b| !b.is_ascii_whitespace());
    if content_type.contains("application/json") || first == Some(&b'{') {
        // The request body is already bounded by axum's `DefaultBodyLimit` (16 MiB default); the
        // target is a flat `deny_unknown_fields` struct; and serde_json bounds recursion depth.
        // This deserialization of a compatibility-route body is therefore bounded and validated.
        let body =
            serde_json::from_slice::<SkinRenderMcParams>(&bytes) // codeql[rust/unsafe-deserialization]
                .map_err(|e| AppError::BadRequest(format!("Invalid JSON body: {e}")))?;
        Ok(query.merge_with(body))
    } else {
        let body = serde_urlencoded::from_bytes::<SkinRenderMcParams>(&bytes) // codeql[rust/unsafe-deserialization]
            .map_err(|e| AppError::BadRequest(format!("Invalid form body data: {e}")))?;
        Ok(query.merge_with(body))
    }
}

/// Split the player `name` from the render parameters, so numeric render parameters are parsed by
/// their target types instead of being flattened together with the name (issue #49).
fn parse_name_and_params(raw: &str) -> Result<(Option<String>, SkinRenderMcParams), AppError> {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw) // codeql[rust/unsafe-deserialization]
            .map_err(|e| AppError::BadRequest(format!("Invalid query string: {e}")))?;
    let mut name = None;
    let mut render_pairs = Vec::new();
    for (key, value) in pairs {
        if key == "name" {
            name = Some(value);
        } else {
            render_pairs.push((key, value));
        }
    }
    let encoded = serde_urlencoded::to_string(render_pairs)
        .map_err(|e| AppError::BadRequest(format!("Invalid query string: {e}")))?;
    let params =
        serde_urlencoded::from_str::<SkinRenderMcParams>(&encoded) // codeql[rust/unsafe-deserialization]
            .map_err(|e| AppError::BadRequest(format!("Invalid query parameters: {e}")))?;
    Ok((name, params))
}

/// Handler for GET /mojang/image/:view?name=...
pub async fn mojang_image_handler(
    State(state): State<Arc<crate::handlers::AppState>>,
    Path(view): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let (name, mut params) = parse_name_and_params(raw.as_deref().unwrap_or_default())?;
    let name = name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Missing required 'name' parameter".to_string()))?;

    let (skin_url, cape_url, official_name, is_slim) =
        state.fetcher.resolve_mojang_player(name).await?;
    apply_player_profile(&mut params, skin_url, cape_url, official_name, is_slim);
    render_skinrendermc(state, params, mode, true).await
}

/// Handler for GET /littleskin/image/:view?name=...
pub async fn littleskin_image_handler(
    State(state): State<Arc<crate::handlers::AppState>>,
    Path(view): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, AppError> {
    let mode = parse_view_mode(&view)?;
    let (name, mut params) = parse_name_and_params(raw.as_deref().unwrap_or_default())?;
    let name = name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Missing required 'name' parameter".to_string()))?;

    let (skin_url, cape_url, official_name, is_slim) =
        state.fetcher.resolve_littleskin_player(name).await?;
    apply_player_profile(&mut params, skin_url, cape_url, official_name, is_slim);
    render_skinrendermc(state, params, mode, true).await
}

/// Fill in the parameters resolved from a player profile, without overwriting explicit client
/// choices.
fn apply_player_profile(
    params: &mut SkinRenderMcParams,
    skin_url: String,
    cape_url: Option<String>,
    official_name: String,
    is_slim: bool,
) {
    if params.skin_url.is_none() {
        params.skin_url = Some(skin_url);
    }
    if params.cape_url.is_none() {
        params.cape_url = cape_url;
    }
    if params.nametag.is_none() {
        params.nametag = Some(official_name);
    }
    if params.slim.is_none() && params.skin_type.is_none() {
        params.slim = Some(is_slim);
    }
}

async fn render_skinrendermc(
    state: Arc<crate::handlers::AppState>,
    params: SkinRenderMcParams,
    mode: SkinRenderMcMode,
    cacheable: bool,
) -> Result<Response, AppError> {
    let start = Instant::now();
    let translated = translate(&params, mode)?;

    let mut spec = translated.spec;
    // Reject a malformed spec before fetching any textures for it.
    spec.validate().map_err(AppError::Core)?;

    let resolved = resolve_spec_textures(
        &state.fetcher,
        &state.byte_budget,
        state.scene_limits,
        &spec,
    )
    .await?;
    if translated.auto_skin_type {
        apply_auto_skin_types(&mut spec, &[true], &resolved);
    }

    let (tx, rx) = oneshot::channel();
    let job = RenderJob {
        payload: JobPayload::SkinRenderMc(SkinRenderMcJob {
            spec,
            textures: resolved,
            mode,
            use_fake_animation: translated.use_fake_animation,
            yaw: translated.yaw,
            pitch: translated.pitch,
            zoom: translated.zoom,
            nametag_see_through: translated.nametag_see_through,
        }),
        responder: tx,
    };
    state.worker_pool.submit(job)?;

    let (bytes, content_type) = rx
        .await
        .map_err(|_| AppError::Internal("Worker dropped render task".to_string()))??;

    let elapsed_ms = start.elapsed().as_millis();
    let mut response_headers = HeaderMap::new();
    response_headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    // JsonAll carries user-provided URLs/values and is never cached; every other mode is only
    // publicly cacheable for GET renders.
    let cacheable = cacheable && mode != SkinRenderMcMode::JsonAll;
    let cache_control = if cacheable {
        "public, max-age=86400"
    } else {
        "no-store, no-cache, must-revalidate"
    };
    response_headers.insert(header::CACHE_CONTROL, cache_control.parse().unwrap());
    response_headers.insert("X-Render-Time-Ms", elapsed_ms.to_string().parse().unwrap());

    Ok((StatusCode::OK, response_headers, bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_mode_parses_case_insensitively() {
        assert_eq!(parse_view_mode("front").unwrap(), SkinRenderMcMode::Front);
        assert_eq!(parse_view_mode("BACK").unwrap(), SkinRenderMcMode::Back);
        assert_eq!(parse_view_mode("both").unwrap(), SkinRenderMcMode::Both);
        assert!(parse_view_mode("side").is_err());
    }

    #[test]
    fn skinrendermc_dimensions_follow_definition() {
        assert_eq!(single_dimensions(2.0), (700, 1340));
        assert_eq!(both_dimensions(2.0), (1400, 1340));
        assert_eq!(single_dimensions(1.0), (350, 670));
        // Clamped at the bottom and to core's animation ceiling.
        assert_eq!(
            single_dimensions(resolved_definition(Some(0.1))),
            (280, 536)
        );
        let (w, h) = single_dimensions(resolved_definition(Some(10.0)));
        assert!(w <= MAX_ANIMATION_DIMENSION);
        assert!(h <= MAX_ANIMATION_DIMENSION);
    }

    #[test]
    fn flexible_bool_accepts_strings_and_numbers() {
        let parse = |value: serde_json::Value| {
            #[derive(Deserialize)]
            struct Wrapper {
                #[serde(deserialize_with = "deserialize_flexible_bool")]
                flag: Option<bool>,
            }
            serde_json::from_value::<Wrapper>(json!({ "flag": value }))
                .unwrap()
                .flag
        };
        assert_eq!(parse(json!(true)), Some(true));
        assert_eq!(parse(json!("1")), Some(true));
        assert_eq!(parse(json!("false")), Some(false));
        assert_eq!(parse(json!(0)), Some(false));
        assert_eq!(parse(json!(null)), None);
    }

    #[test]
    fn translate_rejects_missing_skin_and_invalid_enums() {
        let mut params = SkinRenderMcParams::default();
        assert!(translate(&params, SkinRenderMcMode::Front).is_err());

        params.skin_url = Some("skin:a".to_string());
        let translated = translate(&params, SkinRenderMcMode::Front).unwrap();
        assert!(translated.auto_skin_type);
        assert!(translated.use_fake_animation);

        params.skin_type = Some("wide".to_string());
        assert!(translate(&params, SkinRenderMcMode::Front).is_err());

        params.skin_type = None;
        params.posture = Some("dance".to_string());
        assert!(translate(&params, SkinRenderMcMode::Front).is_err());
    }

    #[test]
    fn name_is_split_from_render_parameters() {
        // A numeric player name plus numeric render parameters must all parse (issue #49).
        let (name, params) =
            parse_name_and_params("name=0&width=512&definition=2.5&skinUrl=a").unwrap();
        assert_eq!(name.as_deref(), Some("0"));
        assert_eq!(params.skin_url.as_deref(), Some("a"));
        assert_eq!(params.definition, Some(2.5));
    }

    #[test]
    fn parse_name_and_params_rejects_bad_numbers() {
        assert!(parse_name_and_params("name=Steve&width=abc").is_err());
    }
}
