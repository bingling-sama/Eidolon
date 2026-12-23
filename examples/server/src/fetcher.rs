use std::path::Path;
use std::time::Duration;

use base64::Engine;
use moka::future::Cache;
use tracing::{debug, warn};

use crate::error::AppError;

const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024; // 10 MB
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Eidolon-Render-Server/1.0";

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
    /// Downloads textures from untrusted URLs. Redirects are followed by
    /// default; destination validation for this path is tracked by issue #58.
    texture_client: reqwest::Client,
    /// Queries the fixed identity-provider APIs. Redirects are never
    /// followed, so a compromised provider cannot steer the server toward
    /// arbitrary addresses via a 3xx response.
    api_client: reqwest::Client,
    profile_apis: ProfileApis,
    cache: Cache<String, Vec<u8>>,
}

impl TextureFetcher {
    pub fn new(max_cache_entries: u64, ttl_secs: u64) -> Self {
        let texture_client = base_client_builder()
            .build()
            .expect("Failed to initialize HTTP client");
        let api_client = base_client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("Failed to initialize HTTP client");

        let cache = Cache::builder()
            .max_capacity(max_cache_entries)
            .time_to_live(Duration::from_secs(ttl_secs))
            .build();

        Self {
            texture_client,
            api_client,
            profile_apis: ProfileApis::default(),
            cache,
        }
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
        let target = target.trim();
        if target.is_empty() {
            return Err(AppError::BadRequest("Target URL is empty".to_string()));
        }

        // 1. Data URI (e.g. data:image/png;base64,...)
        if let Some(rest) = target.strip_prefix("data:") {
            if let Some((_, data)) = rest.split_once(";base64,") {
                return base64::engine::general_purpose::STANDARD
                    .decode(data.trim())
                    .map_err(|e| AppError::BadRequest(format!("Invalid base64 data URI: {e}")));
            }
        }

        // 2. HTTP / HTTPS URL
        if target.starts_with("http://") || target.starts_with("https://") {
            if let Some(cached) = self.cache.get(target).await {
                debug!("Texture cache hit: {}", target);
                return Ok(cached);
            }

            debug!("Fetching texture from network: {}", target);
            let response = self.texture_client.get(target).send().await.map_err(|e| {
                AppError::FetchError(format!("Failed to request texture '{target}': {e}"))
            })?;

            if !response.status().is_success() {
                return Err(AppError::FetchError(format!(
                    "Failed to fetch texture '{target}': HTTP {}",
                    response.status()
                )));
            }

            let bytes = response.bytes().await.map_err(|e| {
                AppError::FetchError(format!("Failed to read response body for '{target}': {e}"))
            })?;

            if bytes.len() > MAX_IMAGE_BYTES {
                return Err(AppError::BadRequest(format!(
                    "Texture '{target}' exceeds maximum size of 10MB"
                )));
            }

            let vec = bytes.to_vec();
            self.cache.insert(target.to_string(), vec.clone()).await;
            return Ok(vec);
        }

        // 3. Local file path
        let path = Path::new(target);
        if path.exists() && path.is_file() {
            debug!("Loading texture from local file: {}", target);
            return tokio::fs::read(path).await.map_err(|e| {
                AppError::FetchError(format!("Failed to read local file '{target}': {e}"))
            });
        }

        warn!("Unrecognized texture target: {}", target);
        Err(AppError::BadRequest(format!(
            "Target must be an http(s) URL, a base64 data URI, or a valid local file: '{target}'"
        )))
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

fn base_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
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
                        (skin_url.to_string(), is_slim)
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
                        .map(|s| s.to_string());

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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Serves a single request with `response` and returns the bound address.
    async fn one_shot_server(response: Vec<u8>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await.unwrap();
            let _ = sock.write_all(&response).await;
        });
        addr
    }

    fn redirect_response(location: std::net::SocketAddr) -> Vec<u8> {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{location}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes()
    }

    fn assert_fetch_error_mentions(err: &AppError, needle: &str) {
        match err {
            AppError::FetchError(msg) => {
                assert!(msg.contains(needle), "unexpected error message: {msg}")
            }
            other => panic!("expected AppError::FetchError, got {other:?}"),
        }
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
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        // Redirect target that must never be contacted; counted if it is.
        let target_hits = Arc::new(AtomicUsize::new(0));
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target.local_addr().unwrap();
        let hits = target_hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = target.accept().await {
                hits.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });

        let origin_addr = one_shot_server(redirect_response(target_addr)).await;
        let origin_url = format!("http://{origin_addr}/");

        let fetcher = TextureFetcher::new(1, 1);
        let resp = fetcher.api_client.get(&origin_url).send().await.unwrap();

        // The 3xx response itself is returned instead of being followed.
        assert_eq!(resp.status(), reqwest::StatusCode::FOUND);
        assert_eq!(resp.url().as_str(), origin_url);
        assert_eq!(
            target_hits.load(Ordering::SeqCst),
            0,
            "redirect target was contacted"
        );
    }

    #[tokio::test]
    async fn test_mojang_profile_rejects_cross_domain_redirect() {
        // Bound then dropped: if the client followed the redirect, the
        // connection would be refused and the error would not mention it.
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target.local_addr().unwrap();
        drop(target);

        let origin_addr = one_shot_server(redirect_response(target_addr)).await;
        let fetcher =
            TextureFetcher::new(1, 1).with_profile_api_base(&format!("http://{origin_addr}"));

        let err = fetcher.resolve_mojang_player("Steve").await.unwrap_err();
        assert_fetch_error_mentions(&err, "redirect");
    }

    #[tokio::test]
    async fn test_mojang_profile_rejects_same_host_redirect() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        // First connection gets a same-host redirect; a second connection
        // (only reachable by following it) would resolve successfully.
        let connections = Arc::new(AtomicUsize::new(0));
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin.local_addr().unwrap();
        let count = connections.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = origin.accept().await {
                let n = count.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                if n == 0 {
                    let _ = sock.write_all(&redirect_response(origin_addr)).await;
                } else {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 41\r\nConnection: close\r\n\r\n{\"id\":\"00000000000000000000000000000001\"}",
                        )
                        .await;
                }
            }
        });

        let fetcher =
            TextureFetcher::new(1, 1).with_profile_api_base(&format!("http://{origin_addr}"));

        let err = fetcher.resolve_mojang_player("Steve").await.unwrap_err();
        assert_fetch_error_mentions(&err, "redirect");
        // The redirect was refused, not followed: the 200 was never fetched.
        assert_eq!(connections.load(Ordering::SeqCst), 1);
    }
}
