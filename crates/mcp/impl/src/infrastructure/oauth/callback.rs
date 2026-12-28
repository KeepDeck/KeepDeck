use super::Error;
use crate::domain::oauth;
use oauth2::url::form_urlencoded;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const PATH: &str = "/oauth/callback";

pub(super) struct Listener {
    socket: TcpListener,
    host: String,
}

pub(super) struct Reply {
    pub code: String,
    pub issuer: Option<String>,
}

impl Listener {
    pub async fn bind() -> Result<Self, Error> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| Error::Unavailable)?;
        let host = socket
            .local_addr()
            .map_err(|_| Error::Unavailable)?
            .to_string();
        Ok(Self { socket, host })
    }

    pub fn redirect(&self) -> String {
        format!("http://{}{PATH}", self.host)
    }

    // No detached worker. Cancelling login drops the socket and any connection.
    pub async fn receive(self, state: &str, issuer: &str, required: bool) -> Result<Reply, Error> {
        loop {
            let (mut stream, _) = self.socket.accept().await.map_err(|_| Error::Unavailable)?;
            let Ok(Some(target)) =
                timeout(Duration::from_secs(2), request(&mut stream, &self.host)).await
            else {
                continue;
            };
            let result = parse(&target, state, issuer, required);
            let status = match result {
                Some(Ok(_)) | Some(Err(Error::Cancelled)) => "200 OK",
                _ => "400 Bad Request",
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n\
                 Referrer-Policy: no-referrer\r\nContent-Type: text/plain\r\n\r\nKeepDeck"
            );
            let _ = timeout(
                Duration::from_secs(2),
                stream.write_all(response.as_bytes()),
            )
            .await;
            if let Some(result) = result {
                return result;
            }
        }
    }
}

async fn request(stream: &mut TcpStream, host: &str) -> Option<String> {
    let mut buffer = vec![0; 16 * 1024];
    let mut used = 0;
    loop {
        let count = stream.read(&mut buffer[used..]).await.ok()?;
        if count == 0 {
            return None;
        }
        used += count;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut headers);
        if req.parse(&buffer[..used]).ok()?.is_complete() {
            let mut hosts = req
                .headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case("host"));
            if req.method != Some("GET")
                || hosts.next()?.value != host.as_bytes()
                || hosts.next().is_some()
            {
                return None;
            }
            return Some(req.path?.to_owned());
        }
    }
}

/// Ignore unrelated requests, including a callback from another attempt.
/// A response bound to this state must be unambiguous, even on denial.
fn parse(target: &str, state: &str, issuer: &str, required: bool) -> Option<Result<Reply, Error>> {
    let (path, query) = target.split_once('?')?;
    if path != PATH || target.contains('#') {
        return None;
    }
    let (mut received, mut iss, mut code, mut error) = (None, None, None, None);
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        let slot = match name.as_ref() {
            "state" => &mut received,
            "iss" => &mut iss,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if slot.replace(value.into_owned()).is_some() {
            return None;
        }
    }
    if received.as_deref() != Some(state) {
        return None;
    }
    Some(
        oauth::callback(issuer, required, iss.clone(), code, error)
            .map(|code| Reply { code, issuer: iss }),
    )
}
