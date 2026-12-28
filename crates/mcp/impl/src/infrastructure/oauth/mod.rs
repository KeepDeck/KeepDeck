//! OAuth for a library entry. The caller serializes access and persists
//! credentials. No MCP operation is sent or replayed by this adapter.
mod callback;
pub(super) mod http;

#[cfg(test)]
mod tests;

pub use crate::domain::oauth::{Discovery, Error};

use http::Http;
use oauth2::{basic::BasicTokenType, TokenResponse};
use reqwest::Url;
use rmcp::transport::auth::{
    AuthError, AuthorizationManager, AuthorizationMetadata, CredentialStore,
    InMemoryCredentialStore, OAuthClientConfig, StoredCredentials,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use tracing::instrument::WithSubscriber;

const CLIENT: &str = "https://keepdeck.ai/oauth/client.json";
const BROWSER_WAIT: Duration = Duration::from_secs(300);

#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    server: String,
    resource: String,
    metadata: AuthorizationMetadata,
    client_secret: Option<String>,
    stored: StoredCredentials,
}

impl Credentials {
    pub fn scopes(&self) -> Vec<String> {
        self.stored.granted_scopes.clone()
    }

    fn check(&self, http: &Http) -> Result<(), Error> {
        if self.server != http.server.as_str() || self.metadata.issuer != self.stored.issuer {
            return Err(Error::Expired);
        }
        let response = self.stored.token_response.as_ref().ok_or(Error::Expired)?;
        if response.token_type() != &BasicTokenType::Bearer
            || response.access_token().secret().is_empty()
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

impl From<AuthError> for Error {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::AuthorizationRequired
            | AuthError::TokenExpired
            | AuthError::TokenRefreshRejected(_) => Self::Expired,
            AuthError::RegistrationFailed(_) => Self::Registration,
            AuthError::HttpError(_)
            | AuthError::DiscoveryRequestFailed { .. }
            | AuthError::TokenRefreshFailed(_)
            | AuthError::TokenExchangeFailed(_)
            | AuthError::AuthorizationServersUnavailable { .. }
            | AuthError::NoAuthorizationSupport => Self::Unavailable,
            _ => Self::Invalid,
        }
    }
}

// rmcp 3.16 traces the authorization code at debug level. Keep the
// dispatcher local to polls of SDK work, including futures that change threads.
async fn network<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    timeout(
        Duration::from_secs(30),
        work.with_subscriber(tracing::Dispatch::none()),
    )
    .await
    .map_err(|_| Error::Timeout)?
}

async fn resolve(http: &Arc<Http>) -> Result<(AuthorizationManager, AuthorizationMetadata), Error> {
    let manager =
        AuthorizationManager::new_with_oauth_http_client(http.server.clone(), http.clone()).await?;
    let result = manager.resolve_metadata().await?;
    if !result.source.is_discovered() {
        return Err(Error::Unavailable);
    }
    let metadata = result.metadata;
    let issuer = http.endpoint(metadata.issuer.as_deref().ok_or(Error::Invalid)?)?;
    let authorize = http.endpoint(&metadata.authorization_endpoint)?;
    http.endpoint(&metadata.token_endpoint)?;
    if issuer.query().is_some()
        || authorize.query_pairs().any(|(key, _)| {
            matches!(
                key.as_ref(),
                "state"
                    | "redirect_uri"
                    | "scope"
                    | "client_id"
                    | "resource"
                    | "response_type"
                    | "code_challenge"
                    | "code_challenge_method"
            )
        })
        || !metadata
            .code_challenge_methods_supported
            .as_ref()
            .is_some_and(|methods| methods.iter().any(|m| m == "S256"))
    {
        return Err(Error::Invalid);
    }
    Ok((manager, metadata))
}

pub async fn discover(url: &str) -> Result<Discovery, Error> {
    network(async {
        let http = Http::new(url)?;
        let (manager, _) = resolve(&http).await?;
        // Before set_metadata the SDK has only the challenge and PRM.
        // The authorization server's entire catalogue is never a default.
        Discovery::new(
            http.required.get().cloned().unwrap_or_default(),
            manager.select_scopes(None, &[]),
        )
    })
    .await
}

fn parameter(url: &Url, name: &str) -> Result<String, Error> {
    url.query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .ok_or(Error::Invalid)
}

pub async fn login(
    url: &str,
    scopes: Vec<String>,
    open: impl FnOnce(String) -> Result<(), Error> + Send,
) -> Result<Credentials, Error> {
    let scopes = crate::domain::oauth::scopes(scopes)?;
    let http = Http::new(url)?;
    let store = InMemoryCredentialStore::new();
    let (manager, mut metadata, listener, client_secret, authorize) = network(async {
        let (mut manager, metadata) = resolve(&http).await?;
        manager.set_metadata(metadata.clone());
        manager.set_credential_store(store.clone());
        let listener = callback::Listener::bind().await?;
        let redirect = listener.redirect();
        let scopes = scopes.iter().map(String::as_str).collect::<Vec<_>>();
        let secret = if metadata
            .additional_fields
            .get("client_id_metadata_document_supported")
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            manager.configure_client(OAuthClientConfig::new(CLIENT, redirect))?;
            None
        } else {
            http.endpoint(
                metadata
                    .registration_endpoint
                    .as_deref()
                    .ok_or(Error::Registration)?,
            )?;
            let config = manager
                .register_client("KeepDeck", &redirect, &scopes)
                .await?;
            if config.client_id.is_empty() {
                return Err(Error::Registration);
            }
            config.client_secret
        };
        // AuthorizationSession would expand an empty selection to every
        // advertised scope. Ask for exactly what the user selected.
        let authorize = manager.get_authorization_url(&scopes).await?;
        Ok((
            manager,
            metadata,
            listener,
            secret,
            http.endpoint(&authorize)?,
        ))
    })
    .await?;
    let state = parameter(&authorize, "state")?;
    let resource = parameter(&authorize, "resource")?;
    http.endpoint(&resource)?;
    let issuer = metadata.issuer.as_deref().ok_or(Error::Invalid)?;
    let required = metadata
        .additional_fields
        .get("authorization_response_iss_parameter_supported")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    open(authorize.into())?;
    let reply = timeout(BROWSER_WAIT, listener.receive(&state, issuer, required))
        .await
        .map_err(|_| Error::Timeout)??;
    network(async {
        manager
            .exchange_code_for_token_with_issuer(&reply.code, &state, reply.issuer.as_deref())
            .await?;
        let stored = store.load().await?.ok_or(Error::Invalid)?;
        // Keep the original endpoints for refresh and revocation. A later
        // discovery document cannot redirect a previously issued token.
        metadata.additional_fields.retain(|key, _| {
            matches!(
                key.as_str(),
                "revocation_endpoint" | "token_endpoint_auth_methods_supported"
            )
        });
        let credentials = Credentials {
            server: http.server.to_string(),
            resource,
            metadata,
            client_secret,
            stored,
        };
        credentials.check(&http)?;
        if !crate::domain::consent::within_request(&scopes, &credentials.scopes()) {
            revoke(url, credentials).await;
            return Err(Error::Invalid);
        }
        Ok(credentials)
    })
    .await
}

pub async fn token(url: &str, credentials: &mut Credentials) -> Result<String, Error> {
    network(async {
        let http = Http::new(url)?;
        credentials.check(&http)?;
        let mut manager = AuthorizationManager::new_with_oauth_http_client(
            credentials.resource.as_str(),
            http.clone(),
        )
        .await?;
        let store = InMemoryCredentialStore::new();
        store.save(credentials.stored.clone()).await?;
        manager.set_credential_store(store.clone());
        manager.set_expected_issuer(credentials.stored.issuer.as_ref().ok_or(Error::Expired)?)?;
        manager.set_metadata(credentials.metadata.clone());
        if !manager.initialize_from_store().await? {
            return Err(Error::Expired);
        }
        if let Some(secret) = &credentials.client_secret {
            let client =
                OAuthClientConfig::new(&credentials.stored.client_id, &credentials.resource)
                    .with_client_secret(secret);
            manager.configure_client(client)?;
        }
        let token = manager.get_access_token().await?;
        let refreshed = store.load().await?.ok_or(Error::Expired)?;
        // rmcp keeps the refresh token's original grant in granted_scopes.
        // An access token can have its own explicit (usually narrower) scope.
        let actual = refreshed
            .token_response
            .as_ref()
            .and_then(|token| token.scopes())
            .map(|scopes| {
                scopes
                    .iter()
                    .map(|scope| scope.to_string())
                    .collect::<Vec<_>>()
            });
        let access_scopes = actual.as_deref().unwrap_or(&refreshed.granted_scopes);
        if !crate::domain::consent::within_request(
            &credentials.stored.granted_scopes,
            access_scopes,
        ) {
            let mut denied = credentials.clone();
            denied.stored = refreshed;
            revoke(url, denied).await;
            return Err(Error::Expired);
        }
        credentials.stored = refreshed;
        credentials.check(&http)?;
        Ok(token)
    })
    .await
}

pub async fn revoke(url: &str, credentials: Credentials) {
    let _ = timeout(Duration::from_secs(5), async {
        let http = Http::new(url).ok()?;
        credentials.check(&http).ok()?;
        let endpoint = credentials
            .metadata
            .additional_fields
            .get("revocation_endpoint")?
            .as_str()?;
        let endpoint = http.endpoint(endpoint).ok()?;
        let tokens = credentials.stored.token_response.as_ref()?;
        for (hint, value) in [
            ("refresh_token", tokens.refresh_token().map(|t| t.secret())),
            ("access_token", Some(tokens.access_token().secret())),
        ] {
            let Some(value) = value else { continue };
            let mut request = http.client.post(endpoint.clone()).form(&[
                ("client_id", credentials.stored.client_id.as_str()),
                ("token_type_hint", hint),
                ("token", value.as_str()),
            ]);
            if let Some(secret) = &credentials.client_secret {
                request = request.basic_auth(&credentials.stored.client_id, Some(secret));
            }
            let _ = request.send().await;
        }
        Some(())
    })
    .await;
}
