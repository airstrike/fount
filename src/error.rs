/// Errors that can occur during font operations.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("font registration failed: {0}")]
    Font(String),

    #[error("font family is absent from the bundled catalog: {family}")]
    UnknownFamily { family: String },

    #[error("downloaded data is not a TrueType or OpenType font: {family}")]
    InvalidFont { family: String },

    #[error("HTTP request failed: {0}")]
    Http(String),

    /// The transport the application passed refused or failed the request,
    /// for its own reason.
    #[error("the transport refused the request: {0}")]
    Transport(std::sync::Arc<dyn std::error::Error + Send + Sync>),

    #[error("JSON parsing failed: {0}")]
    Json(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("config error: {0}")]
    Config(String),

    #[error("no cache directory available")]
    NoCacheDir,

    #[error("no font URLs found in CSS response for {family}")]
    NoFontUrls { family: String },
}

#[cfg(all(feature = "client", target_arch = "wasm32"))]
impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.to_string())
    }
}

#[cfg(all(feature = "client", not(target_arch = "wasm32")))]
impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Self::Http(e.to_string())
    }
}

#[cfg(feature = "google")]
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e.to_string())
    }
}

impl Error {
    /// A transport's refusal or failure, for the reason it gives.
    pub fn transport(reason: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Transport(std::sync::Arc::new(reason))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<toml::de::Error> for Error {
    fn from(e: toml::de::Error) -> Self {
        Self::Config(e.to_string())
    }
}
