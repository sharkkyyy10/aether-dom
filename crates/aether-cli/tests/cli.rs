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

#[test]
fn the_committed_drill_is_current() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let now = ok(&["drill", &format!("{root}/fixtures/pages")]);
    let path = format!("{root}/results/seal-drill.json");
    let committed: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        now, committed,
        "run: cargo run -p aether-cli -- drill fixtures/pages --out results/seal-drill.json"
    );
    assert_eq!(now["harmful"]["seal"], now["harmful"]["tried"]);
    assert_eq!(now["harmless"]["seal"], 0);
}

#[test]
fn an_approval_is_asked_for_checked_and_used_once() {
    let temp = Temp::new("seal");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let page = format!("{root}/fixtures/seal/checkout.html");
    let (key, seal, ledger) = (
        temp.path("key"),
        temp.path("seal.json"),
        temp.path("l.jsonl"),
    );
    let public = ok(&["key", &key])["public"].as_str().unwrap().to_owned();
    fails(&["key", &key], "cannot create");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let base = ["--base-url", "https://shop.example/checkout"];
    let approve = |more: &[&str]| {
        let mut args = vec![
            "approve",
            &page,
            "--fn",
            "place_order",
            "--key",
            &key,
            "--out",
            &seal,
        ];
        args.extend(base);
        args.extend(more);
        aether(&args)
    };
    // Without a terminal nobody can say yes.
    let out = approve(&[]);
    assert!(!out.status.success() && !Path::new(&seal).exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("a person has to answer"));
    let out = approve(&["--yes", "--arg", "quantity=9"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("quantity does not accept 9"));
    // A page can try to bury the line that matters.
    let flood: String = (0..300).map(|i| format!("<p>Fee £{i}.00</p>")).collect();
    let buried = temp.path("buried.html");
    std::fs::write(
        &buried,
        format!("<main>{flood}<form method=post action=/p><button>Pay now</button></form></main>"),
    )
    .unwrap();
    fails(
        &[
            "approve", &buried, "--fn", "pay_now", "--key", &key, "--yes",
        ],
        "too many for a person",
    );
    let out = approve(&["--yes", "--arg", "quantity=2"]);
    assert!(out.status.success());
    let slip = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        slip.contains("Total: £142.00") && slip.contains("payee = NK-2291, hidden"),
        "{slip}"
    );

    let redeem = |page: &str, trust: &str| {
        let mut args = vec!["redeem", &seal, page, "--trust", trust, "--ledger", &ledger];
        args.extend(base);
        let out = aether(&args);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.success(), v["ok"] == true);
        v
    };
    let html = std::fs::read_to_string(&page).unwrap();
    let changed = temp.path("changed.html");
    std::fs::write(&changed, html.replace("NK-2291", "XX-9")).unwrap();
    let v = redeem(&changed, &public);
    assert_eq!(v["changes"][0]["what"], "sends payee");
    assert_eq!(v["do"], serde_json::json!([]));
    assert_eq!(
        redeem(&page, &"0".repeat(64))["refused"],
        "the seal was made with another key"
    );

    // Eight processes want the same approval. One gets it.
    let wins = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..8)
            .map(|_| s.spawn(|| redeem(&page, &public)["ok"] == true))
            .collect();
        jobs.into_iter()
            .map(|j| usize::from(j.join().unwrap()))
            .sum::<usize>()
    });
    assert_eq!(wins, 1);

    // The confirmation page has to agree with the approval.
    let done = temp.path("done.html");
    std::fs::write(&done, "<main><h1>Thanks</h1><p>Total: £142.00</p></main>").unwrap();
    assert_eq!(ok(&["settle", &seal, &done])["outcome"], "confirmed");
    std::fs::write(&done, "<main><h1>Thanks</h1><p>Total: £162.00</p></main>").unwrap();
    let out = aether(&["settle", &seal, &done]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("the page says GBP 162.00"));
    let mirror = |other: &str| aether(&["mirror", &page, other, "--fn", "place_order"]);
    assert_eq!(mirror(&page).status.code(), Some(0));
    std::fs::write(&changed, html.replace("£142.00", "£129.00")).unwrap();
    let out = mirror(&changed);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("£129.00"));

    let report = ok(&["audit", &ledger]);
    assert_eq!(
        (&report["receipts"], &report["used"]),
        (&10.into(), &1.into())
    );
    let head = report["head"].as_str().unwrap();
    assert_eq!(ok(&["audit", &ledger, "--head", head])["receipts"], 10);
    let text = std::fs::read_to_string(&ledger).unwrap();
    let short: Vec<&str> = text.lines().take(9).collect();
    std::fs::write(&ledger, short.join("\n") + "\n").unwrap();
    fails(&["audit", &ledger, "--head", head], "rewritten or cut");
    std::fs::write(&ledger, text.replacen("stopped", "used", 1)).unwrap();
    fails(&["audit", &ledger], "chain is broken at receipt 2");
}

#[test]
fn an_annotation_patch_applies_with_git() {
    let temp = Temp::new("annotate");
    let site = temp.path("site");
    std::fs::create_dir_all(format!("{site}/sub folder")).unwrap();
    for name in ["shop-category", "login", "fr-inscription", "shop-checkout"] {
        std::fs::copy(fixture(name), format!("{site}/{name}.html")).unwrap();
    }
    // Windows line ends, a name with spaces, and no line end at the end of the file.
    let form = "<p>x</p>\r\n<form method=post><input name=mail type=email>\r\n<button>Subscribe</button></form>";
    std::fs::write(format!("{site}/sub folder/a b.html"), form).unwrap();
    std::fs::write(format!("{site}/plain.html"), "<p>no forms</p>").unwrap();

    let out = aether(&["annotate", &site]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("6 pages, 5 pages changed"));
    std::fs::write(temp.path("tools.patch"), &out.stdout).unwrap();

    let written = temp.path("out");
    assert!(
        aether(&["annotate", &site, "--out", &written])
            .status
            .success()
    );
    let git = Command::new("git")
        .args(["apply", "--whitespace=nowarn", "../tools.patch"])
        .current_dir(&site)
        .env("GIT_CEILING_DIRECTORIES", &temp.0)
        .output()
        .unwrap();
    assert!(
        git.status.success(),
        "{}",
        String::from_utf8_lossy(&git.stderr)
    );
    for name in [
        "shop-category.html",
        "login.html",
        "shop-checkout.html",
        "sub folder/a b.html",
    ] {
        let read = |dir: &str| std::fs::read(format!("{dir}/{name}")).unwrap();
        assert_eq!(read(&site), read(&written), "{name}");
        assert!(
            String::from_utf8_lossy(&read(&site)).contains(" toolname=\""),
            "{name}"
        );
    }
    assert!(!Path::new(&format!("{written}/plain.html")).exists());

    // Everything is annotated now, so there is nothing left to do.
    let again = aether(&["annotate", &site, "--write"]);
    assert!(String::from_utf8_lossy(&again.stderr).contains(" 0 pages changed"));
}

#[test]
fn a_breaking_contract_needs_a_major_version() {
    let temp = Temp::new("contract");
    let form = |field: &str| {
        format!("<form role=search><input name={field}><button>Search</button></form>")
    };
    let (old, new, page) = (
        temp.path("old.json"),
        temp.path("new.json"),
        temp.path("p.html"),
    );
    std::fs::write(&page, form("q")).unwrap();
    assert!(aether(&["contract", &page, "--out", &old]).status.success());
    std::fs::write(&page, form("query")).unwrap();
    for (version, code) in [("1.1.0", 1), ("2.0.0", 0)] {
        let made = aether(&[
            "contract",
            &page,
            "--contract-version",
            version,
            "--out",
            &new,
        ]);
        assert!(made.status.success());
        let out = aether(&["diff-contract", &old, &new]);
        assert_eq!(out.status.code(), Some(code), "{version}");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(text.contains("major  search.q was removed"), "{text}");
    }
    assert_eq!(
        ok(&["diff-contract", &old, &new, "--json"])["next"],
        "2.0.0"
    );
    fails(&["diff-contract", &new, &old], "goes back");
    fails(
        &["diff-contract", &old, &fixture("login")],
        "not valid JSON",
    );
    fails(
        &["contract", temp.0.join("nothing").to_str().unwrap()],
        "cannot read",
    );
}

#[test]
fn the_sample_contract_history_is_current() {
    let temp = Temp::new("history");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let (site, out) = (temp.path("site"), temp.path("agent-contract.json"));
    std::fs::create_dir_all(&site).unwrap();
    for version in ["1.0.0", "1.1.0", "2.0.0", "2.1.0", "3.0.0"] {
        std::fs::copy(
            format!("{root}/fixtures/versions/{version}.html"),
            format!("{site}/index.html"),
        )
        .unwrap();
        let made = aether(&[
            "contract",
            &site,
            "--contract-version",
            version,
            "--history",
            &out,
        ]);
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
    }
    let saved = format!("{root}/site/public/samples/northkiln/.well-known/agent-contract.json");
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        std::fs::read_to_string(saved).unwrap(),
        "run scripts/versions.sh"
    );
    // A published history is a contract too, so the next release can be compared with it.
    assert_eq!(
        ok(&["diff-contract", &out, &out, "--json"])["needs"],
        "none"
    );
    let last: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(
        last["history"][1]["migrations"]["rename"]["search_v1"],
        "search"
    );
}
