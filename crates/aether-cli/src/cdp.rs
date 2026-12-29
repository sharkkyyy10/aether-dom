//! Reads a page that scripts have built, from a Chromium-family browser that is already running.
//!
//! The browser runs the scripts; this side only speaks the DevTools protocol and asks for the finished
//! document. Start the browser with `--remote-debugging-port=9222` and take the page address from
//! `http://127.0.0.1:9222/json`.

use crate::fetch::{Limits, Page};
use serde_json::{Value, json};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket, client::IntoClientRequest};
use url::Url;

/// A page counts as finished once its document has kept the same length for this many looks.
const STEADY_LOOKS: usize = 5;
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// Pages with a clock or a ticker never settle, so waiting ends here.
const MOST_LOOKS: usize = 25;

/// A connection that carries whole text messages.
trait Wire {
    fn send(&mut self, text: String) -> Result<(), String>;
    /// The next message, or an error once the deadline has passed.
    fn receive(&mut self) -> Result<String, String>;
    fn pause(&mut self, time: Duration);
}

struct Socket {
    inner: WebSocket<TcpStream>,
    deadline: Instant,
}

const SLOW: &str = "the browser did not answer in time";

impl Wire for Socket {
    fn send(&mut self, text: String) -> Result<(), String> {
        self.inner
            .send(Message::text(text))
            .map_err(|e| format!("lost the browser: {e}"))
    }

    fn receive(&mut self) -> Result<String, String> {
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(SLOW.into());
            }
            self.inner
                .get_ref()
                .set_read_timeout(Some(left))
                .map_err(|e| e.to_string())?;
            match self.inner.read() {
                Ok(Message::Text(t)) => return Ok(t.as_str().to_owned()),
                Ok(Message::Close(_)) => return Err("the browser closed the connection".into()),
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(SLOW.into());
                }
                Err(e) => return Err(format!("lost the browser: {e}")),
            }
        }
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time.min(self.deadline.saturating_duration_since(Instant::now())));
    }
}

/// Reads `page` through the browser tab at `endpoint`, opening it there first if the tab shows another
/// address.
pub fn read(endpoint: &str, page: &str, limits: Limits) -> Result<Page, String> {
    let at = Url::parse(endpoint).map_err(|e| format!("{endpoint} is not an address: {e}"))?;
    if at.scheme() != "ws" || !at.path().starts_with("/devtools/page/") {
        return Err(format!(
            "{endpoint} is not a page of a browser; it should look like \
             ws://127.0.0.1:9222/devtools/page/ID, as listed at http://127.0.0.1:9222/json"
        ));
    }
    let deadline = Instant::now() + limits.timeout;
    let reach = |e: &dyn std::fmt::Display| format!("cannot reach the browser at {endpoint}: {e}");
    let host = at
        .host_str()
        .unwrap_or("127.0.0.1")
        .trim_matches(['[', ']']);
    let address = (host, at.port_or_known_default().unwrap_or(80))
        .to_socket_addrs()
        .map_err(|e| reach(&e))?
        .next()
        .ok_or_else(|| reach(&"unknown host"))?;
    let stream = TcpStream::connect_timeout(&address, limits.timeout).map_err(|e| reach(&e))?;
    stream
        .set_read_timeout(Some(limits.timeout))
        .and_then(|()| stream.set_write_timeout(Some(limits.timeout)))
        .map_err(|e| reach(&e))?;
    let request = endpoint.into_client_request().map_err(|e| reach(&e))?;
    let (inner, _) = tungstenite::client(request, stream).map_err(|e| reach(&e))?;
    Session::new(Socket { inner, deadline }).page(page, limits.bytes)
}

struct Session<W> {
    wire: W,
    last_id: u64,
    loaded: bool,
}

impl<W: Wire> Session<W> {
    const fn new(wire: W) -> Self {
        Self {
            wire,
            last_id: 0,
            loaded: false,
        }
    }

    fn page(&mut self, url: &str, most: usize) -> Result<Page, String> {
        self.call("Page.enable", &json!({}))?;
        let (_, shown) = self.document()?;
        if !same_page(&shown, url) {
            self.loaded = false;
            let answer = self.call("Page.navigate", &json!({ "url": url }))?;
            if let Some(e) = answer["errorText"].as_str().filter(|e| !e.is_empty()) {
                return Err(format!("the browser cannot open {url}: {e}"));
            }
            while !self.loaded {
                let message = self.next()?;
                self.note(&message);
            }
        }
        let (mut html, mut url) = self.html()?;
        let mut steady = 1;
        for _ in 0..MOST_LOOKS {
            if steady == STEADY_LOOKS {
                break;
            }
            self.wire.pause(LOOK_EVERY);
            let (now, at) = self.html()?;
            steady = if now.len() == html.len() {
                steady + 1
            } else {
                1
            };
            (html, url) = (now, at);
        }
        if html.len() > most {
            return Err(format!("{url} is larger than {most} bytes"));
        }
        Ok(Page { url, html })
    }

    fn html(&mut self) -> Result<(String, String), String> {
        let (node, url) = self.document()?;
        let answer = self.call("DOM.getOuterHTML", &json!({ "nodeId": node }))?;
        let html = answer["outerHTML"]
            .as_str()
            .ok_or("the browser sent no document")?;
        Ok((html.to_owned(), url))
    }

    /// Node id and address of the current document.
    fn document(&mut self) -> Result<(u64, String), String> {
        let answer = self.call("DOM.getDocument", &json!({ "depth": 0 }))?;
        let root = &answer["root"];
        match (root["nodeId"].as_u64(), root["documentURL"].as_str()) {
            (Some(id), Some(url)) => Ok((id, url.to_owned())),
            _ => Err("the browser sent no document".into()),
        }
    }

    /// Sends a command and waits for its answer. Events in between are noted.
    fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        self.wire
            .send(json!({ "id": id, "method": method, "params": params }).to_string())?;
        loop {
            let mut message = self.next()?;
            if message["id"].as_u64() != Some(id) {
                self.note(&message);
                continue;
            }
            if let Some(e) = message["error"]["message"].as_str() {
                return Err(format!("the browser refused {method}: {e}"));
            }
            return Ok(message["result"].take());
        }
    }

    fn next(&mut self) -> Result<Value, String> {
        serde_json::from_str(&self.wire.receive()?)
            .map_err(|e| format!("the browser sent something that is not JSON: {e}"))
    }

    fn note(&mut self, message: &Value) {
        self.loaded |= message["method"] == "Page.loadEventFired";
    }
}

/// Compares addresses without their fragments.
fn same_page(a: &str, b: &str) -> bool {
    let clean = |s: &str| {
        let mut url = Url::parse(s).ok()?;
        url.set_fragment(None);
        Some(url)
    };
    matches!((clean(a), clean(b)), (Some(a), Some(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Plays back `fixtures/devtools/session.json`, a session recorded from a real browser. Every
    /// command has to match the recorded one.
    struct Tape {
        lines: VecDeque<(String, Value)>,
    }

    fn tape() -> Tape {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/devtools/session.json"
        );
        let lines: Vec<(String, Value)> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        Tape {
            lines: lines.into(),
        }
    }

    impl Wire for Tape {
        fn send(&mut self, text: String) -> Result<(), String> {
            let sent: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(self.lines.pop_front(), Some(("send".to_owned(), sent)));
            Ok(())
        }
        fn receive(&mut self) -> Result<String, String> {
            match self.lines.pop_front() {
                Some((way, v)) if way == "receive" => Ok(v.to_string()),
                other => Err(format!("expected a message, the tape has {other:?}")),
            }
        }
        fn pause(&mut self, _: Duration) {}
    }

    const URL: &str = "http://127.0.0.1:4398/app.html";

    #[test]
    fn a_recorded_session_gives_the_page_that_scripts_built() {
        let mut session = Session::new(tape());
        let page = session.page(URL, 1 << 20).unwrap();
        assert!(session.wire.lines.is_empty(), "{:?}", session.wire.lines);
        assert_eq!(page.url, URL);
        let g = aether_core::analyze(&page.html, &page.url);
        let names: Vec<&str> = g.functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["search", "export_orders"]);
        // The same page without its scripts has nothing to call.
        let source = include_str!("../../../fixtures/devtools/app.html");
        assert!(aether_core::analyze(source, URL).functions.is_empty());
    }

    #[test]
    fn a_large_page_is_refused() {
        let e = Session::new(tape()).page(URL, 100).unwrap_err();
        assert!(e.contains("larger than 100"), "{e}");
    }

    #[test]
    fn browser_errors_are_passed_on() {
        let answer = |v: Value| ("receive".to_owned(), v);
        let sent = |id: u64, method: &str, params: Value| {
            (
                "send".to_owned(),
                json!({ "id": id, "method": method, "params": params }),
            )
        };
        let start = vec![
            sent(1, "Page.enable", json!({})),
            answer(json!({ "id": 1, "result": {} })),
            sent(2, "DOM.getDocument", json!({ "depth": 0 })),
        ];
        let mut refused = start.clone();
        refused.push(answer(
            json!({ "id": 2, "error": { "code": -32000, "message": "nope" } }),
        ));
        let e = Session::new(Tape {
            lines: refused.into(),
        })
        .page(URL, 100);
        assert_eq!(e.unwrap_err(), "the browser refused DOM.getDocument: nope");

        let mut offline = start;
        offline.extend([
            answer(json!({ "id": 2, "result": { "root": { "nodeId": 1, "documentURL": "about:blank" } } })),
            sent(3, "Page.navigate", json!({ "url": URL })),
            answer(json!({ "id": 3, "result": { "errorText": "net::ERR_CONNECTION_REFUSED" } })),
        ]);
        let e = Session::new(Tape {
            lines: offline.into(),
        })
        .page(URL, 100);
        assert!(e.unwrap_err().ends_with("net::ERR_CONNECTION_REFUSED"));
    }

    #[test]
    fn only_page_endpoints_are_accepted() {
        for bad in [
            "http://127.0.0.1:9222/devtools/page/A",
            "ws://127.0.0.1:9222/devtools/browser/A",
            "9222",
        ] {
            assert!(read(bad, URL, Limits::default()).is_err(), "{bad}");
        }
    }

    #[test]
    fn fragments_do_not_make_another_page() {
        assert!(same_page("http://a.example/x#1", "http://a.example/x"));
        assert!(same_page("http://a.example", "http://a.example/"));
        assert!(!same_page("http://a.example/x?1", "http://a.example/x"));
        assert!(!same_page("about:blank", "http://a.example/"));
    }
}
