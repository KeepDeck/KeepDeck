use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub struct Server {
    socket: TcpListener,
    pub issuer: String,
    pub url: String,
}

pub struct Request {
    stream: TcpStream,
    pub route: String,
    pub authorization: Option<String>,
    pub body: Vec<u8>,
}

impl Server {
    pub async fn new() -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", socket.local_addr().unwrap());
        Self {
            socket,
            url: format!("{issuer}/mcp"),
            issuer,
        }
    }

    pub async fn request(&self) -> Request {
        let (mut stream, _) = self.socket.accept().await.unwrap();
        let mut buf = Vec::new();
        loop {
            assert_ne!(stream.read_buf(&mut buf).await.unwrap(), 0);
            let mut headers = [httparse::EMPTY_HEADER; 32];
            let mut request = httparse::Request::new(&mut headers);
            if let httparse::Status::Complete(start) = request.parse(&buf).unwrap() {
                let header = |name| {
                    request
                        .headers
                        .iter()
                        .find(|h| h.name.eq_ignore_ascii_case(name))
                        .map(|h| std::str::from_utf8(h.value).unwrap())
                };
                let length = header("content-length")
                    .map(|s| s.parse::<usize>().unwrap())
                    .unwrap_or_default();
                if buf.len() >= start + length {
                    return Request {
                        stream,
                        route: format!("{} {}", request.method.unwrap(), request.path.unwrap()),
                        authorization: header("authorization").map(str::to_owned),
                        body: buf[start..].to_vec(),
                    };
                }
            }
        }
    }
}

impl Request {
    pub async fn respond(mut self, status: &str, body: Value) -> Vec<u8> {
        let response = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{body}"
        );
        self.stream.write_all(response.as_bytes()).await.unwrap();
        self.body
    }
}
