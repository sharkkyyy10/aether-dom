//! Fetches one page politely: `robots.txt`, a clear user agent, a deadline and a size limit.

use crate::robots::Robots;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_TYPE, LOCATION};
use std::collections::HashMap;
use std::io::Read;
use std::time::{Duration, Instant};
use url::Url;

const AGENT_TOKEN: &str = "AetherDOM";
const AGENT: &str = concat!(
    "AetherDOM/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
const MAX_REDIRECTS: usize = 5;

/// Limits of a fetch.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub timeout: Duration,
    pub bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            bytes: 5 * 1024 * 1024,
        }
    }
}

/// A fetched page.
#[derive(Debug)]
pub struct Page {
    /// Address after redirects.
    pub url: String,
    pub html: String,
}

/// Fetches pages and remembers the `robots.txt` of every origin.
#[derive(Debug)]
pub struct Fetcher {
    client: Client,
    limits: Limits,
    robots: HashMap<String, Robots>,
}

impl Fetcher {
    pub fn new(limits: Limits) -> Result<Self, String> {
        // Redirects are followed by hand, because every hop has to pass the same checks.
        let client = Client::builder()
            .user_agent(AGENT)
            .timeout(limits.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("cannot start the HTTP client: {e}"))?;
        Ok(Self {
            client,
            limits,
            robots: HashMap::new(),
        })
    }

    /// Fetches a page. Errors are sentences for the user.
    pub fn get(&mut self, address: &str) -> Result<Page, String> {
        let deadline = Instant::now() + self.limits.timeout;
        let mut url = parse(address)?;
        for _ in 0..=MAX_REDIRECTS {
            self.permit(&url, deadline)?;
            let res = self.send(&url, deadline)?;
            if res.status().is_redirection()
                && let Some(to) = res.headers().get(LOCATION).and_then(|v| v.to_str().ok())
            {
                url = parse(
                    url.join(to)
                        .map_err(|_| format!("bad redirect to {to}"))?
                        .as_str(),
                )?;
                continue;
            }
            if !res.status().is_success() {
                return Err(format!("{url} answered {}", res.status()));
            }
            let kind = res
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !kind.is_empty() && !kind.contains("html") && !kind.contains("text/plain") {
                return Err(format!("{url} is {kind}, not a web page"));
            }
            let body = self.read(res, self.limits.bytes, deadline)?;
            if body.len() > self.limits.bytes {
                return Err(format!("{url} is larger than {} bytes", self.limits.bytes));
            }
            return Ok(Page {
                url: url.to_string(),
                html: decode(&body, &kind),
            });
        }
        Err(format!("more than {MAX_REDIRECTS} redirects"))
    }

    /// Fails when the address is not a web page address or `robots.txt` does not allow it.
    pub fn check(&mut self, address: &str) -> Result<(), String> {
        self.permit(&parse(address)?, Instant::now() + self.limits.timeout)
    }

    fn permit(&mut self, url: &Url, deadline: Instant) -> Result<(), String> {
        if self.allowed(url, deadline)? {
            return Ok(());
        }
        Err(format!(
            "robots.txt of {} does not allow {}",
            origin(url),
            url.path()
        ))
    }

    fn send(&self, url: &Url, deadline: Instant) -> Result<Response, String> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(self.too_slow(url));
        }
        self.client
            .get(url.clone())
            .timeout(left)
            .send()
            .map_err(|e| {
                if e.is_timeout() {
                    self.too_slow(url)
                } else {
                    format!("cannot reach {url}: {}", root_cause(&e))
                }
            })
    }

    fn too_slow(&self, url: &Url) -> String {
        format!("{url} took longer than {:?}", self.limits.timeout)
    }

    /// Reads at most one byte more than `limit`, so that the caller can tell when there was more. The
    /// deadline covers the whole body: a server that sends one byte per second does not get around it.
    fn read(&self, mut res: Response, limit: usize, deadline: Instant) -> Result<Vec<u8>, String> {
        let url = res.url().clone();
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        while body.len() <= limit {
            if Instant::now() >= deadline {
                return Err(self.too_slow(&url));
            }
            match res.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(_) if Instant::now() >= deadline => return Err(self.too_slow(&url)),
                Err(e) => return Err(format!("{url} stopped sending: {e}")),
            }
        }
        Ok(body)
    }

    fn allowed(&mut self, url: &Url, deadline: Instant) -> Result<bool, String> {
        let key = origin(url);
        if !self.robots.contains_key(&key) {
            let rules = self.fetch_rules(url, deadline)?;
            self.robots.insert(key.clone(), rules);
        }
        let path = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };
        Ok(self.robots.get(&key).is_none_or(|r| r.allows(&path)))
    }

    /// Missing rules mean that everything is allowed; a server error means that nothing is.
    fn fetch_rules(&self, page: &Url, deadline: Instant) -> Result<Robots, String> {
        let mut url = page.join("/robots.txt").map_err(|e| e.to_string())?;
        for _ in 0..=MAX_REDIRECTS {
            let res = self.send(&url, deadline)?;
            let status = res.status();
            if status.is_redirection()
                && let Some(to) = res.headers().get(LOCATION).and_then(|v| v.to_str().ok())
                && let Ok(next) = url.join(to)
                && parse(next.as_str()).is_ok()
            {
                url = next;
                continue;
            }
            if status.is_server_error() || status.as_u16() == 429 {
                return Ok(Robots::closed());
            }
            if !status.is_success() {
                return Ok(Robots::default());
            }
            // RFC 9309 asks crawlers to read at least 500 KiB.
            let body = self.read(res, 512 * 1024, deadline)?;
            return Ok(Robots::parse(&String::from_utf8_lossy(&body), AGENT_TOKEN));
        }
        Ok(Robots::default())
    }
}

fn parse(address: &str) -> Result<Url, String> {
    let url = Url::parse(address).map_err(|e| format!("{address} is not an address: {e}"))?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        other => Err(format!("only http and https are supported, not {other}")),
    }
}

fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn root_cause(e: &dyn std::error::Error) -> String {
    let mut at = e;
    while let Some(next) = at.source() {
        at = next;
    }
    at.to_string()
}

/// Decodes with the charset of the header, a byte order mark or a `<meta>` tag, in that order of trust.
fn decode(body: &[u8], content_type: &str) -> String {
    let start = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    let label = charset(content_type)
        .or_else(|| charset(&start))
        .unwrap_or("utf-8");
    let encoding = encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    encoding.decode(body).0.into_owned()
}

fn charset(text: &str) -> Option<&str> {
    let rest = text
        .split_once("charset")?
        .1
        .trim_start()
        .strip_prefix('=')?;
    let rest = rest.trim_start().trim_start_matches(['"', '\'']);
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')))
        .unwrap_or(rest.len());
    Some(&rest[..end]).filter(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charsets_come_from_the_header_then_the_page() {
        assert_eq!(decode(b"caf\xe9", "text/html; charset=ISO-8859-1"), "café");
        assert_eq!(
            decode(b"<meta charset='windows-1252'>\x80", "text/html"),
            "<meta charset='windows-1252'>€"
        );
        assert_eq!(decode("é".as_bytes(), "text/html"), "é");
        assert_eq!(decode(b"\xef\xbb\xbfx", "text/html; charset=latin1"), "x");
        assert_eq!(decode("é".as_bytes(), "text/html; charset=nonsense"), "é");
    }

    #[test]
    fn only_web_addresses_are_accepted() {
        for bad in [
            "file:///etc/passwd",
            "ftp://a.example/",
            "javascript:alert(1)",
            "example.com",
            "data:text/html,x",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse("HTTPS://a.example").is_ok());
    }
}
