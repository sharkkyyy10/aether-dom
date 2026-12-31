# Aether-DOM

[![ci](https://github.com/sharkkyyy10/aether-dom/actions/workflows/ci.yml/badge.svg)](https://github.com/sharkkyyy10/aether-dom/actions/workflows/ci.yml)

**Every website becomes an API.** Aether-DOM compiles a web page into typed, callable functions and facts that fit a token budget. It is a command line tool and a Rust library, and it runs in the browser.

**[Try it in the playground](https://aether-dom.shantpaulchanditala.workers.dev)**

```console
$ aether file fixtures/pages/login.html
{"title":"Sign in | Paperstack","lang":"en","lod":3,
 "fns":[{"fn":"login","effect":"idempotent",
   "params":{"user_email":{"type":"string","required":true,"format":"email","label":"Email address"},
             "user_password":{"type":"string","required":true,"format":"password","label":"Password"},
             "user_remember":{"type":"bool","label":"Keep me signed in"}},
   "do":[{"op":"fill","target":"css:#email","param":"user_email"},
         {"op":"fill","target":"css:#password","param":"user_password"},
         {"op":"check","target":"css:input[name='user[remember]']","param":"user_remember"},
         {"op":"submit","target":"css:#login"}]}],
 "nodes":[{"id":"n2","kind":"links","name":"Other links","items":[{"name":"Forgot your password?","url":"/password/new"}]}]}
```

(Line breaks added; the command prints one line.)

## Install

```sh
cargo install --locked --git https://github.com/sharkkyyy10/aether-dom aether-cli
```

The [releases page](https://github.com/sharkkyyy10/aether-dom/releases) has binaries for Linux (x64, arm64), macOS (arm64) and Windows (x64), with checksums, and the browser extension.

## Read a page

```sh
aether fetch https://books.toscrape.com --budget 500 --save books.json
aether expand books.json n4@5        # what a marker in the view stands for
aether diff before.json after.json   # what an action changed
```

- **Functions, not summaries.** Forms, searches, buttons and pagers become functions with typed parameters, a side effect (`read`, `idempotent`, `mutating` or `payment`) and exact steps. Every selector matches one element. No language model is involved, and the same page always gives the same result.
- **The budget is a hard limit.** What does not fit is replaced by `{"more": 15, "expand": "n4@5"}`. Following every marker recovers the whole graph.
- **Templates.** With `--site-cache FILE`, later pages with the same structure send only their data. The second product page of the sample shop takes 127 tokens; its complete graph takes 506 and its HTML 790. `aether verify` fetches known pages again and fails when their functions no longer fit.
- **Pages built by scripts** are read from a browser that is already running: see [docs/browser-pages.md](docs/browser-pages.md).

`aether fetch` obeys `robots.txt` on every redirect, names itself, accepts only `http` and `https`, and stops after 10 seconds or 5 MB.

## Approve an action, not an agent

"May I place this order?" is only a safe question if the answer covers this order and nothing else. A **seal** is a signed approval of what the page says will happen. It is checked again right before the agent acts:

```console
$ aether approve order.html --fn place_order --key me.key --base-url https://shop.example/checkout --out seal.json
  Action   Place order (place_order), spends money
  Goes to  https://shop.example/orders
  About    Harbour lamp
  Party    Sold by: Northkiln Ltd
  Amount   Total: £142.00
  Sends    payee = NK-2291, hidden on the page
  ...
Approve this once? Type yes: yes

$ aether redeem seal.json order-now.html --trust PUBLIC_KEY --base-url https://shop.example/checkout
Stopped: this is not what was approved.
 ! Total: £142.00 became £192.00
```

- **It follows the meaning, not the markup.** A new price, payee, destination, hidden field, pre-ticked extra or renewal clause stops the call. A redesign, an advert or a new form token does not, and `redeem` prints steps for the new page.
- **The site does not have to cooperate.** No merchant signature, plugin or gateway.
- **Once means once.** A ledger with chained receipts lets one process use an approval, one time.
- **No gap between check and click.** In a browser, [`aether-guard.js`](site/public/aether-guard.js) checks and sends in a single step.

| Check before acting | Harmful edits stopped | Harmless edits stopped |
|---|---:|---:|
| **Seal** | 232 of 232 | 0 of 238 |
| Anything on the page changed | 232 of 232 | 238 of 238 |
| An amount changed | 58 of 232 | 0 of 238 |
| Function or destination changed | 54 of 232 | 0 of 238 |

These are 27 kinds of edits to the sample pages. The edits and the rules have the same author, so read the table as a regression test. Two harder checks:

- **Live pages.** Of 23 public pages, 10 had different HTML ten minutes later. On those, 17 of 19 sealed functions were still covered. The other two stopped because hidden fields had new values, which a seal cannot tell from tampering. Most of these functions are searches and logins, not checkouts.
- **A race.** A page built to swap the payee between check and click got the wrong payee sent 299 times in 300 with the same seal checked as a separate step, and 0 times in 300 with the guard.

Sources: [seal-drill.json](results/seal-drill.json), [seal-live.json](results/seal-live.json), [seal-race.json](results/seal-race.json).

[docs/seals.md](docs/seals.md) explains what is sealed, how to integrate it, and what it cannot do. The most important limits: a seal covers what the page shows and sends, not what the server does afterwards, and the key must be out of the agent's reach.

## Approve on your phone

The browser extension holds every payment, whoever pressed the button, until your phone has signed what the page says.
The site does not have to cooperate, and the phone needs no app.

| Check | Question |
|---|---|
| **Mirror** | Do visitors without your account get the same price? |
| **Memory** | Is this the recipient from last time? |
| **Guard** | Is the page still what you approved when the button is pressed? |
| **Settlement** | Does the confirmation page say what you approved? |

Browser and phone talk through an encrypted relay that cannot read the messages. [docs/phone.md](docs/phone.md) has the
set-up in five steps, the protocol and the limits, or [try it with your own phone](https://aether-dom.shantpaulchanditala.workers.dev/#seal)
without installing anything. `aether settle` and `aether mirror` do the last and the first check on the command line.

## Check the contract of your own site

```sh
aether annotate dist > tools.patch                          # WebMCP attributes for your forms, as a patch
aether contract dist --contract-version 1.0.0 --out agent-contract.json
aether diff-contract old.json agent-contract.json           # exit code 1 when the version step is too small
```

A contract lists every tool with its input schema, its side effect and its pages. `diff-contract` applies semantic versioning to it: a removed tool, a new required parameter, a narrower type or a riskier side effect is breaking; a new tool or an optional parameter is minor. [examples/agent-contract.yml](examples/agent-contract.yml) runs the check on pull requests.

Tool names come from your pages. Set `toolname` on a form yourself, or commit the patch, and the name stays fixed. Buttons outside a form are part of the contract, but WebMCP has no attributes for them. Menus and pagers are left out.

### Migrations

```sh
aether contract dist --contract-version 2.0.0 --history dist/.well-known/agent-contract.json
```

This publishes the contract with its last ten versions. A breaking version says what became of the old names:

```json
{"rename": {"search_v1": "search"}, "param_map": {"search": {"q": "query"}}, "removed": ["legacy_cart"], "since": "2.0.0"}
```

[`aether-shim.js`](site/public/aether-shim.js) reads that file and registers old tool names as aliases, so agents keep working for a few versions:

```html
<script src="/aether-shim.js" data-versions="3"></script>
```

Load it before the scripts that register tools. It does nothing in browsers without WebMCP. A tool that keeps its name but renames a parameter gets no alias, because two tools cannot share a name. Building with `MOONSHOT=0` hides migrations from the site and from the command line help and reports.

## Numbers

Tokens are estimated as bytes divided by four. The budget is 500 tokens.

| Pages | Median HTML | Median view | Median ratio | Median ratio, complete graph |
|---|---:|---:|---:|---:|
| 22 live pages, 2026-12-29 | 21,253 | 453 | 47.6× | 4.5× |
| 30 sample pages in this repository | 468 | 389 | 1.2× | 1.1× |

Sources: [results/live.json](results/live.json) and [site/public/samples/bench.json](site/public/samples/bench.json). The list of 24 live addresses was fixed before the first run. Two of them could not be fetched, and the result file says why.

The large ratio belongs to the budget: a 500-token view of a long page is a start, and the rest stays behind markers. The sample pages are small and have almost no scripts or styling, so there is little to save.

```sh
aether bench fixtures/pages --out site/public/samples/bench.json
aether bench results/live-pages.txt --live "$(date +%F)" --out results/live.json
```

## Limits

- Detection follows rules. On the 30 sample pages it finds every labelled region and all 46 labelled side effects, but the rules were written with those pages at hand. On live pages, expect missed and misnamed regions.
- Side effects are inferred from labels and form methods. When nothing is known the answer is `mutating`. Ask a person before anything that costs money, and [seal](docs/seals.md) the answer.
- Scripts never run without `--cdp`. Shadow roots and frames are not read.
- WebMCP is a draft. How a browser turns a form into a schema is not specified yet, and the API object has moved twice. The annotations follow the [declarative API explainer](https://github.com/webmachinelearning/webmcp/blob/main/declarative-api-explainer.md) as of December 2026.
- The optional Zig scanner is a second implementation to test against. It is not faster than the Rust one.

## Prior art

Close prior art exists. Aether-DOM builds on it, and what is new is the combination rather than any single technique.

- Websites turned into APIs for agents: [Rindler](https://www.ycombinator.com/companies/rindler), [Parse](https://www.ycombinator.com/companies/parse-bot), [Notte's Anything API](https://docs.notte.cc/product/anything-api), [site2cli](https://pypi.org/project/site2cli/) and [Vectorly](https://github.com/vectorlyapp/web-hacker).
- Sites that declare their own tools: the [WebMCP proposal](https://github.com/webmachinelearning/webmcp), [Chrome's WebMCP tools and evals](https://github.com/GoogleChromeLabs/webmcp-tools), and [Cloudflare's WebMCP switch](https://blog.cloudflare.com/webmcp/).
- Checking that nothing moved between approval and action: [Atomicity for Agents](https://arxiv.org/abs/2603.00476) stops when the structure, the text or a watched attribute of the page changes, and leaves a short gap before the click, [Execution-Bound Authorization](https://arxiv.org/abs/2612.00103) binds an approval to one exact call at a gateway, [a study of purchase agents](https://arxiv.org/abs/2612.05226) shows models forwarding changed orders, and [AP2](https://ap2-protocol.org/overview/) signs carts together with the merchant. Seals compare the meaning of a page that knows nothing about them.
- Approvals on a second device: [Agent2FA](https://github.com/stone16/agent2fa) asks on a phone before an agent presses pay, delete or send, and [Agent Guard](https://chromewebstore.google.com/detail/agent-guard/fkabpbgnhomcmenmgbjhgpjkepngjdki) adds a PIN and spending caps. Here the phone signs the terms, and that signature decides at the click.
- Comparing prices between visitors: [$heriff](https://arxiv.org/pdf/1307.4531.pdf) did it with many volunteers in 2013. The mirror asks one question for one purchase.
- Versioned tool contracts: [Gravitee's guidance on semantic versioning](https://gravitee.io/corpus/gen-1753/software-repository/semantic-versioning.html), and the rename guides that vendors write by hand.

## Develop

```sh
bash scripts/setup.sh   # once
bash scripts/check.sh   # the whole gate: Rust, WebAssembly, site, browser tests, deploy dry run
```

| Folder | Holds |
|---|---|
| `crates/aether-core` | The engine. No network access, compiles to WebAssembly |
| `crates/aether-cli` | The `aether` command |
| `crates/aether-wasm` | Browser bindings |
| `zig` | The optional scanner behind the `zig-accel` feature |
| `fixtures` | 30 sample pages with labels and expected output, contract pairs, a checkout to seal, a recorded browser session |
| `site`, `worker` | The website with the approval page, and the worker that serves it |
| `site/extension` | The browser extension |
| `relay` | The worker between browser and phone |

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [build plan](docs/BUILD_PLAN.md). Licensed under [MIT](LICENSE).
