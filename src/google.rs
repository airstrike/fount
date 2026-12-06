//! Google Fonts integration — catalog browsing and on-demand font loading.
//!
//! Fonts are downloaded from public Google Fonts endpoints (no API key needed)
//! through a [`Fetch`] the caller passes, and cached to disk at
//! `{cache_dir}/fount/google/`. The `client` feature supplies [`Client`],
//! fount's own.

pub mod catalog;
pub mod family;

#[cfg(not(target_arch = "wasm32"))]
mod cache;
#[cfg(feature = "client")]
mod client;
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) mod css;
mod fetch;
#[cfg(any(target_arch = "wasm32", test))]
mod web;

pub use catalog::Catalog;
#[cfg(feature = "client")]
pub use client::Client;
pub use family::{Axis, Category, Family, Variants};
pub use fetch::{BODY_LIMIT, Fetch, USER_AGENT};

use std::time::Duration;

use serde::Deserialize;

use crate::Error;

/// Google Fonts settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    /// Families to download eagerly at startup.
    #[serde(default)]
    pub preload: Vec<String>,
    /// Max families to show in a picker UI.
    pub catalog_limit: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            preload: Vec::new(),
            catalog_limit: 100,
        }
    }
}

/// Default max age for cached catalog metadata (7 days).
pub const DEFAULT_CATALOG_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Fetch the native catalog through `fetch` with a disk cache, or use the
/// bundled web snapshot. Network/cache failures fall back to the complete
/// bundled catalog. Bundled families missing from a valid older cache are
/// added without replacing its entries.
pub async fn catalog(fetch: &impl Fetch, max_age: Duration) -> Result<Catalog, Error> {
    let bundled = snapshot()?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        match cache::load_or_fetch_metadata(fetch, max_age)
            .await
            .and_then(|raw| catalog::parse(&raw))
        {
            Ok(mut catalog) => {
                catalog.supplement(&bundled);
                return Ok(catalog);
            }
            Err(error) => tracing::warn!("using bundled Google Fonts catalog: {error}"),
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (fetch, max_age);
    Ok(bundled)
}

/// The complete Google Fonts snapshot bundled with this version of fount.
///
/// Browser builds use this catalog because Google's live metadata endpoint does
/// not permit cross-origin reads. Native builds fall back to it when offline.
/// The snapshot's date and source revision are recorded in `data/provenance.json`;
/// maintainers refresh it with `scripts/sync-google-fonts.py`.
pub fn snapshot() -> Result<Catalog, Error> {
    catalog::parse(include_str!("../data/metadata.json"))
}

/// Load a font family, using the catalog to determine available variants.
///
/// If the family is found in the catalog, only its actual variants are
/// requested — this avoids requesting an `ital` axis for fonts that don't
/// support italic, which would cause the CSS2 API to return empty CSS.
///
/// Without a catalog, falls back to common variants (400, 700, 400i, 700i).
///
/// Returns raw font file bytes for each variant. The caller is responsible
/// for registering them with iced through its font-loading task.
pub async fn load(
    fetch: &impl Fetch,
    family: &str,
    catalog: Option<&Catalog>,
) -> Result<Vec<Vec<u8>>, Error> {
    let variants = catalog
        .and_then(|c| c.get(family))
        .map(|f| f.variant_keys())
        .unwrap_or_else(|| vec!["400".into(), "700".into(), "400i".into(), "700i".into()]);
    load_variants(fetch, family, &variants).await
}

/// Load specific variants of a font family, downloading the uncached ones
/// through `fetch`.
///
/// Variant keys follow Google Fonts conventions: `"400"`, `"700"`,
/// `"400i"` (italic), `"700i"`, etc.
///
/// Returns raw font file bytes. The caller registers them with iced.
///
/// Accepts string-like variants. Browser builds load every available face in
/// the family, including the requested weights and styles.
pub async fn load_variants<V: AsRef<str>>(
    fetch: &impl Fetch,
    family: &str,
    variants: &[V],
) -> Result<Vec<Vec<u8>>, Error> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let variants: Vec<String> = variants.iter().map(|v| v.as_ref().to_owned()).collect();
        cache::load_or_fetch_fonts(fetch, family, variants).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Browser sources are full TrueType files; load the whole family so
        // variable weights and italic faces remain available to iced.
        let _ = variants;
        web::load(fetch, family).await
    }
}

/// Parse a variant key like `"400"` → (400, false) or `"700i"` → (700, true).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_variant(variant: &str) -> (u16, bool) {
    if let Some(w) = variant.strip_suffix('i') {
        (w.parse().unwrap_or(400), true)
    } else {
        (variant.parse().unwrap_or(400), false)
    }
}

/// Parse a weight range like `"100..900"` → Some((100, 900)).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_weight_range(s: &str) -> Option<(u16, u16)> {
    let (min, max) = s.split_once("..")?;
    Some((min.parse().ok()?, max.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_variant_normal() {
        assert_eq!(parse_variant("400"), (400, false));
        assert_eq!(parse_variant("700"), (700, false));
    }

    #[test]
    fn parse_variant_italic() {
        assert_eq!(parse_variant("400i"), (400, true));
        assert_eq!(parse_variant("700i"), (700, true));
    }

    #[test]
    fn parse_weight_range_valid() {
        assert_eq!(parse_weight_range("100..900"), Some((100, 900)));
        assert_eq!(parse_weight_range("400..700"), Some((400, 700)));
    }

    #[test]
    fn parse_weight_range_invalid() {
        assert_eq!(parse_weight_range("400"), None);
        assert_eq!(parse_weight_range("abc..def"), None);
    }

    #[test]
    fn find_variable_cache_matches_range() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path();

        // Create a variable font file "100..900.ttf"
        std::fs::write(cache.join("100..900.ttf"), b"fake-font-data").unwrap();

        // "400" should match 100..900
        assert!(cache::find_variable_cache(cache, "400").is_some());
        // "700" should match too
        assert!(cache::find_variable_cache(cache, "700").is_some());
        // "400i" should NOT match (no italic range file)
        assert!(cache::find_variable_cache(cache, "400i").is_none());

        // Add italic range
        std::fs::write(cache.join("100..900i.ttf"), b"fake-italic-data").unwrap();
        assert!(cache::find_variable_cache(cache, "400i").is_some());
    }
}
