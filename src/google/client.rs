use std::future::Future;

use super::fetch::Fetch;
#[cfg(not(target_arch = "wasm32"))]
use super::fetch::{BODY_LIMIT, USER_AGENT};
use crate::error::Error;

/// fount's own HTTP client: ureq on its blocking pool natively, reqwest in
/// browsers. Applications that route or govern their traffic pass their
/// own [`Fetch`] and turn the `client` feature off.
#[derive(Debug, Clone, Default)]
pub struct Client {
    #[cfg(not(target_arch = "wasm32"))]
    agent: Agent,
    #[cfg(target_arch = "wasm32")]
    inner: reqwest::Client,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct Agent(ureq::Agent);

impl Client {
    /// A client that sends [`USER_AGENT`].
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Fetch for Client {
    fn get(&self, url: &str) -> impl Future<Output = Result<Vec<u8>, Error>> {
        let agent = self.agent.0.clone();
        let url = url.to_owned();
        blocking::unblock(move || {
            Ok(agent
                .get(&url)
                .call()?
                .body_mut()
                .with_config()
                .limit(BODY_LIMIT)
                .read_to_vec()?)
        })
    }
}

#[cfg(target_arch = "wasm32")]
impl Fetch for Client {
    fn get(&self, url: &str) -> impl Future<Output = Result<Vec<u8>, Error>> {
        let request = self.inner.get(url);
        async move {
            let response = request.send().await?.error_for_status()?;
            Ok(response.bytes().await?.to_vec())
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for Agent {
    fn default() -> Self {
        Self(
            ureq::Agent::config_builder()
                .user_agent(USER_AGENT)
                .build()
                .into(),
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ureq::Agent")
    }
}
