//! Use the same address policy for discovery, registration, token exchange
//! and revocation. Check DNS answers at connect time, including on refresh.
use super::Error;
use oauth2::{http::Response, url::Host};
use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::WWW_AUTHENTICATE,
    redirect::Policy,
    Client, Method, Request, StatusCode, Url,
};
use rmcp::transport::auth::{
    OAuthAddressPolicy, OAuthHttpClient, OAuthHttpClientFuture, OAuthHttpRequest,
    WWWAuthenticateParams,
};
use std::sync::{Arc, OnceLock};

struct Resolver(OAuthAddressPolicy);

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.0;
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let local = name.as_str() == "localhost";
            let allowed = addresses.filter(move |a| {
                (!local || a.ip().is_loopback()) && policy.allows_resolved_ip(a.ip())
            });
            Ok(Box::new(allowed.collect::<Vec<_>>().into_iter()) as Addrs)
        })
    }
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

fn safe(url: &Url) -> bool {
    (url.scheme() == "https" || (url.scheme() == "http" && loopback(url)))
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

pub(super) struct Http {
    pub client: Client,
    pub server: Url,
    pub required: OnceLock<Vec<String>>,
    policy: OAuthAddressPolicy,
}

pub(in crate::infrastructure) fn builder(server: &Url) -> Result<reqwest::ClientBuilder, Error> {
    if !safe(server) {
        return Err(Error::Invalid);
    }
    Ok(Client::builder()
        .no_proxy()
        .dns_resolver(Arc::new(Resolver(OAuthAddressPolicy::new(server))))
        .redirect(Policy::none())
        .retry(reqwest::retry::never()))
}

impl Http {
    pub fn new(url: &str) -> Result<Arc<Self>, Error> {
        let server = Url::parse(url).map_err(|_| Error::Invalid)?;
        let policy = OAuthAddressPolicy::new(&server);
        let client = builder(&server)?.build().map_err(|_| Error::Unavailable)?;
        Ok(Arc::new(Self {
            client,
            server,
            policy,
            required: OnceLock::new(),
        }))
    }

    pub fn endpoint(&self, value: &str) -> Result<Url, Error> {
        let url = Url::parse(value).map_err(|_| Error::Invalid)?;
        if !safe(&url)
            || !self.policy.allows_url(&url)
            || (loopback(&url) && !loopback(&self.server))
        {
            return Err(Error::Invalid);
        }
        Ok(url)
    }
}

impl OAuthHttpClient for Http {
    fn execute(&self, operation: OAuthHttpRequest) -> OAuthHttpClientFuture<'_> {
        Box::pin(async move {
            let request = Request::try_from(operation.request)?;
            self.endpoint(request.url().as_str())
                .map_err(|_| "invalid endpoint")?;
            // resolve_metadata probes the resource first. rmcp handles each
            // same-origin redirect as a separate GET, so the first final
            // response may be at a different path than the configured URL.
            let probe = request.method() == Method::GET && self.required.get().is_none();
            let mut response = self.client.execute(request).await?;
            let mut result = Response::builder().status(response.status());
            *result.headers_mut().unwrap() = response.headers().clone();

            // The SDK exposes the union of scopes. Remember the challenge
            // separately so callers can distinguish required permissions.
            if probe && !response.status().is_redirection() {
                let scopes = response
                    .headers()
                    .get_all(WWW_AUTHENTICATE)
                    .iter()
                    .filter(|_| response.status() == StatusCode::UNAUTHORIZED)
                    .filter_map(|header| header.to_str().ok())
                    .find_map(|value| WWWAuthenticateParams::parse(value, &self.server).scope)
                    .unwrap_or_default();
                let _ = self
                    .required
                    .set(scopes.split_ascii_whitespace().map(str::to_owned).collect());
            }

            // A successful resource GET may be an unbounded SSE stream.
            // rmcp follows same-origin redirects for discovery itself.
            let mut body = Vec::new();
            if !probe && !response.status().is_redirection() {
                while let Some(chunk) = response.chunk().await? {
                    if body.len() + chunk.len() > 1024 * 1024 {
                        return Err("oversized OAuth response".into());
                    }
                    body.extend_from_slice(&chunk);
                }
            }
            Ok(result.body(body)?)
        })
    }
}
