//! Fetch a bearer for each HTTP operation. The SDK's AuthClient can replay
//! a POST on a challenge, including a tool call with side effects.
use super::Failure;
use crate::{domain::oauth::scopes, infrastructure::oauth::http, Access};
use futures_util::stream::BoxStream;
use reqwest::{
    header::{HeaderName, HeaderValue, WWW_AUTHENTICATE},
    Client, StatusCode, Url,
};
use rmcp::{
    model::ClientJsonRpcMessage,
    transport::{
        auth::WWWAuthenticateParams,
        streamable_http_client::{
            AuthRequiredError, InsufficientScopeError, SseError, StreamableHttpClient,
            StreamableHttpError as Error, StreamableHttpPostResponse, StreamableHttpResponseLimits,
        },
    },
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

type Headers = HashMap<HeaderName, HeaderValue>;
type Stream = BoxStream<'static, Result<sse_stream::Sse, SseError>>;
type HttpError = Error<reqwest::Error>;

#[derive(Clone)]
pub(super) struct Authorized {
    client: Client,
    url: Url,
    access: Access,
    pub(super) expired: CancellationToken,
}

impl Authorized {
    pub(super) fn new(url: &str, access: Access) -> Result<Self, Failure> {
        let url = Url::parse(url).map_err(|_| Failure::HttpClient)?;
        let host = url.host_str().ok_or(Failure::HttpClient)?.to_owned();
        let grant = access.clone();
        // rmcp turns a challenge-free POST 401 into a diagnostic string.
        // Observe the status before that happens. Every verdict, including
        // a protocol NACK, is final for this request.
        let policy = reqwest::retry::for_host(host).classify_fn(move |reply| {
            if reply.status() == Some(StatusCode::UNAUTHORIZED) {
                grant.refused(None);
            }
            reply.success()
        });
        let client = http::builder(&url)
            .map_err(|_| Failure::HttpClient)?
            .retry(policy)
            .build()
            .map_err(|_| Failure::HttpClient)?;
        Ok(Self {
            client,
            url,
            expired: access.closed().child_token(),
            access,
        })
    }

    async fn token(&self) -> Result<String, HttpError> {
        self.access
            .token()
            .await
            .map_err(|_| Error::AuthRequired(AuthRequiredError::new(String::new())))
    }

    fn forbidden(&self, challenge: &str, token: &str) -> HttpError {
        let params = WWWAuthenticateParams::parse(challenge, &self.url);
        if params.is_insufficient_scope() {
            let scope = params.scope.as_deref().unwrap_or_default();
            if !scope.contains(token) {
                if let Ok(extra) = scopes(scope.split_ascii_whitespace().map(str::to_owned)) {
                    self.access.refused(Some(extra));
                }
            }
        }
        Error::InsufficientScope(InsufficientScopeError::new(String::new(), None))
    }

    // Only protocol signals cross the boundary. SDK errors can include the
    // URL, the challenge or an arbitrary prefix of an upstream response.
    fn failure(&self, error: HttpError, token: &str) -> HttpError {
        match error {
            Error::AuthRequired(_) => Error::AuthRequired(AuthRequiredError::new(String::new())),
            Error::InsufficientScope(error) => {
                self.forbidden(&error.www_authenticate_header, token)
            }
            Error::SessionExpired => {
                // Retire only this session. The next caller opens a new
                // client using the same grant, without replaying this POST.
                self.expired.cancel();
                error
            }
            Error::ServerDoesNotSupportSse | Error::ResponseBodyTooLarge { .. } => error,
            Error::HttpStatus(status) => Error::HttpStatus(
                rmcp::transport::streamable_http_client::HttpStatusError::new(status.status, None),
            ),
            _ => Error::UnexpectedServerResponse("mcp_http_failure".into()),
        }
    }
}

impl StreamableHttpClient for Authorized {
    type Error = reqwest::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        auth: Option<String>,
        headers: Headers,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        self.post_message_with_response_limits(
            uri,
            message,
            session,
            auth,
            headers,
            Default::default(),
        )
        .await
    }

    async fn post_message_with_response_limits(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        _: Option<String>,
        headers: Headers,
        limits: StreamableHttpResponseLimits,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let token = self.token().await?;
        self.client
            .post_message_with_response_limits(
                uri,
                message,
                session,
                Some(token.clone()),
                headers,
                limits,
            )
            .await
            .map_err(|e| self.failure(e, &token))
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session: Option<Arc<str>>,
        last: Option<String>,
        auth: Option<String>,
        headers: Headers,
    ) -> Result<Stream, HttpError> {
        self.get_stream_with_max_sse_event_size(
            uri,
            session,
            last,
            auth,
            headers,
            StreamableHttpResponseLimits::default().max_sse_event_size,
        )
        .await
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session: Option<Arc<str>>,
        last: Option<String>,
        _: Option<String>,
        headers: Headers,
        limit: usize,
    ) -> Result<Stream, HttpError> {
        let token = self.token().await?;
        self.client
            .get_stream_with_max_sse_event_size(
                uri,
                session,
                last,
                Some(token.clone()),
                headers,
                limit,
            )
            .await
            .map_err(|e| self.failure(e, &token))
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session: Arc<str>,
        _: Option<String>,
        headers: Headers,
    ) -> Result<(), HttpError> {
        if self.expired.is_cancelled() {
            return Ok(());
        }
        // rmcp's DELETE discards the challenge. Keep it until the grant
        // has seen the requested scopes, as for POST and GET.
        let token = self.token().await?;
        let response = self
            .client
            .delete(uri.as_ref())
            .headers(headers.into_iter().collect())
            .header("Mcp-Session-Id", session.as_ref())
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| self.failure(e.into(), &token))?;
        match response.status() {
            StatusCode::METHOD_NOT_ALLOWED => Ok(()),
            StatusCode::FORBIDDEN => {
                let header = response
                    .headers()
                    .get(WWW_AUTHENTICATE)
                    .and_then(|h| h.to_str().ok())
                    .unwrap_or_default();
                Err(self.forbidden(header, &token))
            }
            _ => response
                .error_for_status()
                .map(|_| ())
                .map_err(|e| self.failure(e.into(), &token)),
        }
    }
}
