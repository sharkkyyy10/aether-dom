//! Runs the real binary, against files and against a local web server.

#![allow(clippy::unwrap_used, clippy::expect_used)] // This file is a test.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_http::{Header, Response, Server};

fn aether(args: &[&str]) -> Output {
    // Local servers must be reached directly, whatever proxy this machine uses.
    Command::new(env!("CARGO_BIN_EXE_aether"))
        .args(args)
        .env("NO_PROXY", "127.0.0.1")
        .output()
        .unwrap()
}

fn ok(args: &[&str]) -> Value {
    let out = aether(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn fails(args: &[&str], want: &str) {
    let out = aether(args);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success(), "{args:?} should fail");
    assert!(err.contains(want), "{args:?}: {err}");
}

fn fixture(name: &str) -> String {
    format!(
        "{}/../../fixtures/pages/{name}.html",
        env!("CARGO_MANIFEST_DIR")
    )
}

/// A folder that is removed when the test ends.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("aether-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, file: &str) -> String {
        self.0.join(file).to_str().unwrap().to_owned()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Handler = dyn Fn(&str) -> Response<Box<dyn std::io::Read + Send>> + Send + Sync;

/// A web server on a free port, with a log of the requests it saw.
struct Site {
    base: String,
    log: Arc<Mutex<Vec<(String, String)>>>,
}

impl Site {
    fn start(handler: Arc<Handler>) -> Self {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&log);
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let agent = request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("User-Agent"))
                    .map(|h| h.value.to_string())
                    .unwrap_or_default();
                seen.lock().unwrap().push((request.url().to_owned(), agent));
                let handler = Arc::clone(&handler);
                std::thread::spawn(move || {
                    let response = handler(request.url());
                    let _ = request.respond(response);
                });
            }
        });
        Self { base, log }
    }
}

fn html(body: impl Into<Vec<u8>>) -> Response<Box<dyn std::io::Read + Send>> {
    Response::from_data(body)
        .with_header("Content-Type: text/html".parse::<Header>().unwrap())
        .boxed()
}

fn status(code: u16) -> Response<Box<dyn std::io::Read + Send>> {
    Response::from_string("no").with_status_code(code).boxed()
}

#[test]
fn file_save_expand_and_diff_work_together() {
    let t = Temp::new("files");
    let (a, b) = (t.path("a.json"), t.path("b.json"));
    let view = ok(&[
        "file",
        &fixture("shop-cart-before"),
        "--save",
        &a,
        "--budget",
        "120",
    ]);
    assert!(view.to_string().len() <= 480);
    ok(&["file", &fixture("shop-cart-after"), "--save", &b]);
    assert_eq!(ok(&["expand", &a, "search"])["fn"], "search");
    let changes = ok(&["diff", &a, &b]);
    assert!(
        changes
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["from"] == "1" && c["to"] == "2"),
        "{changes}"
    );
    fails(&["expand", &a, "n77"], "there is no n77");
}

#[test]
fn bad_input_gives_a_clear_message() {
    let t = Temp::new("bad");
    let view = t.path("view.json");
    std::fs::write(&view, r#"{"lod":1}"#).unwrap();
    fails(&["expand", &view, "n1"], "--save");
    std::fs::write(&view, "{").unwrap();
    fails(&["diff", &view, &view], "not valid JSON");
    fails(&["file", "/does/not/exist.html"], "cannot read");
    fails(
        &["file", &fixture("login"), "--budget", "10"],
        "smallest budget",
    );
    fails(&["file", &fixture("login"), "--level", "9"], "use auto");
    fails(
        &["file", &fixture("login"), "--site-cache", "x.json"],
        "--base-url",
    );
}

#[test]
fn fetch_identifies_itself_and_follows_redirects() {
    let site = Site::start(Arc::new(|url| match url {
        "/robots.txt" => status(404),
        "/old" => Response::from_string("")
            .with_status_code(302)
            .with_header("Location: /new".parse::<Header>().unwrap())
            .boxed(),
        _ => html(std::fs::read(fixture("login")).unwrap()),
    }));
    let v = ok(&["fetch", &format!("{}/old", site.base)]);
    assert_eq!(v["url"], format!("{}/new", site.base));
    assert_eq!(v["fns"][0]["fn"], "login");
    let log = site.log.lock().unwrap();
    assert_eq!(
        log.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
        ["/robots.txt", "/old", "/new"]
    );
    assert!(
        log.iter()
            .all(|l| l.1.starts_with("AetherDOM/") && l.1.contains("(+https://")),
        "{log:?}"
    );
}

#[test]
fn fetch_respects_robots_txt() {
    let site = Site::start(Arc::new(|url| match url {
        "/robots.txt" => Response::from_string("User-agent: *\nDisallow: /private").boxed(),
        "/hop" => Response::from_string("")
            .with_status_code(301)
            .with_header("Location: /private/x".parse::<Header>().unwrap())
            .boxed(),
        _ => html("<title>t</title><main>ok</main>"),
    }));
    ok(&["fetch", &format!("{}/public", site.base)]);
    fails(
        &["fetch", &format!("{}/private/page", site.base)],
        "robots.txt",
    );
    fails(&["fetch", &format!("{}/hop", site.base)], "robots.txt");
    assert!(
        site.log
            .lock()
            .unwrap()
            .iter()
            .all(|l| !l.0.starts_with("/private"))
    );
}

#[test]
fn a_broken_robots_txt_means_no() {
    let site = Site::start(Arc::new(|url| {
        if url == "/robots.txt" {
            status(503)
        } else {
            html("x")
        }
    }));
    fails(&["fetch", &site.base], "robots.txt");
}

#[test]
fn fetch_stops_at_the_size_limit() {
    let site = Site::start(Arc::new(|url| match url {
        "/robots.txt" => status(404),
        "/big" => html(vec![b'a'; 5 * 1024 * 1024 + 1]),
        _ => html(vec![b'a'; 5 * 1024 * 1024]),
    }));
    fails(&["fetch", &format!("{}/big", site.base)], "larger than");
    ok(&["fetch", &format!("{}/just-fits", site.base)]);
}

/// Sends one byte every 200 ms, for ever.
struct Drip;

impl std::io::Read for Drip {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(Duration::from_millis(200));
        buf[0] = b'.';
        Ok(1)
    }
}

#[test]
fn a_slow_server_hits_the_deadline() {
    let site = Site::start(Arc::new(|url| match url {
        "/robots.txt" => status(404),
        "/drip" => Response::new(
            200.into(),
            vec![],
            Box::new(Drip) as Box<dyn std::io::Read + Send>,
            Some(1_000_000),
            None,
        ),
        _ => {
            std::thread::sleep(Duration::from_secs(30));
            html("late")
        }
    }));
    let start = Instant::now();
    std::thread::scope(|s| {
        // One page never answers, the other always sends a little more.
        for path in ["drip", "never"] {
            let url = format!("{}/{path}", site.base);
            s.spawn(move || fails(&["fetch", &url], "took longer than 10s"));
        }
    });
    assert!(
        start.elapsed() < Duration::from_secs(14),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn only_web_pages_over_http_are_fetched() {
    let site = Site::start(Arc::new(|url| match url {
        "/robots.txt" => status(404),
        "/pdf" => Response::from_string("%PDF")
            .with_header("Content-Type: application/pdf".parse::<Header>().unwrap())
            .boxed(),
        "/escape" => Response::from_string("")
            .with_status_code(302)
            .with_header("Location: file:///etc/passwd".parse::<Header>().unwrap())
            .boxed(),
        _ => status(500),
    }));
    fails(&["fetch", "file:///etc/passwd"], "only http and https");
    fails(&["fetch", "ftp://example.com/"], "only http and https");
    fails(
        &["fetch", &format!("{}/escape", site.base)],
        "only http and https",
    );
    fails(&["fetch", &format!("{}/pdf", site.base)], "not a web page");
    fails(&["fetch", &format!("{}/error", site.base)], "500");
}

#[test]
fn the_site_cache_and_verify_notice_a_new_design() {
    let redesigned = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let (new, count) = (Arc::clone(&redesigned), Arc::clone(&hits));
    let site = Site::start(Arc::new(move |url| {
        count.fetch_add(1, Ordering::SeqCst);
        match url {
            "/robots.txt" => status(404),
            "/p/stoneware-mug" if new.load(Ordering::SeqCst) => {
                html(std::fs::read(fixture("fr-boutique")).unwrap())
            }
            "/p/stoneware-mug" => html(std::fs::read(fixture("shop-product-mug")).unwrap()),
            _ => html(std::fs::read(fixture("shop-product-lamp")).unwrap()),
        }
    }));
    let t = Temp::new("cache");
    let cache = t.path("deep/sites.json");
    fails(&["verify", "--site-cache", &cache], "cannot read");
    let first = ok(&[
        "fetch",
        &format!("{}/p/stoneware-mug", site.base),
        "--site-cache",
        &cache,
    ]);
    assert!(first.get("fns").is_some_and(Value::is_array));
    let second = ok(&[
        "fetch",
        &format!("{}/p/harbour-lamp", site.base),
        "--site-cache",
        &cache,
    ]);
    assert_eq!(second["template"], "t1");
    assert_eq!(second["data"]["price"], "£142.00");
    assert!(Path::new(&cache).exists());

    assert_eq!(ok(&["verify", "--site-cache", &cache])["status"], "ok");
    redesigned.store(true, Ordering::SeqCst);
    let out = aether(&["verify", "--site-cache", &cache]);
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["status"], "recompiled");
    assert!(
        report["broken"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "#add-form"),
        "{report}"
    );
    // The template was compiled again, so the new design now verifies.
    assert_eq!(ok(&["verify", "--site-cache", &cache])["status"], "ok");
}

#[test]
fn the_committed_benchmark_is_current() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let now = ok(&["bench", &format!("{root}/fixtures/pages")]);
    let path = format!("{root}/site/public/samples/bench.json");
    let committed: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        now, committed,
        "run: cargo run -p aether-cli -- bench fixtures/pages --out site/public/samples/bench.json"
    );
}
