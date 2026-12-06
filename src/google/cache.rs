use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::fetch::{Fetch, METADATA_URL};
use crate::Error;

pub(crate) fn cache_dir() -> Result<PathBuf, Error> {
    dirs::cache_dir()
        .map(|d| d.join("fount").join("google"))
        .ok_or(Error::NoCacheDir)
}

/// Check if a variable-range font file in the cache covers the requested variant.
///
/// E.g. `100..900.ttf` covers variant `400`, `100..900i.ttf` covers `400i`.
pub(super) fn find_variable_cache(cache_dir: &std::path::Path, variant: &str) -> Option<Vec<u8>> {
    let (weight, is_italic) = super::parse_variant(variant);
    let entries = fs::read_dir(cache_dir).ok()?;

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_str()?;
        let stem = name.strip_suffix(".ttf")?;

        let (range_str, range_italic) = if let Some(s) = stem.strip_suffix('i') {
            (s, true)
        } else {
            (stem, false)
        };

        if range_italic != is_italic {
            continue;
        }

        if let Some((min, max)) = super::parse_weight_range(range_str)
            && weight >= min
            && weight <= max
        {
            return fs::read(entry.path()).ok();
        }
    }

    None
}

/// Catalog metadata from the disk cache when it is younger than `max_age`,
/// else fetched through `fetch` and cached.
pub(crate) async fn load_or_fetch_metadata(
    fetch: &impl Fetch,
    max_age: Duration,
) -> Result<String, Error> {
    metadata_in(fetch, cache_dir()?, max_age).await
}

/// [`load_or_fetch_metadata`] with its cache in `dir`.
pub(super) async fn metadata_in(
    fetch: &impl Fetch,
    dir: PathBuf,
    max_age: Duration,
) -> Result<String, Error> {
    let path = dir.join("metadata.json");
    let cached = blocking::unblock({
        let path = path.clone();
        move || fresh(&path, max_age)
    })
    .await;
    if let Some(data) = cached {
        tracing::debug!("using cached metadata from {}", path.display());
        return Ok(data);
    }

    tracing::info!("fetching Google Fonts metadata");
    let text = text(fetch.get(METADATA_URL).await?)?;
    // The endpoint may prefix the JSON with ")]}'\n" as XSS protection.
    let json = text
        .strip_prefix(")]}'")
        .map_or(text.as_str(), str::trim_start)
        .to_owned();
    let written = json.clone();
    blocking::unblock(move || {
        fs::create_dir_all(&dir)?;
        fs::write(&path, written)
    })
    .await?;
    Ok(json)
}

/// The file at `path` when it was written less than `max_age` ago.
fn fresh(path: &Path, max_age: Duration) -> Option<String> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    if modified.elapsed().unwrap_or(Duration::MAX) >= max_age {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Load font variant files from disk cache, fetching any that are missing
/// through `fetch`.
///
/// For each requested variant, checks:
/// 1. Exact static file (e.g. `400.ttf`)
/// 2. Variable-range file (e.g. `100..900.ttf` covers variant `400`)
/// 3. Downloads from Google Fonts if neither is cached
pub(crate) async fn load_or_fetch_fonts(
    fetch: &impl Fetch,
    family: &str,
    variants: Vec<String>,
) -> Result<Vec<Vec<u8>>, Error> {
    fonts_in(
        fetch,
        cache_dir()?.join("fonts").join(family),
        family,
        variants,
    )
    .await
}

/// [`load_or_fetch_fonts`] with the family's cache in `dir`.
pub(super) async fn fonts_in(
    fetch: &impl Fetch,
    dir: PathBuf,
    family: &str,
    variants: Vec<String>,
) -> Result<Vec<Vec<u8>>, Error> {
    let (mut all_bytes, uncached, dir) = blocking::unblock({
        let family = family.to_owned();
        move || {
            let (cached, uncached) = cached(&dir, &family, variants);
            (cached, uncached, dir)
        }
    })
    .await;

    if uncached.is_empty() {
        return Ok(all_bytes);
    }

    tracing::info!("downloading {family} variants: {uncached:?}");
    let css_text = text(fetch.get(&super::css::build_url(family, &uncached)).await?)?;
    let faces = super::css::parse(&css_text);

    if faces.is_empty() {
        tracing::warn!(
            "no font URLs found in CSS response for {family} \
             (requested variants: {uncached:?}). The font may not \
             support these variants."
        );
        return Err(Error::NoFontUrls {
            family: family.to_owned(),
        });
    }

    // Warn if we got fewer faces than requested.
    if faces.len() < uncached.len() {
        let found: Vec<_> = faces.iter().map(|f| f.variant_key()).collect();
        tracing::warn!("{family}: requested {uncached:?} but only found {found:?}");
    }

    for face in &faces {
        let bytes = fetch.get(&face.url).await?;
        let path = dir.join(format!("{}.ttf", face.variant_key()));
        let written = bytes.clone();
        let stored = blocking::unblock({
            let dir = dir.clone();
            let path = path.clone();
            move || {
                fs::create_dir_all(&dir)?;
                fs::write(&path, written)
            }
        })
        .await;
        if let Err(e) = stored {
            tracing::warn!("failed to cache {}: {e}", path.display());
        }
        all_bytes.push(bytes);
    }

    Ok(all_bytes)
}

/// The cached faces of `variants`, and the variants with none cached.
fn cached(dir: &Path, family: &str, variants: Vec<String>) -> (Vec<Vec<u8>>, Vec<String>) {
    let mut all_bytes = Vec::new();
    let mut uncached = Vec::new();
    for variant in variants {
        // 1. Exact match
        let path = dir.join(format!("{variant}.ttf"));
        if let Ok(bytes) = fs::read(&path) {
            tracing::debug!("cache hit: {family} {variant}");
            all_bytes.push(bytes);
            continue;
        }
        // 2. Variable-range match
        if let Some(bytes) = find_variable_cache(dir, &variant) {
            tracing::debug!("variable cache hit: {family} {variant}");
            all_bytes.push(bytes);
            continue;
        }
        // 3. Need to download
        uncached.push(variant);
    }
    (all_bytes, uncached)
}

/// A response body read as text.
fn text(bytes: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(bytes).map_err(|error| Error::Http(error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    /// A transport that answers from `bodies` and records every URL asked for.
    #[derive(Default)]
    struct Recorder {
        bodies: BTreeMap<String, Vec<u8>>,
        asked: RefCell<Vec<String>>,
    }

    #[derive(Debug, thiserror::Error)]
    #[error("not served: {0}")]
    struct NotServed(String);

    impl Recorder {
        fn serving(mut self, url: &str, body: &[u8]) -> Self {
            self.bodies.insert(url.to_owned(), body.to_vec());
            self
        }

        fn asked(&self) -> Vec<String> {
            self.asked.borrow().clone()
        }
    }

    impl Fetch for Recorder {
        fn get(&self, url: &str) -> impl std::future::Future<Output = Result<Vec<u8>, Error>> {
            self.asked.borrow_mut().push(url.to_owned());
            let body = self
                .bodies
                .get(url)
                .cloned()
                .ok_or_else(|| Error::transport(NotServed(url.to_owned())));
            async move { body }
        }
    }

    const CSS: &str = "@font-face { font-family: 'Inter'; font-style: normal; font-weight: 400; src: url(https://fonts.gstatic.com/inter-400.ttf) format('truetype'); }";

    fn stylesheet() -> String {
        super::super::css::build_url("Inter", &["400"])
    }

    #[test]
    fn metadata_arrives_through_the_transport_once_then_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let fetch = Recorder::default().serving(METADATA_URL, b")]}'\n{\"familyMetadataList\":[]}");
        let max_age = Duration::from_secs(60);

        let first =
            futures_lite::future::block_on(metadata_in(&fetch, dir.path().to_owned(), max_age))
                .unwrap();
        let second =
            futures_lite::future::block_on(metadata_in(&fetch, dir.path().to_owned(), max_age))
                .unwrap();

        assert_eq!(first, "{\"familyMetadataList\":[]}");
        assert_eq!(second, first);
        assert_eq!(fetch.asked(), [METADATA_URL]);
    }

    #[test]
    fn fonts_download_through_the_transport_once_then_load_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let fetch = Recorder::default()
            .serving(&stylesheet(), CSS.as_bytes())
            .serving(
                "https://fonts.gstatic.com/inter-400.ttf",
                b"\0\x01\0\0inter",
            );
        let load = || {
            fonts_in(
                &fetch,
                dir.path().join("Inter"),
                "Inter",
                vec!["400".to_owned()],
            )
        };

        let first = futures_lite::future::block_on(load()).unwrap();
        let second = futures_lite::future::block_on(load()).unwrap();

        assert_eq!(first, [b"\0\x01\0\0inter".to_vec()]);
        assert_eq!(second, first);
        assert_eq!(
            fetch.asked(),
            [
                stylesheet(),
                "https://fonts.gstatic.com/inter-400.ttf".to_owned()
            ]
        );
    }

    #[test]
    fn a_refusing_transport_still_loads_cached_faces_and_fails_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let family = dir.path().join("Inter");
        fs::create_dir_all(&family).unwrap();
        fs::write(family.join("100..900.ttf"), b"variable").unwrap();
        let refusing = Recorder::default();

        let cached = futures_lite::future::block_on(fonts_in(
            &refusing,
            family.clone(),
            "Inter",
            vec!["700".to_owned()],
        ));
        assert_eq!(cached.unwrap(), [b"variable".to_vec()]);
        assert!(
            refusing.asked().is_empty(),
            "a cached face asks nothing of the transport"
        );

        let italic = futures_lite::future::block_on(fonts_in(
            &refusing,
            family,
            "Inter",
            vec!["700i".to_owned()],
        ));
        assert!(matches!(italic, Err(Error::Transport(_))));
        let metadata = futures_lite::future::block_on(metadata_in(
            &refusing,
            dir.path().to_owned(),
            Duration::from_secs(60),
        ));
        assert!(matches!(metadata, Err(Error::Transport(_))));
    }
}
