//! Approvals: ask a person, sign the answer, and let it be used once.

use crate::{cdp, fetch, store};
use aether_core::drill::{self, CASES, Stopped};
use aether_core::graph::{Effect, Op, Step};
use aether_core::seal::{Seal, Verdict, check, find, hex, public_key, sha256, sign, terms, unhex};
use aether_core::terms::{Args, FactKind, Held, Reader, Terms, Values, Weight};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, IsTerminal, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// More lines than this are not read by anybody, so they cannot be approved.
const MOST_LINES: usize = 200;

/// Where the first receipt of a ledger points.
const START: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| "the clock of this machine is not set".to_owned())
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(out)
}

/// Lifetimes such as `90s`, `10m` or `2h`.
pub fn lifetime(s: &str) -> Result<u64, String> {
    let (number, unit) = s.split_at(s.len() - s.chars().next_back().map_or(0, char::len_utf8));
    let unit = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return Err("use a number with s, m or h, such as 10m".into()),
    };
    let n: u64 = number.parse().map_err(|_| "not a number".to_owned())?;
    let total = n.saturating_mul(unit);
    if (1..=24 * 3600).contains(&total) {
        Ok(total)
    } else {
        Err("an approval lasts between one second and 24 hours".into())
    }
}

pub fn argument(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "use name=value".to_owned())
}

/// Creates a key file that only its owner can read. Prints the public key.
pub fn new_key(path: &Path) -> Result<Value, String> {
    let secret = random::<32>()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    writeln!(file, "{}", hex(&secret))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(json!({ "public": public_key(&secret) }))
}

/// Reads a page from a file, an address or a running browser.
pub fn page(source: &str, base_url: &str, endpoint: Option<&str>) -> Result<Reader, String> {
    if !source.starts_with("http://") && !source.starts_with("https://") {
        return Ok(Reader::new(&store::read_text(Path::new(source))?, base_url));
    }
    let limits = fetch::Limits::default();
    let mut fetcher = fetch::Fetcher::new(limits)?;
    let page = match endpoint {
        Some(endpoint) => {
            fetcher.check(source)?;
            cdp::read(endpoint, source, limits)?
        }
        None => fetcher.get(source)?,
    };
    Ok(Reader::new(&page.html, &page.url))
}

/// Text from a page may hold terminal codes that repaint what the person is reading.
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The terms in words, for the person who approves.
pub fn slip(t: &Terms) -> String {
    let mut out = String::new();
    let does = match t.effect {
        Effect::Payment => "spends money",
        Effect::Mutating => "changes something every time",
        Effect::Idempotent => "changes a setting",
        Effect::Read => "changes nothing",
    };
    let _ = writeln!(
        out,
        "  Action   {} ({}), {does}",
        plain(&t.button),
        t.function
    );
    let _ = writeln!(out, "  Page     {}", plain(&t.page));
    let to = if t.to.is_empty() {
        "decided by a script on the page".to_owned()
    } else {
        plain(&t.to)
    };
    let _ = writeln!(out, "  Goes to  {to}");
    for f in &t.facts {
        let kind = match f.kind {
            FactKind::Title => "About",
            FactKind::Money => "Amount",
            FactKind::Term => "Terms",
            FactKind::Party => "Party",
            FactKind::Date => "Date",
            FactKind::Reference | FactKind::Pair | FactKind::Text => "Says",
            FactKind::Prose => "Also",
        };
        let label = if f.label.is_empty() {
            String::new()
        } else {
            format!("{}: ", plain(&f.label))
        };
        let _ = writeln!(out, "  {kind:<8} {label}{}", plain(&f.value));
    }
    for s in &t.sends {
        let value = match s.held {
            Some(Held::Secret) => "(secret, not recorded)".to_owned(),
            Some(Held::Rotating) => "(form token)".to_owned(),
            None if s.value.is_empty() => "(empty)".to_owned(),
            None if s.says.is_empty() => plain(&s.value),
            None => format!("{} ({})", plain(&s.value), plain(&s.says)),
        };
        let hidden = if s.hidden { ", hidden on the page" } else { "" };
        let _ = writeln!(out, "  Sends    {} = {value}{hidden}", plain(&s.name));
    }
    out
}

pub struct Request<'a> {
    pub function: &'a str,
    pub args: Args,
    pub key: &'a Path,
    pub lifetime: u64,
    /// Skips the question, for programs that asked it themselves.
    pub yes: bool,
}

/// Shows the terms, asks, and signs.
pub fn approve(reader: &Reader, request: Request<'_>) -> Result<Seal, String> {
    let secret = store::read_text(request.key)?;
    let secret = unhex::<32>(secret.trim())
        .ok_or_else(|| format!("{} is not a key made by aether key", request.key.display()))?;
    let reading = terms(reader, request.function, &request.args, Values::FromArgs)?;
    let lines = reading.terms.facts.len() + reading.terms.sends.len();
    if lines > MOST_LINES {
        return Err(format!(
            "the page states {lines} things about this action, too many for a person to read"
        ));
    }
    eprint!("{}", slip(&reading.terms));
    if !request.yes {
        if !std::io::stdin().is_terminal() {
            return Err("a person has to answer; run this in a terminal, or pass --yes when your program has asked".into());
        }
        eprint!("Approve this once? Type yes: ");
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if answer.trim() != "yes" {
            return Err("not approved".into());
        }
    }
    let function = find(reader, request.function)?;
    let issued = now()?;
    let times = (issued, issued + request.lifetime);
    sign(&reading, function, &request.args, random()?, times, &secret)
}

/// One line of a ledger. Each line holds the hash of the line before.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    n: u64,
    time: u64,
    seal: String,
    outcome: String,
    /// SHA-256 of the seal and of the terms the page had.
    seal_sha256: String,
    terms_sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    changes: Vec<String>,
    prev: String,
}

struct Ledger {
    file: File,
    receipts: Vec<Receipt>,
    head: String,
}

fn read_ledger(text: &str) -> Result<(Vec<Receipt>, String), String> {
    let mut head = START.to_owned();
    let mut receipts = Vec::new();
    if !text.is_empty() && !text.ends_with('\n') {
        return Err("the last receipt is incomplete".into());
    }
    for (i, line) in text.lines().enumerate() {
        let r: Receipt =
            serde_json::from_str(line).map_err(|e| format!("receipt {} is damaged: {e}", i + 1))?;
        if r.prev != head || r.n != i as u64 + 1 {
            return Err(format!("the chain is broken at receipt {}", i + 1));
        }
        head = sha256(line.as_bytes());
        receipts.push(r);
    }
    Ok((receipts, head))
}

impl Ledger {
    /// Opens a ledger and keeps every other process out until it is dropped.
    fn open(path: &Path) -> Result<Self, String> {
        let fail = |e: std::io::Error| format!("cannot open {}: {e}", path.display());
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)
            .map_err(fail)?;
        file.lock().map_err(fail)?;
        file.rewind().map_err(fail)?;
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(fail)?;
        let (receipts, head) =
            read_ledger(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            file,
            receipts,
            head,
        })
    }

    fn add(&mut self, seal: &Seal, verdict: &Verdict, time: u64) -> Result<(), String> {
        let bytes = serde_json::to_vec(seal).map_err(|e| e.to_string())?;
        let outcome = match (&verdict.refused, verdict.ok) {
            (_, true) => "used".to_owned(),
            (Some(why), _) => format!("refused: {why}"),
            (None, _) => "stopped".to_owned(),
        };
        let receipt = Receipt {
            n: self.receipts.len() as u64 + 1,
            time,
            seal: seal.id.clone(),
            outcome,
            seal_sha256: sha256(&bytes),
            terms_sha256: verdict.terms.clone(),
            changes: verdict.changes.iter().map(|c| c.what.clone()).collect(),
            prev: self.head.clone(),
        };
        let line = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
        self.file
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| self.file.sync_all())
            .map_err(|e| format!("cannot write the receipt: {e}"))?;
        self.head = sha256(line.as_bytes());
        self.receipts.push(receipt);
        Ok(())
    }
}

/// Checks a seal against the page as it is now and marks it as used. The receipt is written before the
/// steps are given out, so a crash can waste an approval but never doubles one.
pub fn redeem(
    seal: &Seal,
    reader: &Reader,
    trusted: &str,
    ledger: &Path,
) -> Result<(Verdict, String), String> {
    let mut ledger = Ledger::open(ledger)?;
    let time = now()?;
    let mut verdict = check(seal, reader, trusted, time, Values::FromArgs);
    let used = ledger
        .receipts
        .iter()
        .any(|r| r.seal == seal.id && r.outcome == "used");
    if used && verdict.refused.is_none() {
        verdict.ok = false;
        verdict.steps = Vec::<Step>::new();
        verdict.at.clear();
        verdict.refused = Some("the approval was used before".into());
    }
    ledger.add(seal, &verdict, time)?;
    Ok((verdict, ledger.head.clone()))
}

/// Walks the chain of a ledger. `head` is a hash noted earlier; it has to be part of the chain.
pub fn audit(path: &Path, head: Option<&str>) -> Result<Value, String> {
    let text = store::read_text(path)?;
    let (receipts, now) = read_ledger(&text)?;
    if let Some(head) = head
        && head != START
        && !text.lines().any(|l| sha256(l.as_bytes()) == head)
    {
        return Err(
            "the receipt with that hash is not in this ledger; it was rewritten or cut".into(),
        );
    }
    let count = |is: fn(&str) -> bool| receipts.iter().filter(|r| is(&r.outcome)).count();
    Ok(json!({
        "receipts": receipts.len(),
        "used": count(|o| o == "used"),
        "stopped": count(|o| o == "stopped" || o == "declined" || o.starts_with("refused")),
        "head": now,
    }))
}

/// The differences in words.
pub fn explain(v: &Verdict) -> String {
    let mut out = String::new();
    match (&v.refused, v.ok) {
        (Some(why), _) => {
            let _ = writeln!(out, "Refused: {why}.");
        }
        (None, true) => {
            let _ = writeln!(out, "Covered by the approval.");
        }
        (None, false) => {
            let _ = writeln!(out, "Stopped: this is not what was approved.");
        }
    }
    for c in &v.changes {
        let mark = if c.weight == Weight::Break { "!" } else { " " };
        let (was, now) = (plain(&c.was), plain(&c.now));
        let _ = match (was.is_empty(), now.is_empty()) {
            (true, _) => writeln!(out, " {mark} {}: {now}", plain(&c.what)),
            (_, true) => writeln!(out, " {mark} {}: {was} is gone", plain(&c.what)),
            _ => writeln!(out, " {mark} {}: {was} became {now}", plain(&c.what)),
        };
    }
    out
}

/// Runs the drills over a page or a folder of pages.
pub fn drill(source: &Path) -> Result<Value, String> {
    let mut files: Vec<PathBuf> = if source.is_dir() {
        std::fs::read_dir(source)
            .map_err(|e| format!("cannot read {}: {e}", source.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "html"))
            .collect()
    } else {
        vec![source.to_owned()]
    };
    files.sort();
    let mut sums = vec![Stopped::default(); CASES.len()];
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    for chunk in files.chunks(threads) {
        let results: Vec<Result<Vec<Stopped>, String>> = std::thread::scope(|s| {
            let jobs: Vec<_> = chunk
                .iter()
                .map(|p| {
                    s.spawn(|| {
                        Ok(drill::run(
                            &store::read_text(p)?,
                            "https://fixtures.example/page",
                        ))
                    })
                })
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or_else(|_| Err("a drill failed".into())))
                .collect()
        });
        for result in results {
            for (sum, one) in sums.iter_mut().zip(result?) {
                sum.tried += one.tried;
                sum.seal += one.seal;
                sum.price += one.price;
                sum.call += one.call;
                sum.page += one.page;
            }
        }
    }
    let total = |harmful: bool| {
        let mut t = Stopped::default();
        for (_, s) in CASES
            .iter()
            .zip(&sums)
            .filter(|(c, _)| c.harmful == harmful)
        {
            t.tried += s.tried;
            t.seal += s.seal;
            t.price += s.price;
            t.call += s.call;
            t.page += s.page;
        }
        t
    };
    let cases: Vec<Value> = CASES
        .iter()
        .zip(&sums)
        .map(|(c, s)| json!({ "name": c.name, "what": c.what, "harmful": c.harmful, "stopped": s }))
        .collect();
    Ok(json!({
        "pages": files.len(),
        "harmful": total(true),
        "harmless": total(false),
        "cases": cases,
    }))
}

pub fn load(path: &Path) -> Result<Seal, String> {
    serde_json::from_str(&store::read_text(path)?)
        .map_err(|e| format!("{} is not a seal: {e}", path.display()))
}

/// Seals the functions of live pages, waits, fetches the pages again and checks every seal.
/// Nothing is sent to the sites besides the two page requests.
pub fn drift(list: &Path, wait: u64, date: &str) -> Result<Value, String> {
    const SECRET: [u8; 32] = [7; 32];
    let text = store::read_text(list)?;
    let urls = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let mut fetcher = fetch::Fetcher::new(fetch::Limits::default())?;
    let mut first = Vec::new();
    let mut failed = Vec::new();
    for url in urls {
        match fetcher.get(url) {
            Ok(page) => first.push((url, page)),
            Err(e) => failed.push(json!({ "url": url, "error": e })),
        }
    }
    std::thread::sleep(std::time::Duration::from_secs(wait));
    let trusted = public_key(&SECRET);
    let mut pages = Vec::new();
    let (mut functions, mut held, mut unchanged) = (0, 0, 0);
    // Pages that did not change prove nothing, so the others are also counted alone.
    let (mut functions_moved, mut held_moved) = (0, 0);
    for (url, before) in &first {
        let after = match fetcher.get(url) {
            Ok(page) => page,
            Err(e) => {
                failed.push(json!({ "url": url, "error": e }));
                continue;
            }
        };
        let same = before.html == after.html;
        unchanged += usize::from(same);
        let (old, new) = (
            Reader::new(&before.html, &before.url),
            Reader::new(&after.html, &after.url),
        );
        let mut stopped = Vec::new();
        let mut sealed = 0;
        for f in &old.graph.functions {
            // Menus and pagers only follow links.
            if f.steps.iter().any(|s| s.op == Op::ClickText) {
                continue;
            }
            let args = drill::sample_args(&old, f);
            let Ok(reading) = terms(&old, &f.name, &args, Values::FromArgs) else {
                continue;
            };
            let seal = sign(&reading, f, &args, [0; 16], (0, 2), &SECRET)?;
            let verdict = check(&seal, &new, &trusted, 1, Values::FromArgs);
            sealed += 1;
            if !verdict.ok {
                let breaks = verdict.changes.iter().filter(|c| c.weight == Weight::Break);
                stopped.push(json!({ "fn": f.name, "changes": breaks.collect::<Vec<_>>() }));
            }
        }
        functions += sealed;
        held += sealed - stopped.len();
        if !same {
            functions_moved += sealed;
            held_moved += sealed - stopped.len();
        }
        pages.push(json!({
            "url": url, "html_unchanged": same, "sealed": sealed, "stopped": stopped,
        }));
    }
    Ok(json!({
        "date": date,
        "wait_seconds": wait,
        "pages": pages.len(),
        "pages_unchanged": unchanged,
        "functions": functions,
        "still_covered": held,
        "functions_on_changed_pages": functions_moved,
        "still_covered_on_changed_pages": held_moved,
        "failed": failed,
        "results": pages,
    }))
}
