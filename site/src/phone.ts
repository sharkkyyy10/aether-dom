// The approval page for a phone. It shows what an action in the paired browser would do and signs it.
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "./phone.css";
import { type Channel, code, isSecret, open, type Push, type ToBrowser, type ToPhone } from "./channel.ts";
import { newSigner, readAsk, type Signer, sign, subscribe } from "./keys.ts";
import { type Habit, habitKey, headline, learn, plain, rows, type Shape, since, site } from "./slip.ts";
import { get, put } from "./store.ts";

interface Line {
  secret: string;
  demo: boolean;
  channel: Channel<ToBrowser>;
  online: boolean;
}

interface Past {
  id: string;
  site: string;
  what: string;
  at: number;
  state: "approved" | "declined" | Shape["Settlement"]["outcome"];
  notes: string[];
}

interface Ask {
  line: Line;
  text: string;
  seal: Shape["Seal"];
  mirror?: Shape["Mirror"] | undefined;
  from: string;
}

/** How long a new slip is on screen before it can be approved, so that a tap meant for the last one is lost. */
const SETTLE_MS = 800;
const PAST = 50;

const view = document.querySelector("#view") as HTMLElement;
const lines: Line[] = [];
const asks: Ask[] = [];
let signer: Signer;
let habits: Record<string, Habit> = {};
let past: Past[] = [];
let push: Push | undefined;
let pairing: Line | undefined;
let notice = "";

type Child = Node | string | undefined | false;
function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", ...children: Child[]) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.append(...children.filter((c) => c !== undefined && c !== false));
  return node;
}

function button(text: string, className: string, press: () => unknown) {
  const b = el("button", className, text);
  b.type = "button";
  b.addEventListener("click", () => {
    b.disabled = true;
    Promise.resolve(press()).catch((e: unknown) => {
      notice = e instanceof Error ? e.message : String(e);
      render();
    });
  });
  return b;
}

function render() {
  const [ask] = asks;
  const up = lines.filter((l) => l.online).length;
  const status = document.querySelector("#line") as HTMLElement;
  status.textContent = lines.length === 0 ? "" : up > 0 ? "Connected" : "Connecting…";
  status.dataset.up = String(up > 0);
  if (ask) slip(ask);
  else if (pairing) void pair(pairing);
  else home();
}

function slip(ask: Ask) {
  // The same slip stays as it is, or it would jump while somebody reads it.
  if (view.dataset.ask === ask.seal.id) return;
  view.dataset.ask = ask.seal.id;
  const { terms } = ask.seal;
  const news = since(habits[habitKey(terms)], terms);
  const warnings: Node[] = [];
  for (const g of ask.mirror?.gaps ?? [])
    warnings.push(
      el(
        "p",
        "warn",
        `Without your account the page says ${plain(g.others)} for "${plain(g.what)}". You are shown ${plain(g.yours)}.`,
      ),
    );
  for (const c of news.changes)
    warnings.push(
      el(
        "p",
        "warn",
        c.was === undefined
          ? `New since your last approval here: ${plain(c.what)} is ${plain(c.now)}.`
          : `Different from your last approval here: ${plain(c.what)} was ${plain(c.was)} and is now ${plain(c.now)}.`,
      ),
    );
  const target = terms.to && new URL(terms.to).origin !== new URL(terms.page).origin;
  if (target) warnings.push(el("p", "warn", `This goes to another site: ${plain(new URL(terms.to).host)}.`));
  const checks = [
    news.first
      ? "Your first approval at this site."
      : news.changes.length === 0 && "Same recipient as last time.",
    ask.mirror?.comparable &&
      ask.mirror.gaps.length === 0 &&
      "Visitors without an account get the same amounts.",
  ];
  const list = el("dl");
  for (const [k, v] of rows(terms)) list.append(el("div", "", el("dt", "", k), el("dd", "", v)));
  const end = el(
    "p",
    "soft",
    "That is everything the page says and sends. The approval works once, for ten minutes.",
  );
  const approve = button("Approve", "yes", () => answer(ask, true));
  approve.disabled = true;
  const hint = el("p", "soft", "Read to the end to approve.");
  const money = headline(terms);
  view.replaceChildren(
    el("p", "soft", `${plain(ask.from)} wants to press`),
    el("h1", "", plain(terms.button) || "this button"),
    el("p", "where", plain(site(terms.page))),
    money ? el("p", "money", money) : "",
    ...warnings,
    ...checks.filter((c) => typeof c === "string").map((c) => el("p", "fine", c)),
    list,
    end,
    el(
      "div",
      "actions",
      hint,
      el(
        "div",
        "",
        button("Decline", "no", () => answer(ask, false)),
        approve,
      ),
    ),
  );
  scrollTo(0, 0);
  const shown = Date.now();
  const watch = new IntersectionObserver(
    (seen) => {
      if (!seen.some((s) => s.isIntersecting)) return;
      watch.disconnect();
      setTimeout(
        () => {
          approve.disabled = false;
          hint.remove();
        },
        Math.max(0, SETTLE_MS - (Date.now() - shown)),
      );
    },
    // The bar with the buttons covers the lower edge.
    { rootMargin: "0px 0px -96px 0px" },
  );
  watch.observe(end);
}

async function answer(ask: Ask, yes: boolean) {
  const { terms, id } = ask.seal;
  if (yes) readAsk(ask.text, signer.key);
  const sig = yes ? await sign(signer, ask.text) : undefined;
  remember({
    id,
    site: site(terms.page),
    what: headline(terms) ?? terms.button,
    at: Date.now(),
    state: yes ? "approved" : "declined",
    notes: [],
  });
  if (yes) {
    const key = habitKey(terms);
    habits[key] = learn(habits[key], terms);
    await put("habits", habits);
  }
  await ask.line.channel.send({ t: "answer", id, sig });
  drop(id);
}

function remember(p: Past) {
  past = [p, ...past.filter((o) => o.id !== p.id)].slice(0, PAST);
  void put("past", past);
}

function drop(id: string) {
  const i = asks.findIndex((a) => a.seal.id === id);
  if (i >= 0) asks.splice(i, 1);
  delete view.dataset.ask;
  render();
}

async function pair(line: Line) {
  const digits = await code(line.secret, signer.key);
  if (pairing !== line) return;
  view.replaceChildren(
    el("h1", "", "Compare the code"),
    el("p", "", "Your browser shows a code too. If it is the same, confirm it there."),
    el("p", "code", digits),
    el("p", "soft", "If the codes differ, somebody else read the QR code. Close this page."),
  );
}

const WORDS: Record<Past["state"], string> = {
  approved: "Approved. No confirmation page seen yet.",
  declined: "Declined",
  confirmed: "Confirmed: the site states the amount you approved",
  different: "The confirmation does not match your approval",
  failed: "The site says it did not go through",
  unknown: "Sent. The next page does not state an amount.",
};

function home() {
  delete view.dataset.ask;
  const own = lines.filter((l) => !l.demo);
  const [latest, ...older] = past;
  const entry = (p: Past) =>
    el(
      "li",
      "past",
      el("strong", "", `${plain(p.what)} at ${plain(p.site)}`),
      el(
        "span",
        p.state === "different" ? "warn" : p.state === "confirmed" ? "fine" : "soft",
        WORDS[p.state],
      ),
      ...(p.state === "different" ? p.notes.map((n) => el("span", "warn", plain(n))) : []),
      el("time", "soft", new Date(p.at).toLocaleString()),
    );
  const parts: Child[] = [notice && el("p", "warn", notice)];
  if (lines.length === 0) {
    parts.push(el("h1", "", "Approve with this phone"), ...start());
  } else {
    parts.push(
      el("h1", "", "Nothing to approve"),
      el("p", "", "Leave this page open. A request appears here before your browser pays."),
    );
    if (own.length > 0 && !push && "PushManager" in window && "Notification" in window)
      parts.push(button("Wake this phone when something waits", "yes", wake));
    if (own.length > 0 && push) parts.push(el("p", "fine", "This phone wakes up when something waits."));
  }
  if (latest) parts.push(el("ul", "", entry(latest), ...older.map(entry)));
  view.replaceChildren(...parts.filter((p): p is Node => p instanceof Node));
}

function start(): Node[] {
  const input = el("input");
  input.id = "link";
  input.autocomplete = "off";
  const label = el("label", "", "Or paste the pairing link");
  label.htmlFor = "link";
  const form = el("form", "", label, input, el("button", "yes", "Pair"));
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (follow(input.value.trim())) return;
    notice = "This is not a pairing link. Copy the whole link that your browser shows.";
    render();
  });
  const link = el("a", "", "Aether-DOM extension");
  link.href = "https://github.com/sharkkyyy10/aether-dom/releases/latest";
  const steps = el(
    "ol",
    "",
    el("li", "", "Install the ", link, " in the browser on your computer."),
    el("li", "", "Open it and choose Pair a phone."),
    el("li", "", "Scan the QR code with this phone's camera."),
  );
  const apple = /iPhone|iPad/.test(navigator.userAgent) && !matchMedia("(display-mode: standalone)").matches;
  return [
    steps,
    form,
    ...(apple
      ? [
          el(
            "p",
            "soft",
            "On an iPhone, add this page to your home screen first and pair from there. Otherwise it cannot wake you.",
          ),
        ]
      : []),
  ];
}

async function wake() {
  if ((await Notification.requestPermission()) !== "granted")
    throw new Error("Notifications are blocked for this page. Leave it open instead.");
  await navigator.serviceWorker.register("/phone-sw.js", { scope: "/phone" });
  push = await subscribe(await navigator.serviceWorker.ready);
  await put("push", push);
  for (const l of lines) if (!l.demo) await l.channel.send({ t: "push", push });
  notice = "";
  render();
}

function connect(line: Omit<Line, "channel" | "online">): Line {
  const got = async (m: ToPhone) => {
    if (m.t === "ask") {
      if (pairing === full) {
        pairing = undefined;
        await save();
      }
      if (past.some((p) => p.id === m.id) || asks.some((a) => a.seal.id === m.id)) return;
      try {
        const seal = readAsk(m.text, signer.key);
        asks.push({ line: full, text: m.text, seal, mirror: m.mirror, from: m.from });
        navigator.vibrate?.(200);
      } catch (e) {
        console.warn(e);
      }
    } else if (m.t === "cancel") {
      return drop(m.id);
    } else if (m.t === "result") {
      const known = past.find((p) => p.id === m.id);
      if (known) remember({ ...known, state: m.outcome as Past["state"], notes: m.notes });
    } else if (m.t === "gone") {
      lines.splice(lines.indexOf(full), 1);
      full.channel.close();
      notice = plain(m.why);
      await save();
    } else if (m.t === "off") {
      notice = "Approvals were turned off in your browser. If that was not you, stop what is running there.";
    } else if (m.t === "paired") {
      notice = "";
      if (pairing === full) {
        pairing = undefined;
        await save();
      }
    }
    render();
  };
  const full: Line = {
    ...line,
    online: false,
    channel: open<ToBrowser, ToPhone>(
      line.secret,
      "phone",
      (m) => void got(m),
      (up) => {
        full.online = up;
        if (!pairing || pairing === full) render();
      },
    ),
  };
  lines.push(full);
  return full;
}

const save = () =>
  put(
    "lines",
    lines.filter((l) => !l.demo && l !== pairing).map((l) => l.secret),
  );

/** Follows a pairing link. A demo is forgotten when the page closes. */
function follow(link: string): boolean {
  const [, demo, secret = ""] = /#(demo-)?([0-9a-f]+)$/.exec(link) ?? [];
  if (!isSecret(secret)) return false;
  if (lines.some((l) => l.secret === secret)) return true;
  pairing = connect({ secret, demo: Boolean(demo) });
  const name = /iPhone|iPad|Android/.exec(navigator.userAgent)?.[0] ?? "Phone";
  void pairing.channel.send({ t: "hello", key: signer.key, name, push: demo ? undefined : push });
  render();
  return true;
}

async function begin() {
  const { hash } = location;
  // The secret must not stay in the address bar or the history.
  if (hash) history.replaceState(null, "", location.pathname);
  signer = (await get<Signer>("signer")) ?? (await newSigner());
  await put("signer", signer);
  habits = (await get("habits")) ?? {};
  past = (await get("past")) ?? [];
  push = await get("push");
  for (const secret of (await get<string[]>("lines")) ?? []) connect({ secret, demo: false });
  if (hash) follow(hash);
  void navigator.storage?.persist?.();
  render();
  document.documentElement.dataset.ready = "true";
}

// A phone cuts connections while its screen is off, often without telling the page.
let hidden = 0;
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") hidden = Date.now();
  else if (Date.now() - hidden > 3000 && !pairing) {
    for (const old of lines.splice(0)) {
      old.channel.close();
      const next = connect({ secret: old.secret, demo: old.demo });
      for (const a of asks) if (a.line === old) a.line = next;
    }
  }
});
addEventListener("hashchange", () => {
  const { hash } = location;
  if (!hash) return;
  history.replaceState(null, "", location.pathname);
  follow(hash);
});

begin().catch((e: unknown) => {
  console.error(e);
  view.replaceChildren(
    el("h1", "", "This browser cannot approve"),
    el("p", "", "It needs a recent version of Chrome, Safari or Firefox, outside a private window."),
  );
});
