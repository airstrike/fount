use std::future::Future;

use crate::error::Error;

/// Where Google publishes the catalog's metadata.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const METADATA_URL: &str = "https://fonts.google.com/metadata/fonts";

/// The User-Agent every Google Fonts request sends.
///
/// Google Fonts serves different formats depending on the User-Agent header.
/// An empty or default UA may return no `url()` entries at all.
/// This UA string gets us `.ttf` files which cosmic-text can load directly.
pub const USER_AGENT: &str = "Mozilla/4.0";

/// The most bytes one response may hold. The catalog metadata runs to
/// several megabytes; font files are smaller.
pub const BODY_LIMIT: u64 = 64 * 1024 * 1024;

/// How fount reaches the web for Google Fonts: the catalog's metadata, a
/// family's stylesheet and its font files all arrive through one `Fetch`.
///
/// The application decides where requests go, or refuses them, by passing
/// its own. A refused request reads as a failed download: the catalog falls
/// back to its cache or the bundled snapshot, and fonts already cached on
/// disk still load.
pub trait Fetch {
    /// The body of a GET of `url`, sent with [`USER_AGENT`] and read up to
    /// [`BODY_LIMIT`] bytes.
    ///
    /// # Errors
    ///
    /// Any [`Error`] when the request is refused, fails, or answers with a
    /// status other than success.
    fn get(&self, url: &str) -> impl Future<Output = Result<Vec<u8>, Error>>;
}
