//! The makers' price list as models.dev publishes it. The question carries
//! the validator of the last answer, so an unchanged list costs no download.

use std::io::Read;
use std::time::Duration;

use crate::domain::catalogue;
use crate::domain::port::PriceList;
use crate::domain::prices::Answer;

const URL: &str = "https://models.dev/api.json";

const TIMEOUT: Duration = Duration::from_secs(30);

/// The list is about 6 MB; the cap leaves room to grow and still stops a
/// runaway answer.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

pub struct ModelsDev {
    url: String,
}

impl Default for ModelsDev {
    fn default() -> ModelsDev {
        ModelsDev { url: URL.into() }
    }
}

impl PriceList for ModelsDev {
    fn look(&self, etag: Option<&str>) -> Result<Answer, String> {
        let mut request = ureq::get(&self.url).timeout(TIMEOUT);
        if let Some(etag) = etag {
            request = request.set("If-None-Match", etag);
        }
        let response = request.call().map_err(|error| error.to_string())?;
        if response.status() == 304 {
            return Ok(Answer { entries: None, etag: None });
        }
        let etag = response.header("ETag").map(str::to_owned);
        let mut body = String::new();
        response.into_reader().take(MAX_BYTES).read_to_string(&mut body).map_err(|error| error.to_string())?;
        Ok(Answer { entries: Some(catalogue::parse_api(&body)?), etag })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// What one question brings from a server that answers `response`, and
    /// the validator it was asked with.
    fn asked(etag: Option<&str>, response: String) -> (Result<Answer, String>, Option<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let list = ModelsDev { url: format!("http://{}/api.json", server.local_addr().unwrap()) };
        let serving = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap);
            let head: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
            stream.write_all(response.as_bytes()).unwrap();
            head.iter().find_map(|line| line.strip_prefix("If-None-Match: ")).map(str::to_owned)
        });
        (list.look(etag), serving.join().unwrap())
    }

    fn answer(head: &str, body: &str) -> String {
        format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    #[test]
    fn a_new_list_comes_with_its_validator() {
        let body = r#"{"anthropic":{"models":{"m":{"cost":{"input":1,"output":2}}}}}"#;
        let (brought, sent) = asked(None, answer("200 OK\r\nETag: \"b\"", body));
        let brought = brought.unwrap();
        assert_eq!((brought.etag.as_deref(), sent), (Some("\"b\""), None));
        assert_eq!(brought.entries.unwrap()[0].model, "anthropic/m");
    }

    #[test]
    fn an_unchanged_list_is_told_by_the_validator_it_was_asked_with() {
        let (brought, sent) = asked(Some("\"a\""), answer("304 Not Modified", ""));
        assert_eq!((brought, sent), (Ok(Answer { entries: None, etag: None }), Some("\"a\"".into())));
    }

    #[test]
    fn what_is_no_list_is_an_error() {
        assert!(asked(None, answer("200 OK", "<html>")).0.is_err());
        assert!(asked(None, answer("500 Internal Server Error", "")).0.is_err());
    }
}
