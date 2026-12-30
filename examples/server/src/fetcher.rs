use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use moka::future::Cache;
use reqwest::{redirect, Url};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};
use tracing::{debug, warn};

use crate::error::AppError;
use crate::target::{DisallowedAddress, LocalReadError, LocalTextureRoot, NetworkPolicy};

const MAX_IMAGE_MB: usize = 10;
const MAX_IMAGE_BYTES: usize = MAX_IMAGE_MB * 1024 * 1024;
/// Length of the padded base64 encoding of `MAX_IMAGE_BYTES`.
const MAX_IMAGE_BASE64_LEN: usize = MAX_IMAGE_BYTES.div_ceil(3) * 4;
/// Redirects followed after the initial request.
const MAX_TEXTURE_REDIRECTS: usize = 10;
pub const DEFAULT_MAX_DOWNLOADS: NonZeroUsize = NonZeroUsize::new(32).unwrap();
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Eidolon-Render-Server/1.0";

/// What client-supplied texture targets may reach beyond public http(s) hosts.
#[derive(Clone, Debug, Default)]
pub struct TextureAccess {
    pub networks: NetworkPolicy,
    /// Local file targets are rejected when unset.
    pub local_root: Option<LocalTextureRoot>,
}

/// Bounds of the in-memory texture cache. Whichever is reached first evicts entries; setting
/// either size to 0 disables caching.
#[derive(Clone, Copy, Debug)]
pub struct CacheLimits {
    pub max_entries: u64,
    pub max_bytes: u64,
    pub ttl: Duration,
}

#[cfg(test)]
pub const TEST_CACHE: CacheLimits = CacheLimits {
    max_entries: 100,
    max_bytes: 64 * 1024 * 1024,
    ttl: Duration::from_secs(60),
};

/// Texture bytes by URL, bounded by [`CacheLimits`].
#[derive(Clone)]
struct TextureCache {
    entries: Cache<String, Vec<u8>>,
    /// Inserting an entry of at least this size evicts right away.
    eager_eviction_size: u64,
}

impl TextureCache {
    /// Moka enforces a single capacity, so an entry weighs its size, but at least `min_weight`,
    /// an equal share of `max_bytes`: small entries then run into `max_entries`, large ones into
    /// `max_bytes`, and no mix of them exceeds either.
    fn new(limits: CacheLimits) -> Self {
        let min_weight = match limits.max_bytes.checked_div(limits.max_entries) {
            Some(share) => share.clamp(1, u32::MAX.into()) as u32,
            None => 1,
        };
        let capacity = u64::from(min_weight)
            .saturating_mul(limits.max_entries)
            .min(limits.max_bytes);
        let entries = Cache::builder()
            .weigher(move |url: &String, bytes: &Vec<u8>| {
                entry_size(url, bytes).map_or(u32::MAX, |size| size.max(min_weight))
            })
            .max_capacity(capacity)
            .time_to_live(limits.ttl)
            .build();
        Self {
            entries,
            eager_eviction_size: limits.max_bytes / 4096,
        }
    }

    async fn get(&self, url: &str) -> Option<Vec<u8>> {
        self.entries.get(url).await
    }

    async fn insert(&self, url: String, bytes: Vec<u8>) {
        // Moka could not count anything larger in full.
        let Some(size) = entry_size(&url, &bytes) else {
            return;
        };
        self.entries.insert(url, bytes).await;
        // Moka evicts in batches, after 64 to 384 inserts. That is cheap and exceeds the limit by
        // less than 10% (384 / 4096) for small entries, but by hundreds of MB for large ones.
        // Evicting at once takes a lock shared by all inserts, so only large entries do it.
        if u64::from(size) >= self.eager_eviction_size {
            self.entries.run_pending_tasks().await;
        }
    }
}

/// Size of a cache entry. The URL is chosen by the client and can itself be large.
fn entry_size(url: &str, bytes: &[u8]) -> Option<u32> {
    u32::try_from(url.len() + bytes.len()).ok()
}

/// Base URLs of the identity-provider APIs that resolve player names.
#[derive(Clone)]
struct ProfileApis {
    mojang_api: String,
    mojang_session: String,
    littleskin: String,
}

impl Default for ProfileApis {
    fn default() -> Self {
        Self {
            mojang_api: "https://api.mojang.com".to_string(),
            mojang_session: "https://sessionserver.mojang.com".to_string(),
            littleskin: "https://littleskin.cn/api/yggdrasil".to_string(),
        }
    }
}

#[derive(Clone)]
pub struct TextureFetcher {
    /// Downloads textures from untrusted URLs. Built from `access.networks`, so `access` must not
    /// change after construction.
    texture_client: reqwest::Client,
    /// One permit per texture download, held until its body has been read. The profile lookups of
    /// `api_client` do not take one.
    download_slots: Arc<Semaphore>,
    access: TextureAccess,
    /// Queries the fixed identity-provider APIs. Redirects are never
    /// followed, so a compromised provider cannot steer the server toward
    /// arbitrary addresses via a 3xx response.
    ///
    /// Unlike `texture_client`, this one deliberately keeps the system proxy and DNS resolver: its
    /// hosts are fixed rather than chosen by clients, so there is no target address to check, and
    /// deployments that reach the internet only through a proxy can still look up players.
    api_client: reqwest::Client,
    profile_apis: ProfileApis,
    cache: TextureCache,
}

impl TextureFetcher {
    pub fn new(cache: CacheLimits, access: TextureAccess) -> Self {
        let api_client = base_client_builder()
            .redirect(redirect::Policy::none())
            .build()
            .expect("Failed to initialize HTTP client");

        Self {
            texture_client: build_texture_client(&access.networks),
            download_slots: download_slots(DEFAULT_MAX_DOWNLOADS),
            access,
            api_client,
            profile_apis: ProfileApis::default(),
            cache: TextureCache::new(cache),
        }
    }

    /// Run up to `limit` texture downloads at a time, across all requests.
    pub fn with_max_downloads(mut self, limit: NonZeroUsize) -> Self {
        self.download_slots = download_slots(limit);
        self
    }

    /// Resolve player names against a local fixture instead of the real providers.
    #[cfg(test)]
    pub fn with_profile_api_base(mut self, base: &str) -> Self {
        self.profile_apis = ProfileApis {
            mojang_api: base.to_string(),
            mojang_session: base.to_string(),
            littleskin: base.to_string(),
        };
        self
    }

    pub async fn fetch(&self, target: &str) -> Result<Vec<u8>, AppError> {
        self.fetch_within(target, &ByteBudget::unlimited()).await
    }

    /// Fetch `target`, taking its size from `budget`. Fails as soon as the budget is exceeded, for
    /// http(s) targets before or while downloading.
    pub async fn fetch_within(
        &self,
        target: &str,
        budget: &ByteBudget,
    ) -> Result<Vec<u8>, AppError> {
        let target = target.trim();
        if target.is_empty() {
            return Err(AppError::BadRequest("Target URL is empty".to_string()));
        }

        // 1. Data URI (e.g. data:image/png;base64,...)
        if let Some(rest) = target.strip_prefix("data:") {
            if let Some((_, data)) = rest.split_once(";base64,") {
                return budget.charge(decode_data_uri_payload(data.trim())?);
            }
        }

        // 2. HTTP / HTTPS URL
        if let Some(url) = parse_http_url(target) {
            return self.fetch_url(target, url, budget).await;
        }

        // 3. Local file below the configured texture directory
        if let Some(root) = &self.access.local_root {
            return budget.charge(read_local_texture(root.clone(), target).await?);
        }

        Err(unsupported_target(
            target,
            "an http(s) URL or a base64 data URI",
        ))
    }

    async fn fetch_url(
        &self,
        target: &str,
        url: Url,
        budget: &ByteBudget,
    ) -> Result<Vec<u8>, AppError> {
        if let Some(cached) = self.cache.get(target).await {
            debug!("Texture cache hit: {}", target);
            return budget.charge(cached);
        }

        let blocked = || {
            warn!("Blocked texture target: {}", target);
            AppError::BadRequest(format!("Texture '{target}' points to a disallowed address"))
        };
        self.access
            .networks
            .check_url(&url)
            .map_err(|_| blocked())?;

        let _slot = acquire_slot(&self.download_slots).await?;

        debug!("Fetching texture from network: {}", target);
        let mut response = self.texture_client.get(url).send().await.map_err(|e| {
            if DisallowedAddress::caused(&e) {
                blocked()
            } else {
                AppError::FetchError(format!("Failed to request texture '{target}': {e}"))
            }
        })?;

        if !response.status().is_success() {
            return Err(AppError::FetchError(format!(
                "Failed to fetch texture '{target}': HTTP {}",
                response.status()
            )));
        }

        let too_large = || image_too_large(&format!("Texture '{target}'"));
        if let Some(length) = response.content_length() {
            if length > MAX_IMAGE_BYTES as u64 {
                return Err(too_large());
            }
            budget.check(length)?;
        }

        // Content-Length may be absent, so also stop as soon as the body outgrows either limit.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| {
            AppError::FetchError(format!("Failed to read response body for '{target}': {e}"))
        })? {
            if bytes.len() + chunk.len() > MAX_IMAGE_BYTES {
                return Err(too_large());
            }
            budget.take(chunk.len())?;
            bytes.extend_from_slice(&chunk);
        }

        self.cache.insert(target.to_string(), bytes.clone()).await;
        Ok(bytes)
    }

    /// Resolve player textures (skin, cape) and model type from official Mojang sessionserver API.
    pub async fn resolve_mojang_player(
        &self,
        name: &str,
    ) -> Result<(String, Option<String>, String, bool), AppError> {
        let encoded_name = url_encode(name.trim());
        let profile_url = format!(
            "{}/users/profiles/minecraft/{encoded_name}",
            self.profile_apis.mojang_api
        );
        let resp = self
            .api_client
            .get(&profile_url)
            .send()
            .await
            .map_err(|e| AppError::FetchError(format!("Mojang profile API request failed: {e}")))?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND
            || resp.status() == reqwest::StatusCode::NO_CONTENT
        {
            return Err(AppError::NotFound(format!(
                "Player {name} does not exist in Minecraft official server."
            )));
        }

        if resp.status() == reqwest::StatusCode::BAD_REQUEST {
            return Err(AppError::BadRequest(format!(
                "Invalid player name '{name}' for Minecraft official server."
            )));
        }

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::FetchError(
                "Mojang profile API rate limit exceeded (HTTP 429)".to_string(),
            ));
        }

        if !resp.status().is_success() {
            return Err(profile_response_error("Mojang profile API", resp.status()));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::FetchError(format!("Failed to read Mojang profile: {e}")))?;
        let info: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
            AppError::FetchError(format!("Failed to parse Mojang profile JSON: {e}"))
        })?;

        let player_id = info["id"]
            .as_str()
            .filter(|id| is_valid_player_id(id))
            .ok_or_else(|| AppError::NotFound(format!("Player {name} has no valid UUID")))?;
        let official_name = info["name"].as_str().unwrap_or(name).to_string();

        let session_url = format!(
            "{}/session/minecraft/profile/{player_id}",
            self.profile_apis.mojang_session
        );
        let session_resp = self
            .api_client
            .get(&session_url)
            .send()
            .await
            .map_err(|e| AppError::FetchError(format!("Mojang session API request failed: {e}")))?;

        if session_resp.status() == reqwest::StatusCode::NOT_FOUND
            || session_resp.status() == reqwest::StatusCode::NO_CONTENT
        {
            return Err(AppError::NotFound(format!(
                "Player {name} profile not found in Mojang session server."
            )));
        }

        if session_resp.status() == reqwest::StatusCode::BAD_REQUEST {
            return Err(AppError::BadRequest(format!(
                "Invalid UUID or parameters for Mojang session server for player '{name}'."
            )));
        }

        if session_resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::FetchError(
                "Mojang session API rate limit exceeded (HTTP 429)".to_string(),
            ));
        }

        if !session_resp.status().is_success() {
            return Err(profile_response_error(
                "Mojang session API",
                session_resp.status(),
            ));
        }

        let session_bytes = session_resp
            .bytes()
            .await
            .map_err(|e| AppError::FetchError(format!("Failed to read session bytes: {e}")))?;
        let session_info: serde_json::Value = serde_json::from_slice(&session_bytes)
            .map_err(|e| AppError::FetchError(format!("Failed to parse session JSON: {e}")))?;

        let (skin_url, cape_url, is_slim) =
            extract_textures_from_profile(&session_info, player_id)?;
        Ok((skin_url, cape_url, official_name, is_slim))
    }

    /// Resolve player textures (skin, cape) and model type from LittleSkin Yggdrasil API.
    pub async fn resolve_littleskin_player(
        &self,
        name: &str,
    ) -> Result<(String, Option<String>, String, bool), AppError> {
        let encoded_name = url_encode(name.trim());
        let profile_url = format!(
            "{}/api/users/profiles/minecraft/{encoded_name}",
            self.profile_apis.littleskin
        );
        let resp = self
            .api_client
            .get(&profile_url)
            .send()
            .await
            .map_err(|e| {
                AppError::FetchError(format!("LittleSkin profile API request failed: {e}"))
            })?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND
            || resp.status() == reqwest::StatusCode::NO_CONTENT
        {
            return Err(AppError::NotFound(format!(
                "Player {name} does not exist in LittleSkin."
            )));
        }

        if resp.status() == reqwest::StatusCode::BAD_REQUEST {
            return Err(AppError::BadRequest(format!(
                "Invalid player name '{name}' for LittleSkin."
            )));
        }

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::FetchError(
                "LittleSkin profile API rate limit exceeded (HTTP 429)".to_string(),
            ));
        }

        if !resp.status().is_success() {
            return Err(profile_response_error(
                "LittleSkin profile API",
                resp.status(),
            ));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::FetchError(format!("Failed to read LittleSkin profile: {e}")))?;
        let info: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
            AppError::FetchError(format!("Failed to parse LittleSkin profile JSON: {e}"))
        })?;

        let player_id = info["id"]
            .as_str()
            .filter(|id| is_valid_player_id(id))
            .ok_or_else(|| {
                AppError::NotFound(format!("Player {name} does not exist in LittleSkin."))
            })?;
        let official_name = info["name"].as_str().unwrap_or(name).to_string();

        let session_url = format!(
            "{}/sessionserver/session/minecraft/profile/{player_id}",
            self.profile_apis.littleskin
        );
        let session_resp = self
            .api_client
            .get(&session_url)
            .send()
            .await
            .map_err(|e| {
                AppError::FetchError(format!("LittleSkin session API request failed: {e}"))
            })?;

        if session_resp.status() == reqwest::StatusCode::NOT_FOUND
            || session_resp.status() == reqwest::StatusCode::NO_CONTENT
        {
            return Err(AppError::NotFound(format!(
                "LittleSkin player {name} session profile not found."
            )));
        }

        if session_resp.status() == reqwest::StatusCode::BAD_REQUEST {
            return Err(AppError::BadRequest(format!(
                "Invalid UUID or parameters for LittleSkin session server for player '{name}'."
            )));
        }

        if session_resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::FetchError(
                "LittleSkin session API rate limit exceeded (HTTP 429)".to_string(),
            ));
        }

        if !session_resp.status().is_success() {
            return Err(profile_response_error(
                "LittleSkin session API",
                session_resp.status(),
            ));
        }

        let session_bytes = session_resp.bytes().await.map_err(|e| {
            AppError::FetchError(format!("Failed to read LittleSkin session bytes: {e}"))
        })?;
        let session_info: serde_json::Value =
            serde_json::from_slice(&session_bytes).map_err(|e| {
                AppError::FetchError(format!("Failed to parse LittleSkin session JSON: {e}"))
            })?;

        let (skin_url, cape_url, is_slim) =
            extract_textures_from_profile(&session_info, player_id)?;
        Ok((skin_url, cape_url, official_name, is_slim))
    }
}

/// Bytes that the textures of one request may still take up, shared by its concurrent fetches.
pub struct ByteBudget {
    limit_mb: usize,
    remaining: AtomicUsize,
}

impl ByteBudget {
    pub fn new(limit_mb: NonZeroUsize) -> Self {
        let limit_mb = limit_mb.get();
        Self {
            limit_mb,
            remaining: AtomicUsize::new(limit_mb.saturating_mul(1024 * 1024)),
        }
    }

    fn unlimited() -> Self {
        Self::new(NonZeroUsize::MAX)
    }

    /// Fail if `bytes` more would exceed the budget, without taking them.
    fn check(&self, bytes: u64) -> Result<(), AppError> {
        if bytes > self.remaining.load(Ordering::Relaxed) as u64 {
            return Err(self.exceeded());
        }
        Ok(())
    }

    fn take(&self, bytes: usize) -> Result<(), AppError> {
        self.remaining
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |remaining| {
                remaining.checked_sub(bytes)
            })
            .map(|_| ())
            .map_err(|_| self.exceeded())
    }

    /// Take the size of an already loaded texture.
    fn charge(&self, texture: Vec<u8>) -> Result<Vec<u8>, AppError> {
        self.take(texture.len())?;
        Ok(texture)
    }

    fn exceeded(&self) -> AppError {
        AppError::BadRequest(format!(
            "Textures exceed a combined size of {}MB",
            self.limit_mb
        ))
    }
}

/// Global budget over the total bytes of textures kept alive by in-flight render requests.
///
/// The per-scene [`ByteBudget`] bounds one request's textures while they download; this bounds the
/// sum of every request's resolved textures that have not been rendered yet, so a handful of
/// large scenes cannot exhaust memory. Permits are MiB-granular: a request holds one permit per
/// MiB of resolved texture it keeps alive, and releases them when the resolved textures are
/// dropped after the render completes. This replaces a pure queue-length limit with a
/// byte-weighted one.
#[derive(Clone)]
pub struct GlobalByteBudget {
    permits: Arc<Semaphore>,
    total_permits: u32,
}

const BYTES_PER_PERMIT: usize = 1024 * 1024;

impl GlobalByteBudget {
    pub fn new(max_mb: NonZeroUsize) -> Self {
        let total_permits = max_mb.get().clamp(1, Semaphore::MAX_PERMITS) as u32;
        Self {
            permits: Arc::new(Semaphore::new(total_permits as usize)),
            total_permits,
        }
    }

    /// Reserve `bytes` worth of the global budget, returning a permit held until it is dropped.
    pub async fn reserve(&self, bytes: usize) -> Result<OwnedSemaphorePermit, AppError> {
        let permits = bytes.div_ceil(BYTES_PER_PERMIT).max(1) as u32;
        // A single texture larger than the whole budget can never acquire its permits; reject it
        // up front instead of blocking forever.
        if permits > self.total_permits {
            return Err(AppError::BadRequest(format!(
                "texture requires {permits} MiB, exceeding the {}-MiB byte budget",
                self.total_permits
            )));
        }
        self.permits
            .clone()
            .acquire_many_owned(permits)
            .await
            .map_err(|_| AppError::Internal("texture byte budget closed".to_string()))
    }
}

/// Bounds of what a single scene request may fetch.
#[derive(Clone, Copy, Debug)]
pub struct SceneLimits {
    /// Textures fetched at a time, so that one scene cannot take every download slot.
    pub concurrent_downloads: NonZeroUsize,
    /// Combined size of all textures.
    pub max_mb: NonZeroUsize,
}

impl Default for SceneLimits {
    fn default() -> Self {
        Self {
            concurrent_downloads: NonZeroUsize::new(8).unwrap(),
            max_mb: NonZeroUsize::new(64).unwrap(),
        }
    }
}

pub async fn acquire_slot(slots: &Semaphore) -> Result<SemaphorePermit<'_>, AppError> {
    slots
        .acquire()
        .await
        .map_err(|e| AppError::Internal(format!("Texture download slots closed: {e}")))
}

pub fn download_slots(limit: NonZeroUsize) -> Arc<Semaphore> {
    Arc::new(Semaphore::new(limit.get().min(Semaphore::MAX_PERMITS)))
}

fn base_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
}

/// Client for untrusted texture URLs. `networks` checks host names as they are resolved and the
/// target of each redirect; the caller must check the initial URL.
fn build_texture_client(networks: &NetworkPolicy) -> reqwest::Client {
    let redirect_policy = networks.clone();
    base_client_builder()
        // A proxy would resolve host names itself, out of reach of the policy.
        .no_proxy()
        .dns_resolver(Arc::new(networks.clone()))
        .redirect(redirect::Policy::custom(move |attempt| {
            // `previous` starts with the initial URL, so its length counts this redirect too.
            if attempt.previous().len() > MAX_TEXTURE_REDIRECTS {
                return attempt.error("too many redirects");
            }
            match redirect_policy.check_url(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        }))
        .build()
        .expect("Failed to initialize texture HTTP client")
}

fn unsupported_target(target: &str, expected: &str) -> AppError {
    warn!("Unsupported texture target: {}", target);
    AppError::BadRequest(format!("Target must be {expected}: '{target}'"))
}

fn image_too_large(subject: &str) -> AppError {
    AppError::BadRequest(format!(
        "{subject} exceeds maximum size of {MAX_IMAGE_MB}MB"
    ))
}

fn parse_http_url(target: &str) -> Option<Url> {
    Url::parse(target)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

fn decode_data_uri_payload(data: &str) -> Result<Vec<u8>, AppError> {
    let too_large = || image_too_large("Texture data URI");
    // Bound the encoded length first, so an oversized payload is never decoded.
    if data.len() > MAX_IMAGE_BASE64_LEN {
        return Err(too_large());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| AppError::BadRequest(format!("Invalid base64 data URI: {e}")))?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

async fn read_local_texture(root: LocalTextureRoot, target: &str) -> Result<Vec<u8>, AppError> {
    debug!("Loading texture from local file: {}", target);
    let path = target.to_string();
    let result = tokio::task::spawn_blocking(move || root.read(&path, MAX_IMAGE_BYTES))
        .await
        .map_err(|e| AppError::Internal(format!("Local texture read failed: {e}")))?;
    result.map_err(|e| match e {
        LocalReadError::Unavailable => unsupported_target(
            target,
            "an http(s) URL, a base64 data URI, or a file in the texture directory",
        ),
        LocalReadError::TooLarge => image_too_large(&format!("Texture '{target}'")),
    })
}

/// Accept a texture URL from an identity profile only if it is http(s). Profile contents are
/// remote input: they must not name local files, even when a texture directory is configured.
fn profile_texture_url(url: &str) -> Result<String, AppError> {
    parse_http_url(url).map(String::from).ok_or_else(|| {
        AppError::BadRequest("Player profile contains an invalid texture URL".to_string())
    })
}

/// Build the error for a failed identity-provider response, spelling out when
/// the failure is a redirect the server refuses to follow.
fn profile_response_error(api: &str, status: reqwest::StatusCode) -> AppError {
    if status.is_redirection() {
        AppError::FetchError(format!(
            "{api} returned a redirect (HTTP {status}); refusing to follow it"
        ))
    } else {
        AppError::FetchError(format!(
            "{api} returned error HTTP {status}: {}",
            status.canonical_reason().unwrap_or("")
        ))
    }
}

fn extract_textures_from_profile(
    session_info: &serde_json::Value,
    player_id: &str,
) -> Result<(String, Option<String>, bool), AppError> {
    if let Some(properties) = session_info["properties"].as_array() {
        for prop in properties {
            if prop["name"].as_str() == Some("textures") {
                if let Some(val_b64) = prop["value"].as_str() {
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(val_b64)
                        .map_err(|e| {
                            AppError::FetchError(format!("Invalid texture base64: {e}"))
                        })?;
                    let text_val: serde_json::Value = serde_json::from_slice(&decoded)
                        .map_err(|e| AppError::FetchError(format!("Invalid texture JSON: {e}")))?;

                    let (skin_url, is_slim) = if let Some(skin_url) =
                        text_val["textures"]["SKIN"]["url"].as_str()
                    {
                        let is_slim = text_val["textures"]["SKIN"]["metadata"]["model"]
                            .as_str()
                            .map(|m| m.eq_ignore_ascii_case("slim"))
                            .unwrap_or(false);
                        (profile_texture_url(skin_url)?, is_slim)
                    } else {
                        // Fallback to official default Steve/Alex texture based on player UUID
                        let is_slim = default_model_is_alex(player_id);
                        let fallback_url = if is_slim {
                            "https://textures.minecraft.net/texture/88a95d732e79ced2b24b426e2e5055fa08f1b626d37fa10b93081e646fd1a46b".to_string()
                        } else {
                            "https://textures.minecraft.net/texture/1a4af718455d4aab528e7a61f86fa25e6a369d1768dcb13f7df319a71824766".to_string()
                        };
                        (fallback_url, is_slim)
                    };

                    let cape_url = text_val["textures"]["CAPE"]["url"]
                        .as_str()
                        .map(profile_texture_url)
                        .transpose()?;

                    return Ok((skin_url, cape_url, is_slim));
                }
            }
        }
    }

    // If profile has no properties or no textures property, fallback to default Steve/Alex based on UUID
    let is_slim = default_model_is_alex(player_id);
    let fallback_url = if is_slim {
        "https://textures.minecraft.net/texture/88a95d732e79ced2b24b426e2e5055fa08f1b626d37fa10b93081e646fd1a46b".to_string()
    } else {
        "https://textures.minecraft.net/texture/1a4af718455d4aab528e7a61f86fa25e6a369d1768dcb13f7df319a71824766".to_string()
    };
    Ok((fallback_url, None, is_slim))
}

/// Validate a Minecraft player ID returned by a profile API: a 32-character
/// hexadecimal UUID, optionally with dashes. Rejects anything else before the
/// value is embedded into downstream request URLs.
fn is_valid_player_id(id: &str) -> bool {
    let clean = id.replace('-', "");
    clean.len() == 32 && clean.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn default_model_is_alex(player_id: &str) -> bool {
    let clean = player_id.replace('-', "");
    if clean.len() != 32 {
        return false;
    }
    if let (Ok(msb), Ok(lsb)) = (
        u64::from_str_radix(&clean[0..16], 16),
        u64::from_str_radix(&clean[16..32], 16),
    ) {
        let hash = (msb >> 32) ^ msb ^ (lsb >> 32) ^ lsb;
        (hash & 1) == 1
    } else {
        false
    }
}

fn url_encode(input: &str) -> String {
    let mut encoded = String::new();
    for byte in input.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(encoded, "%{:02X}", byte);
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// HTTP fixture on 127.0.0.1 that answers every connection with `head`, followed by
    /// `body_chunks` chunks of 64 KiB. Counts the connections and body bytes it handled.
    struct HttpFixture {
        port: u16,
        connections: Arc<AtomicUsize>,
        body_sent: Arc<AtomicUsize>,
    }

    impl HttpFixture {
        async fn start(head: String, body_chunks: usize) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let connections = Arc::new(AtomicUsize::new(0));
            let body_sent = Arc::new(AtomicUsize::new(0));
            let (connection_count, sent_count) = (connections.clone(), body_sent.clone());
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    connection_count.fetch_add(1, Ordering::SeqCst);
                    let (head, sent_count) = (head.clone(), sent_count.clone());
                    tokio::spawn(async move {
                        let mut request = [0u8; 4096];
                        let _ = stream.read(&mut request).await;
                        if stream.write_all(head.as_bytes()).await.is_err() {
                            return;
                        }
                        let chunk = vec![0u8; 64 * 1024];
                        for _ in 0..body_chunks {
                            if stream.write_all(&chunk).await.is_err() {
                                return;
                            }
                            sent_count.fetch_add(chunk.len(), Ordering::SeqCst);
                        }
                    });
                }
            });
            Self {
                port,
                connections,
                body_sent,
            }
        }

        async fn redirecting_to(location: &str) -> Self {
            let head = format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            );
            Self::start(head, 0).await
        }

        fn base(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }

        fn url(&self) -> String {
            format!("{}/skin.png", self.base())
        }

        fn connections(&self) -> usize {
            self.connections.load(Ordering::SeqCst)
        }
    }

    const EMPTY_OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    const UNSIZED_OK: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";

    /// Assert that `$result` is the given `AppError` variant with a message containing `$expected`.
    macro_rules! assert_error {
        ($result:expr, $variant:ident, $expected:expr $(,)?) => {{
            let (result, expected) = ($result, $expected);
            assert!(
                matches!(&result, Err(AppError::$variant(message)) if message.contains(expected)),
                "expected {} containing {expected:?}, got {result:?}",
                stringify!($variant)
            );
        }};
    }

    #[test]
    fn test_url_encode() {
        assert_eq!(url_encode("Steve"), "Steve");
        assert_eq!(url_encode("Steve 1"), "Steve%201");
        assert_eq!(url_encode("Alex/Steve"), "Alex%2FSteve");
        assert_eq!(url_encode("冰"), "%E5%86%B0");
    }

    #[test]
    fn test_is_valid_player_id() {
        // 32 hex characters without dashes
        assert!(is_valid_player_id("00000000000000000000000000000001"));
        // Standard dashed UUID form
        assert!(is_valid_player_id("069a79f4-44e9-4726-a5be-fca90e38aaf5"));
        // Wrong length, non-hex, and junk are rejected
        assert!(!is_valid_player_id("069a79f4"));
        assert!(!is_valid_player_id("zzza79f4-44e9-4726-a5be-fca90e38aaf5"));
        assert!(!is_valid_player_id(""));
        assert!(!is_valid_player_id("../../etc/passwd"));
    }

    #[test]
    fn test_default_model_is_alex() {
        // Test deterministic UUID hash calculation
        let alex_uuid = "00000000000000000000000000000001";
        let steve_uuid = "00000000000000000000000000000002";
        assert!(default_model_is_alex(alex_uuid));
        assert!(!default_model_is_alex(steve_uuid));
    }

    #[test]
    fn test_extract_textures_missing_skin_fallback() {
        let alex_uuid = "00000000000000000000000000000001";
        // Profile with empty properties
        let empty_profile = serde_json::json!({
            "id": alex_uuid,
            "name": "TestAlex",
            "properties": []
        });

        let (skin_url, cape_url, is_slim) =
            extract_textures_from_profile(&empty_profile, alex_uuid).unwrap();
        assert!(skin_url.contains("textures.minecraft.net"));
        assert_eq!(cape_url, None);
        assert!(is_slim);

        // Profile with missing properties field entirely
        let no_prop_profile = serde_json::json!({
            "id": alex_uuid,
            "name": "TestAlex"
        });
        let (skin_url2, cape_url2, is_slim2) =
            extract_textures_from_profile(&no_prop_profile, alex_uuid).unwrap();
        assert!(skin_url2.contains("textures.minecraft.net"));
        assert_eq!(cape_url2, None);
        assert!(is_slim2);
    }

    #[tokio::test]
    async fn test_api_client_rejects_redirect() {
        let target = HttpFixture::start(EMPTY_OK.to_string(), 0).await;
        let origin = HttpFixture::redirecting_to(&target.url()).await;

        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        let resp = fetcher.api_client.get(origin.url()).send().await.unwrap();

        // The 3xx response itself is returned instead of being followed.
        assert_eq!(resp.status(), reqwest::StatusCode::FOUND);
        assert_eq!(resp.url().as_str(), origin.url());
        assert_eq!(target.connections(), 0, "redirect target was contacted");
    }

    #[tokio::test]
    async fn test_mojang_profile_rejects_cross_domain_redirect() {
        let target = HttpFixture::start(EMPTY_OK.to_string(), 0).await;
        let origin = HttpFixture::redirecting_to(&target.url()).await;
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default())
            .with_profile_api_base(&origin.base());

        assert_error!(
            fetcher.resolve_mojang_player("Steve").await,
            FetchError,
            "refusing to follow"
        );
        assert_eq!(target.connections(), 0, "redirect target was contacted");
    }

    #[tokio::test]
    async fn test_mojang_profile_rejects_same_host_redirect() {
        // The relative location points back at the fixture, so following it would connect again.
        let origin = HttpFixture::redirecting_to("/moved").await;
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default())
            .with_profile_api_base(&origin.base());

        assert_error!(
            fetcher.resolve_mojang_player("Steve").await,
            FetchError,
            "refusing to follow"
        );
        assert_eq!(origin.connections(), 1);
    }

    fn size_limit_message() -> String {
        format!("exceeds maximum size of {MAX_IMAGE_MB}MB")
    }

    fn allowing(networks: &[&str]) -> TextureAccess {
        let blocks = networks.iter().map(|n| n.parse().unwrap()).collect();
        TextureAccess {
            networks: NetworkPolicy::new(blocks),
            local_root: None,
        }
    }

    fn fetcher_allowing(networks: &[&str]) -> TextureFetcher {
        TextureFetcher::new(TEST_CACHE, allowing(networks))
    }

    #[tokio::test]
    async fn test_fetch_never_contacts_disallowed_hosts() {
        let fixture = HttpFixture::start(EMPTY_OK.to_string(), 0).await;
        let port = fixture.port;
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        for host in [
            "127.0.0.1",
            "127.1",
            "2130706433",
            "0x7f000001",
            "0177.0.0.1",
            "127.0.0.1.",
            "user:pass@127.0.0.1",
            "0.0.0.0",
            "[::ffff:127.0.0.1]",
            "[::1]",
            // Host names go through DNS and are judged by what they resolve to.
            "localhost",
            "LOCALHOST",
        ] {
            let target = format!("http://{host}:{port}/skin.png");
            assert_error!(
                fetcher.fetch(&target).await,
                BadRequest,
                "disallowed address"
            );
        }
        for target in [
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5:6379/",
            "https://192.168.1.1/",
            "HTTP://169.254.169.254/",
        ] {
            assert_error!(
                fetcher.fetch(target).await,
                BadRequest,
                "disallowed address"
            );
        }
        assert_eq!(fixture.connections(), 0);
    }

    #[tokio::test]
    async fn test_fetch_allows_configured_networks() {
        let fixture = HttpFixture::start(UNSIZED_OK.to_string(), 1).await;
        let fetcher = fetcher_allowing(&["127.0.0.0/8", "::1"]);
        assert_eq!(fetcher.fetch(&fixture.url()).await.unwrap().len(), 65536);
        let by_name = format!("http://localhost:{}/skin.png", fixture.port);
        assert_eq!(fetcher.fetch(&by_name).await.unwrap().len(), 65536);
    }

    #[tokio::test]
    async fn test_fetch_checks_every_redirect() {
        let internal = HttpFixture::start(EMPTY_OK.to_string(), 0).await;
        // Only 127.0.0.1 is allowed, so the redirecting host itself passes the check.
        let fetcher = fetcher_allowing(&["127.0.0.1"]);
        for location in [
            "http://169.254.169.254/latest/meta-data/".to_string(),
            format!("http://127.0.0.2:{}/", internal.port),
            format!("http://[::ffff:127.0.0.2]:{}/", internal.port),
        ] {
            let first = HttpFixture::redirecting_to(&location).await;
            assert_error!(
                fetcher.fetch(&first.url()).await,
                BadRequest,
                "disallowed address"
            );
            assert_eq!(first.connections(), 1);
        }
        assert_eq!(internal.connections(), 0);

        // A permitted redirect target is still followed, including through a second hop.
        let last = HttpFixture::start(UNSIZED_OK.to_string(), 1).await;
        let middle = HttpFixture::redirecting_to(&last.url()).await;
        let first = HttpFixture::redirecting_to(&middle.url()).await;
        assert_eq!(fetcher.fetch(&first.url()).await.unwrap().len(), 65536);
    }

    #[tokio::test]
    async fn test_fetch_follows_at_most_ten_redirects() {
        let fetcher = fetcher_allowing(&["127.0.0.1"]);
        let last = HttpFixture::start(UNSIZED_OK.to_string(), 1).await;
        let mut url = last.url();
        for _ in 0..MAX_TEXTURE_REDIRECTS {
            url = HttpFixture::redirecting_to(&url).await.url();
        }
        assert_eq!(fetcher.fetch(&url).await.unwrap().len(), 65536);

        let one_too_many = HttpFixture::redirecting_to(&url).await.url();
        assert!(matches!(
            fetcher.fetch(&one_too_many).await,
            Err(AppError::FetchError(_))
        ));
        assert_eq!(last.connections(), 1);
    }

    #[tokio::test]
    async fn test_fetch_stops_oversized_http_bodies() {
        let fetcher = fetcher_allowing(&["127.0.0.1"]);

        // Declared up front: rejected without waiting for a body that never arrives.
        let declared = HttpFixture::start(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                MAX_IMAGE_BYTES + 1
            ),
            0,
        )
        .await;
        assert_error!(
            fetcher.fetch(&declared.url()).await,
            BadRequest,
            &size_limit_message(),
        );

        // Undeclared: aborted while streaming, well before all 256 MiB have been sent.
        let undeclared = HttpFixture::start(UNSIZED_OK.to_string(), 4096).await;
        assert_error!(
            fetcher.fetch(&undeclared.url()).await,
            BadRequest,
            &size_limit_message(),
        );
        assert!(undeclared.body_sent.load(Ordering::SeqCst) < 64 * 1024 * 1024);

        // Exactly the limit still passes.
        let exact = HttpFixture::start(UNSIZED_OK.to_string(), MAX_IMAGE_BYTES / 65536).await;
        assert_eq!(
            fetcher.fetch(&exact.url()).await.unwrap().len(),
            MAX_IMAGE_BYTES
        );
    }

    #[tokio::test]
    async fn test_fetch_within_stops_at_the_shared_budget() {
        let fetcher = fetcher_allowing(&["127.0.0.1"]);
        let mb = |n| NonZeroUsize::new(n).unwrap();
        let exceeded = "combined size of 1MB";

        // Declared up front: rejected without waiting for a body that never arrives, although
        // the texture on its own would be small enough.
        let declared = HttpFixture::start(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                1024 * 1024 + 1
            ),
            0,
        )
        .await;
        let budget = ByteBudget::new(mb(1));
        let result = fetcher.fetch_within(&declared.url(), &budget).await;
        assert_error!(result, BadRequest, exceeded);

        // Undeclared: aborted while streaming, well before all 256 MiB have been sent.
        let undeclared = HttpFixture::start(UNSIZED_OK.to_string(), 4096).await;
        let budget = ByteBudget::new(mb(1));
        let result = fetcher.fetch_within(&undeclared.url(), &budget).await;
        assert_error!(result, BadRequest, exceeded);
        assert!(undeclared.body_sent.load(Ordering::SeqCst) < 64 * 1024 * 1024);

        // Downloads, cache hits, and data URIs all count: 12 + 3 + 1 times 64 KiB fill 1 MB.
        let budget = ByteBudget::new(mb(1));
        let large = HttpFixture::start(UNSIZED_OK.to_string(), 12).await;
        let small = HttpFixture::start(UNSIZED_OK.to_string(), 1).await;
        fetcher.fetch_within(&large.url(), &budget).await.unwrap();
        for _ in 0..3 {
            fetcher.fetch_within(&small.url(), &budget).await.unwrap();
        }
        assert_eq!(small.connections(), 1);
        let payload = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 65536]);
        let data_uri = format!("data:image/png;base64,{payload}");
        fetcher.fetch_within(&data_uri, &budget).await.unwrap();
        for target in [small.url(), data_uri] {
            let result = fetcher.fetch_within(&target, &budget).await;
            assert_error!(result, BadRequest, exceeded);
        }
    }

    #[tokio::test]
    async fn test_fetch_limits_data_uris() {
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        let data_uri = |len: usize| {
            let payload = base64::engine::general_purpose::STANDARD.encode(vec![0u8; len]);
            format!("data:image/png;base64,{payload}")
        };
        let accepted = fetcher.fetch(&data_uri(MAX_IMAGE_BYTES)).await.unwrap();
        assert_eq!(accepted.len(), MAX_IMAGE_BYTES);
        for len in [
            MAX_IMAGE_BYTES + 1,
            MAX_IMAGE_BYTES + 2,
            MAX_IMAGE_BYTES + 3,
        ] {
            assert_error!(
                fetcher.fetch(&data_uri(len)).await,
                BadRequest,
                &size_limit_message(),
            );
        }
    }

    #[tokio::test]
    async fn test_fetch_rejects_local_paths_by_default() {
        let existing = std::env::current_exe().unwrap();
        let fetcher = TextureFetcher::new(TEST_CACHE, TextureAccess::default());
        for target in [existing.to_str().unwrap(), "Cargo.toml", "/nonexistent"] {
            assert_error!(fetcher.fetch(target).await, BadRequest, "Target must be");
        }
    }

    #[tokio::test]
    async fn test_fetch_confines_local_paths_to_texture_dir() {
        // The crate directory stands in for the texture directory.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let access = TextureAccess {
            networks: NetworkPolicy::default(),
            local_root: Some(LocalTextureRoot::new(&root).unwrap()),
        };
        let fetcher = TextureFetcher::new(TEST_CACHE, access);
        let manifest = std::fs::read(root.join("Cargo.toml")).unwrap();
        assert_eq!(fetcher.fetch("Cargo.toml").await.unwrap(), manifest);
        for target in ["../../Cargo.toml", "/etc/passwd", "missing.png"] {
            assert_error!(fetcher.fetch(target).await, BadRequest, "Target must be");
        }
    }

    #[test]
    fn test_extract_textures_rejects_non_http_urls() {
        let player_id = "00000000000000000000000000000001";
        let extract = |textures: serde_json::Value| {
            let value = base64::engine::general_purpose::STANDARD
                .encode(serde_json::json!({ "textures": textures }).to_string());
            let profile = serde_json::json!({
                "properties": [{ "name": "textures", "value": value }]
            });
            extract_textures_from_profile(&profile, player_id)
        };
        let public = "https://textures.minecraft.net/texture/abc";

        let (skin, cape, _) = extract(serde_json::json!({
            "SKIN": { "url": public }, "CAPE": { "url": public }
        }))
        .unwrap();
        assert_eq!(skin, public);
        assert_eq!(cape.as_deref(), Some(public));

        for url in [
            "/etc/passwd",
            "skins/logo.png",
            "file:///etc/passwd",
            "data:image/png;base64,AAAA",
        ] {
            for textures in [
                serde_json::json!({ "SKIN": { "url": url } }),
                serde_json::json!({ "SKIN": { "url": public }, "CAPE": { "url": url } }),
            ] {
                assert!(
                    matches!(extract(textures), Err(AppError::BadRequest(_))),
                    "{url}"
                );
            }
        }
    }

    /// Entry count and total size, keys included, of what `cache` holds.
    fn cache_usage(cache: &TextureCache) -> (usize, usize) {
        cache
            .entries
            .iter()
            .fold((0, 0), |(entries, size), (key, bytes)| {
                (entries + 1, size + key.len() + bytes.len())
            })
    }

    #[tokio::test]
    async fn test_cache_stays_within_byte_limit() {
        let fixture = HttpFixture::start(UNSIZED_OK.to_string(), MAX_IMAGE_BYTES / 65536).await;
        let max_bytes = 3 * MAX_IMAGE_BYTES as u64;
        let limits = CacheLimits {
            max_entries: 2048,
            max_bytes,
            ttl: Duration::from_secs(60),
        };
        let fetcher = TextureFetcher::new(limits, allowing(&["127.0.0.1"]));
        for i in 0..12 {
            let bytes = fetcher.fetch(&format!("{}?{i}", fixture.url())).await;
            assert_eq!(bytes.unwrap().len(), MAX_IMAGE_BYTES);
            let (_, size) = cache_usage(&fetcher.cache);
            assert!(size as u64 <= max_bytes, "{size} bytes cached");
        }
        assert!(cache_usage(&fetcher.cache).0 > 0);
    }

    #[tokio::test]
    async fn test_cache_limits_hold_for_any_entry_size() {
        for (max_entries, max_bytes, entry_size, expected) in [
            // Small entries are bounded by their number, large ones by their size.
            (8, 8000, 10, 8),
            (8, 8000, 1000, 8),
            (8, 8000, 2000, 4),
            (7, 8000, 10, 7),
            // An entry larger than the whole cache is not kept.
            (8, 8000, 8001, 0),
            (0, 8000, 10, 0),
            (8, 0, 10, 0),
            // The equal share per entry (8 GiB) exceeds the largest weight Moka can express.
            (2, 1 << 34, 10, 2),
        ] {
            let cache = TextureCache::new(CacheLimits {
                max_entries,
                max_bytes,
                ttl: Duration::from_secs(60),
            });
            for i in 0..100 {
                // Two-byte keys, counted as part of the entry.
                let bytes = vec![0; usize::saturating_sub(entry_size, 2)];
                cache.insert(format!("{i:02}"), bytes).await;
            }
            cache.entries.run_pending_tasks().await;
            let (entries, size) = cache_usage(&cache);
            let case = (max_entries, max_bytes, entry_size);
            assert_eq!(entries, expected, "{case:?}");
            assert!(size as u64 <= max_bytes, "{case:?}: {size} bytes cached");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn test_cache_overshoots_by_less_than_ten_percent_between_evictions() {
        let max_bytes = 4096 * 1024;
        let cache = TextureCache::new(CacheLimits {
            max_entries: 100_000,
            max_bytes,
            ttl: Duration::from_secs(60),
        });
        let mut inserts = tokio::task::JoinSet::new();
        for task in 0..16 {
            let cache = cache.clone();
            inserts.spawn(async move {
                for i in 0..1000 {
                    // Just below the size that evicts at once.
                    let url = format!("{task:02}/{i:03}");
                    let bytes = vec![0; 1023 - url.len()];
                    cache.insert(url, bytes).await;
                    if i % 50 == 0 {
                        let (_, size) = cache_usage(&cache);
                        assert!(size as u64 <= max_bytes * 11 / 10, "{size} bytes cached");
                    }
                }
            });
        }
        while let Some(result) = inserts.join_next().await {
            result.unwrap();
        }
    }

    #[tokio::test]
    async fn test_cache_counts_keys_towards_the_byte_limit() {
        let cache = TextureCache::new(CacheLimits {
            max_entries: 100,
            max_bytes: 10_000,
            ttl: Duration::from_secs(60),
        });
        for i in 0..100 {
            cache.insert(format!("{i:01000}"), Vec::new()).await;
        }
        cache.entries.run_pending_tasks().await;
        assert_eq!(cache_usage(&cache), (10, 10_000));
    }

    #[tokio::test]
    async fn test_cache_serves_repeats_until_ttl_expires() {
        let fixture = HttpFixture::start(UNSIZED_OK.to_string(), 1).await;
        let limits = CacheLimits {
            ttl: Duration::from_millis(500),
            ..TEST_CACHE
        };
        let fetcher = TextureFetcher::new(limits, allowing(&["127.0.0.1"]));
        for _ in 0..3 {
            fetcher.fetch(&fixture.url()).await.unwrap();
        }
        assert_eq!(fixture.connections(), 1);
        tokio::time::sleep(Duration::from_millis(700)).await;
        fetcher.fetch(&fixture.url()).await.unwrap();
        assert_eq!(fixture.connections(), 2);
    }
}
