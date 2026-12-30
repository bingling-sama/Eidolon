//! Resolves a [`SceneSpec`]'s texture references into bytes.
//!
//! The async handler fetches every texture reference (URL / data URI / local file) through the
//! [`TextureFetcher`], then hands the resulting byte map to the render worker as a sync
//! [`eidolon_core::spec::TextureResolver`].

use std::collections::HashMap;
use std::sync::Arc;

use eidolon_core::{
    classifier,
    error::EidolonError,
    spec::{SceneSpec, TextureRef, TextureResolver},
};
use tokio::sync::OwnedSemaphorePermit;

use crate::error::AppError;
use crate::fetcher::{
    acquire_slot, download_slots, ByteBudget, GlobalByteBudget, SceneLimits, TextureFetcher,
};

/// Texture bytes keyed by [`TextureRef`], resolved before a render job is submitted.
///
/// Holds a global byte-budget reservation so the total texture memory of all in-flight requests
/// stays bounded; the reservation is released when this value is dropped after rendering.
pub struct ResolvedTextures {
    map: HashMap<String, Vec<u8>>,
    _reservation: OwnedSemaphorePermit,
}

impl ResolvedTextures {
    /// Look up a texture by its reference, trimming surrounding whitespace so a spec that names
    /// `" skin.png "` resolves to the same bytes the fetcher stored under `"skin.png"`.
    pub fn get(&self, key: &str) -> Option<&Vec<u8>> {
        self.map.get(key.trim())
    }

    /// An empty resolver for unit tests that never submit real textures.
    #[cfg(test)]
    pub fn empty_for_test() -> Self {
        use tokio::sync::Semaphore;
        let permit = Arc::new(Semaphore::new(1))
            .try_acquire_owned()
            .expect("fresh semaphore has a permit");
        Self {
            map: HashMap::new(),
            _reservation: permit,
        }
    }

    /// A resolver holding a single texture, for render-path unit tests.
    #[cfg(test)]
    pub fn with_texture_for_test(texture: &str, bytes: Vec<u8>) -> Self {
        use tokio::sync::Semaphore;
        let permit = Arc::new(Semaphore::new(1))
            .try_acquire_owned()
            .expect("fresh semaphore has a permit");
        let mut map = HashMap::new();
        map.insert(texture.to_string(), bytes);
        Self {
            map,
            _reservation: permit,
        }
    }
}

impl TextureResolver for ResolvedTextures {
    fn resolve(&self, key: &TextureRef) -> Result<Vec<u8>, EidolonError> {
        self.map
            .get(key.trim())
            .cloned()
            .ok_or_else(|| EidolonError::not_found(format!("texture '{key}' was not resolved")))
    }
}

/// Every texture reference a spec needs resolved, in draw order (duplicates included).
pub fn collect_texture_refs(spec: &SceneSpec) -> Vec<&str> {
    let mut refs = Vec::new();
    for character in &spec.characters {
        refs.push(character.texture.as_str());
        if let Some(back_equipment) = &character.back_equipment {
            refs.push(back_equipment.texture.as_str());
        }
    }
    if let Some(background) = &spec.background {
        if let Some(image) = &background.image {
            refs.push(image.texture.as_str());
        }
        if let Some(panorama) = &background.panorama {
            refs.push(panorama.as_str());
        }
    }
    refs
}

/// Fetch every texture the spec references and package the bytes for the render worker.
///
/// Concurrent downloads are bounded by `limits.concurrent_downloads` and the combined size by
/// `limits.max_mb`; the returned value additionally reserves the global byte budget for the total
/// resolved size.
pub async fn resolve_spec_textures(
    fetcher: &TextureFetcher,
    global_budget: &GlobalByteBudget,
    limits: SceneLimits,
    spec: &SceneSpec,
) -> Result<ResolvedTextures, AppError> {
    let refs = collect_texture_refs(spec);
    let budget = Arc::new(ByteBudget::new(limits.max_mb));
    let slots = download_slots(limits.concurrent_downloads);

    // Fetch unique targets concurrently; a duplicate texture reference resolves to the same bytes.
    let mut targets: Vec<String> = Vec::new();
    for target in refs {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err(AppError::BadRequest(
                "Texture reference is empty".to_string(),
            ));
        }
        if !targets.iter().any(|existing| existing == trimmed) {
            targets.push(trimmed.to_string());
        }
    }

    let mut fetches = tokio::task::JoinSet::new();
    for target in targets {
        let (fetcher, slots, budget) = (fetcher.clone(), slots.clone(), budget.clone());
        fetches.spawn(async move {
            let _slot = acquire_slot(&slots).await?;
            let bytes = fetcher.fetch_within(&target, &budget).await?;
            Ok::<_, AppError>((target, bytes))
        });
    }

    let mut map = HashMap::new();
    let mut total_bytes = 0usize;
    while let Some(result) = fetches.join_next().await {
        let (target, bytes) =
            result.map_err(|e| AppError::Internal(format!("Fetch task failed: {e}")))??;
        total_bytes = total_bytes.saturating_add(bytes.len());
        map.insert(target, bytes);
    }

    let reservation = global_budget.reserve(total_bytes).await?;
    Ok(ResolvedTextures {
        map,
        _reservation: reservation,
    })
}

/// Auto-detect the skin type of each character flagged as `auto` from its resolved texture bytes,
/// using core's slim classifier. Characters without a flag keep their explicit skin type.
pub fn apply_auto_skin_types(spec: &mut SceneSpec, auto: &[bool], resolved: &ResolvedTextures) {
    for (index, character) in spec.characters.iter_mut().enumerate() {
        if !auto.get(index).copied().unwrap_or(false) {
            continue;
        }
        let Some(bytes) = resolved.get(&character.texture) else {
            continue;
        };
        if let Some(skin_type) = classifier::detect_skin_type(bytes) {
            character.skin_type = skin_type;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_textures_trims_whitespace_on_lookup() {
        let textures = ResolvedTextures::with_texture_for_test("skin.png", vec![1, 2, 3]);
        assert_eq!(
            textures.get(" skin.png ").map(Vec::as_slice),
            Some(&[1, 2, 3][..])
        );
        assert_eq!(
            textures.resolve(&" skin.png ".to_string()).unwrap(),
            vec![1, 2, 3]
        );
        assert!(textures.get("missing.png").is_none());
    }
}
