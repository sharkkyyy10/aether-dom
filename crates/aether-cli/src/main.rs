//! The `aether` command.

mod annotate;
mod bench;
mod cdp;
mod contract;
mod fetch;
mod robots;
mod seal;
mod store;
mod verify;

use aether_core::budget::{MAX_LEVEL, MIN_BUDGET, expand, render};
use aether_core::extract::Doc;
use aether_core::graph::IntentGraph;
use aether_core::intents::graph;
use aether_core::seal::terms;
use aether_core::signature::Sites;
use aether_core::terms::{Reader, Values};
use aether_core::witness::{Outcome, mirror, settle};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Migrations are part of the command line unless it is built with `MOONSHOT=0`.
const MOONSHOT: bool = match option_env!("MOONSHOT") {
    Some(v) => !matches!(v.as_bytes(), b"0"),
    None => true,
};

/// Compiles web pages into typed, callable functions that fit a token budget.
#[derive(Parser)]
#[command(name = "aether", version, max_term_width = 100)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct View {
    /// Most tokens to print (one token is counted as four bytes)
    #[arg(long, default_value_t = 500, value_parser = budget)]
    budget: usize,
    /// Highest level of detail: auto, 0, 1, 2 or 3
    #[arg(long, default_value = "auto", value_parser = level)]
    level: u8,
    /// Also write the complete graph to this file, for `expand` and `diff`
    #[arg(long, value_name = "FILE")]
    save: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch a page and print its intent graph
    Fetch {
        url: String,
        #[command(flatten)]
        view: View,
        /// Remember templates here; later pages of a known template print only their data
        #[arg(long, value_name = "FILE")]
        site_cache: Option<PathBuf>,
        /// Read the page from this tab of a running browser, for pages that scripts build
        #[arg(long, value_name = "WS_URL")]
        cdp: Option<String>,
    },
    /// Print the intent graph of a saved page
    File {
        path: PathBuf,
        #[command(flatten)]
        view: View,
        /// Address the page came from
        #[arg(long, default_value = "")]
        base_url: String,
        /// Remember templates here; needs --base-url
        #[arg(long, value_name = "FILE", requires = "base_url")]
        site_cache: Option<PathBuf>,
    },
    /// Show one part of a graph written with --save
    Expand {
        graph: PathBuf,
        /// An id from an `expand` marker, such as n5, n5@20, search or fns@4
        id: String,
        #[arg(long, default_value_t = 300, value_parser = budget)]
        budget: usize,
    },
    /// Print what changed between two graphs written with --save
    Diff { before: PathBuf, after: PathBuf },
    /// Fetch the pages behind the compiled templates again and report drift
    Verify {
        #[arg(long, value_name = "FILE", default_value = ".aether/sites.json")]
        site_cache: PathBuf,
    },
    /// Describe the forms of built pages to agents with WebMCP attributes; prints a patch
    Annotate {
        /// A page, or a folder with the built site
        source: PathBuf,
        /// Change the files in place instead of printing a patch
        #[arg(long, conflicts_with = "out")]
        write: bool,
        /// Write the changed pages into this folder
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
    },
    /// Write the agent contract of a built site: tools, parameters, types and side effects
    Contract {
        /// A page, or a folder with the built site
        source: PathBuf,
        /// Version of the contract
        #[arg(
            long = "contract-version",
            value_name = "X.Y.Z",
            default_value = "1.0.0"
        )]
        number: String,
        /// Write the contract here instead of printing it
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// Add this version to a published history, such as dist/.well-known/agent-contract.json, with the
        /// migrations from the version before
        #[arg(long, value_name = "FILE", conflicts_with = "out", hide = !MOONSHOT)]
        history: Option<PathBuf>,
    },
    /// Compare two contracts; fails when the new version number is too small for the changes
    DiffContract {
        old: PathBuf,
        new: PathBuf,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Create the key that signs a person's approvals; prints its public part
    Key { path: PathBuf },
    /// Show a person what a call will do, ask, and seal the answer
    Approve {
        /// A saved page or an address
        source: String,
        /// The function to approve
        #[arg(long = "fn", value_name = "NAME")]
        function: String,
        /// An argument of the call; repeat for more
        #[arg(long = "arg", value_name = "NAME=VALUE", value_parser = seal::argument)]
        args: Vec<(String, String)>,
        /// Key made by `aether key`; keep it where the agent cannot read it
        #[arg(long, value_name = "FILE")]
        key: PathBuf,
        /// How long the approval lasts: 90s, 10m or 2h
        #[arg(long = "for", value_name = "TIME", default_value = "10m", value_parser = seal::lifetime)]
        lifetime: u64,
        /// Address a saved page came from
        #[arg(long, default_value = "")]
        base_url: String,
        /// Read the page from this tab of a running browser
        #[arg(long, value_name = "WS_URL")]
        cdp: Option<String>,
        /// Do not ask, because the calling program already did
        #[arg(long)]
        yes: bool,
        /// Write the seal here instead of printing it
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Check a seal against the page as it is now, use it up, and print the steps to run
    Redeem {
        seal: PathBuf,
        /// A saved page or an address
        source: String,
        /// Public key of the person whose approval counts
        #[arg(long, value_name = "KEY")]
        trust: String,
        /// Receipts of every use; keeps an approval from being used twice
        #[arg(long, value_name = "FILE", default_value = ".aether/ledger.jsonl")]
        ledger: PathBuf,
        /// Address a saved page came from
        #[arg(long, default_value = "")]
        base_url: String,
        /// Read the page from this tab of a running browser
        #[arg(long, value_name = "WS_URL")]
        cdp: Option<String>,
    },
    /// Compare the page an approved action led to with the approval
    Settle {
        seal: PathBuf,
        /// The confirmation page: a saved page or an address
        source: String,
        /// Read the page from this tab of a running browser
        #[arg(long, value_name = "WS_URL")]
        cdp: Option<String>,
    },
    /// Compare the amounts of an action between two copies of a page, such as signed in and signed out
    Mirror {
        yours: PathBuf,
        others: PathBuf,
        #[arg(long = "fn", value_name = "NAME")]
        function: String,
        #[arg(long = "arg", value_name = "NAME=VALUE", value_parser = seal::argument)]
        args: Vec<(String, String)>,
    },
    /// Check that no receipt of a ledger was changed or removed
    Audit {
        ledger: PathBuf,
        /// Hash of a receipt noted earlier, which must still be there
        #[arg(long, value_name = "HASH")]
        head: Option<String>,
    },
    /// Edit pages in harmful and harmless ways and count which edits an approval survives
    Drill {
        /// A page, a folder with .html files, or a list of addresses with --live
        source: PathBuf,
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// Fetch the addresses in SOURCE twice and count the approvals that still hold; DATE is recorded
        #[arg(long, value_name = "DATE")]
        live: Option<String>,
        /// Seconds between the two visits
        #[arg(long, value_name = "SECONDS", default_value_t = 300, requires = "live")]
        wait: u64,
    },
    /// Compare tokens of raw HTML and of graphs
    Bench {
        /// Folder with .html files, or a list of addresses with --live
        source: PathBuf,
        #[arg(long, default_value_t = 500, value_parser = budget)]
        budget: usize,
        /// Write the result here instead of printing it
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// Read addresses from SOURCE and fetch them; DATE is recorded in the result
        #[arg(long, value_name = "DATE")]
        live: Option<String>,
    },
}

fn budget(s: &str) -> Result<usize, String> {
    let n: usize = s.parse().map_err(|_| "not a number".to_owned())?;
    if n < MIN_BUDGET {
        Err(format!("the smallest budget is {MIN_BUDGET}"))
    } else {
        Ok(n)
    }
}

fn level(s: &str) -> Result<u8, String> {
    match s {
        "auto" => Ok(MAX_LEVEL),
        _ => s
            .parse()
            .ok()
            .filter(|n| *n <= MAX_LEVEL)
            .ok_or_else(|| "use auto, 0, 1, 2 or 3".to_owned()),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("aether: {message}");
            ExitCode::from(2)
        }
    }
}

/// Prints one compact JSON line. A closed pipe, as in `aether … | head`, is not an error.
fn print(v: &Value) {
    let _ = writeln!(std::io::stdout(), "{v}");
}

fn run(command: Command) -> Result<ExitCode, String> {
    match command {
        Command::Fetch {
            url,
            view,
            site_cache,
            cdp,
        } => {
            let limits = fetch::Limits::default();
            let mut fetcher = fetch::Fetcher::new(limits)?;
            let page = match cdp {
                Some(endpoint) => {
                    fetcher.check(&url)?;
                    cdp::read(&endpoint, &url, limits)?
                }
                None => fetcher.get(&url)?,
            };
            show(&page.html, &page.url, &view, site_cache.as_deref())?;
        }
        Command::File {
            path,
            view,
            base_url,
            site_cache,
        } => {
            show(
                &store::read_text(&path)?,
                &base_url,
                &view,
                site_cache.as_deref(),
            )?;
        }
        Command::Expand { graph, id, budget } => {
            let g = load(&graph)?;
            print(
                &expand(&g, &id, budget)
                    .ok_or_else(|| format!("there is no {id} in {}", graph.display()))?,
            );
        }
        Command::Diff { before, after } => {
            print(&json!(aether_core::diff::diff(
                &load(&before)?,
                &load(&after)?
            )));
        }
        Command::Verify { site_cache } => {
            let mut sites = sites(&site_cache, true)?;
            let (reports, good) = verify::verify(&mut sites)?;
            reports.iter().for_each(print);
            if !good {
                save_sites(&site_cache, &sites)?;
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Annotate { source, write, out } => {
            let sources = annotate::sources(&source)?;
            let (pages, note) = annotate::run(&sources);
            if write || out.is_some() {
                annotate::write(&pages, out.as_deref())?;
            } else {
                for p in &pages {
                    let patch = annotate::patch(&p.source.name, &p.source.html, &p.html);
                    let _ = write!(std::io::stdout(), "{patch}");
                }
            }
            eprintln!("{note}");
        }
        Command::Contract {
            source,
            number,
            out,
            history,
        } => {
            let contract = contract::build(&source, &number)?;
            if let Some(path) = history {
                contract::publish_to(&path, contract)?;
                return Ok(ExitCode::SUCCESS);
            }
            let value = serde_json::to_value(&contract).map_err(|e| e.to_string())?;
            match out {
                Some(path) => store::write_json(&path, &value)?,
                None => print(&value),
            }
        }
        Command::DiffContract { old, new, json } => {
            let (report, migrations) = contract::diff(&old, &new)?;
            if json {
                let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
                if MOONSHOT {
                    value["migrations"] = json!(migrations);
                }
                print(&value);
            } else {
                let _ = write!(std::io::stdout(), "{}", contract::text(&report));
                if MOONSHOT {
                    let _ = write!(std::io::stdout(), "{}", contract::advice(&migrations));
                }
            }
            if !report.ok {
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Key { path } => print(&seal::new_key(&path)?),
        Command::Approve {
            source,
            function,
            args,
            key,
            lifetime,
            base_url,
            cdp,
            yes,
            out,
        } => {
            let reader = seal::page(&source, &base_url, cdp.as_deref())?;
            let request = seal::Request {
                function: &function,
                args: args.into_iter().collect(),
                key: &key,
                lifetime,
                yes,
            };
            let made = json!(seal::approve(&reader, request)?);
            match out {
                Some(path) => store::write_json(&path, &made)?,
                None => print(&made),
            }
        }
        Command::Redeem {
            seal: path,
            source,
            trust,
            ledger,
            base_url,
            cdp,
        } => {
            let approval = seal::load(&path)?;
            let reader = seal::page(&source, &base_url, cdp.as_deref())?;
            let (verdict, head) = seal::redeem(&approval, &reader, &trust, &ledger)?;
            eprint!("{}", seal::explain(&verdict));
            let mut value = json!(verdict);
            value["receipt"] = json!(head);
            print(&value);
            if !verdict.ok {
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Settle { seal, source, cdp } => {
            let approval = seal::load(&seal)?;
            let page = seal::page(&source, "", cdp.as_deref())?;
            let result = settle(&approval, &page);
            print(&json!(result));
            // Only a page that agrees counts as success.
            if result.outcome != Outcome::Confirmed {
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Mirror {
            yours,
            others,
            function,
            args,
        } => {
            let args = args.into_iter().collect();
            // One address for both, because saved pages do not know theirs.
            let read = |p: &Path| Ok::<_, String>(Reader::new(&store::read_text(p)?, ""));
            let mine = terms(&read(&yours)?, &function, &args, Values::FromPage)?.terms;
            let result = mirror(&mine, &args, &read(&others)?);
            print(&json!(result));
            if !result.gaps.is_empty() {
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Audit { ledger, head } => print(&seal::audit(&ledger, head.as_deref())?),
        Command::Drill {
            source,
            out,
            live,
            wait,
        } => {
            let result = match live {
                Some(date) => seal::drift(&source, wait, &date)?,
                None => seal::drill(&source)?,
            };
            match out {
                Some(path) => store::write_json(&path, &result)?,
                None => print(&result),
            }
        }
        Command::Bench {
            source,
            budget,
            out,
            live,
        } => {
            let result = match live {
                Some(date) => bench::live(&source, budget, &date)?,
                None => bench::folder(&source, budget)?,
            };
            match out {
                Some(path) => store::write_json(&path, &result)?,
                None => print(&result),
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn show(html: &str, url: &str, view: &View, cache: Option<&Path>) -> Result<(), String> {
    let doc = Doc::parse(html);
    let g = graph(&doc, url);
    if let Some(path) = &view.save {
        store::write_json(path, &serde_json::to_value(&g).map_err(|e| e.to_string())?)?;
    }
    if let Some(path) = cache {
        let mut sites = sites(path, false)?;
        let hit = sites.visit(&doc, &g);
        save_sites(path, &sites)?;
        if let Some(data) = hit {
            print(&data);
            return Ok(());
        }
    }
    print(&render(&g, view.budget, view.level));
    Ok(())
}

fn load(path: &Path) -> Result<IntentGraph, String> {
    let v = store::read_json(path)?;
    if v.get("lod").is_some() {
        return Err(format!(
            "{} is a shortened view; write the complete graph with --save",
            path.display()
        ));
    }
    serde_json::from_value(v).map_err(|e| format!("{} is not an intent graph: {e}", path.display()))
}

fn sites(path: &Path, must_exist: bool) -> Result<Sites, String> {
    if !path.exists() && !must_exist {
        return Ok(Sites::default());
    }
    serde_json::from_value(store::read_json(path)?)
        .map_err(|e| format!("{} is not a site cache: {e}", path.display()))
}

fn save_sites(path: &Path, sites: &Sites) -> Result<(), String> {
    store::write_json(
        path,
        &serde_json::to_value(sites).map_err(|e| e.to_string())?,
    )
}
