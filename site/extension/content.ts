// Holds payments until the phone has approved them. See docs/phone.md.
import { covers, mainButton, press, snapshot, submit } from "../public/aether-guard.js";
import * as engine from "../public/wasm/aether.js";
import { random } from "../src/channel.ts";
import type { Shape } from "../src/slip.ts";
import type { Answer, Ask, Pending, Request, Settings } from "./messages.ts";
import { say } from "./notice.ts";

interface Outcome {
  ok: boolean;
  sent?: boolean | string;
  refused?: string;
  terms?: string;
  changes: { weight: string; what: string; was?: string; now?: string }[];
}

/** Words that make a control worth a closer look. The engine decides; this only has to miss nothing. */
const MAYBE =
  /pay|buy|order|purchase|check ?out|subscri|donat|transfer|send|book|reserv|confirm|bid|renew|upgrade|top.?up|deposit|withdraw|trial|complete|finish|submit|place|done|accept|agree|authori|approve|\bok\b|\byes\b|terminer|finaliser|envoyer|achet|command|abonn|valider|r[ée]gler|don\b|virement|bestell|kauf|zahl|buch|compr|pagar|pedido|acquist|ordina|paga|koop|bestel|[£$€¥₹]\s?\d|\d\s?[£$€¥₹]/i;
/** Words that can hardly mean anything else. A control with them stays shut when the engine cannot read it. */
const SURELY =
  /^\W*((place|submit|complete|confirm) (your |my |the )?(order|purchase|payment|booking)|(buy|pay|order|subscribe|donate|checkout) ?(now|with\b.*|[£$€¥₹].*|.*\d[.,]\d\d.*)|pay|donate|payer|payer maintenant|commander|passer (la )?commande|acheter|jetzt kaufen|zahlungspflichtig bestellen|(comprar|pagar) ahora|pagar|acquista ora|paga ora)\W*$/i;
const CARD = 'input[autocomplete^="cc-"], input[name*="card" i], input[name*="cvc" i], input[name*="iban" i]';
const LIFETIME = 600;

const tell = <T>(m: Request): Promise<T> => chrome.runtime.sendMessage(m);

let settings: Settings | undefined;
const loaded = chrome.storage.local.get("settings").then((s) => {
  settings = (s.settings as Settings | undefined) ?? { mode: "off", paired: false };
});
chrome.storage.onChanged.addListener((c, area) => {
  if (area === "local" && c.settings) settings = c.settings.newValue as Settings;
});
const active = () => !settings || (settings.paired && settings.mode !== "off");

let started: Promise<void> | undefined;
/** The engine is large, so only pages that need it get it. */
const ready = () => {
  started ??= tell<string>({ t: "engine" }).then((b64) => {
    engine.initSync({ module: Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)) });
  });
  return started;
};

interface Found {
  fn: string;
  args: object;
  effect: string;
  spends: boolean;
}

type Way =
  | { by: "click"; el: HTMLElement }
  | { by: "submit"; el: HTMLFormElement; button: HTMLElement | null }
  /** A script called form.submit(). */
  | { by: "script"; el: HTMLFormElement };

/** True while an event comes from this script and has to pass. */
let passing = false;
let busy = false;
/** Judges a form that a script sends while an approved button is being pressed. */
let judge: ((form: HTMLFormElement) => boolean) | undefined;

function letThrough(way: Way) {
  passing = true;
  try {
    if (way.by === "click") way.el.click();
    else if (way.by === "submit") way.el.requestSubmit(way.button);
    else HTMLFormElement.prototype.submit.call(way.el);
  } finally {
    passing = false;
  }
}

function label(el: HTMLElement): string {
  if (el instanceof HTMLInputElement) return el.value || el.alt || el.title;
  // biome-ignore lint/performance/useDomNodeTextContent: a label is what a visitor sees, not hidden text beside it.
  return el.innerText || el.getAttribute("aria-label") || el.title;
}

const secret = (url: URL) => [...url.searchParams.values()].some((v) => v.length > 20 && !v.includes(" "));

/** The same page as a visitor without cookies gets it. */
async function look(html: string, fn: string, args: string): Promise<Shape["Mirror"] | undefined> {
  const url = new URL(location.href);
  // An address with a token in it may work only once, and it says who asks.
  if (window !== top || secret(url)) return undefined;
  const others = await tell<string | null>({ t: "mirror", url: url.href });
  return others ? JSON.parse(engine.mirror_page(html, others, url.href, fn, args)) : undefined;
}

function ask(question: Ask, onCancel: (cancel: () => void) => void): Promise<Answer> {
  return new Promise((resolve) => {
    const port = chrome.runtime.connect({ name: "ask" });
    const end = (a: Answer) => {
      port.disconnect();
      resolve(a);
    };
    port.onMessage.addListener(end);
    port.onDisconnect.addListener(() => resolve({ refused: "the extension was restarted" }));
    onCancel(() => end({ refused: "you took the request back" }));
    port.postMessage(question);
  });
}

async function hold(way: Way) {
  if (busy) return;
  busy = true;
  try {
    await loaded;
    if (!active()) return letThrough(way);
    await decide(way);
  } catch (e) {
    // Whatever went wrong, nothing was sent.
    const why = e instanceof Error ? e.message : String(e);
    say("stop", "Not sent", [chrome.runtime?.id ? why : "The extension was updated. Reload this page."]);
  } finally {
    busy = false;
  }
}

async function decide(way: Way) {
  const button = way.by === "click" ? way.el : way.by === "submit" ? way.button : null;
  const words = button ? label(button).trim() : "";
  await ready();
  const url = location.href;
  const found = engine.locate(snapshot(document, way.el), url, "[data-aether-mark]");
  if (!found) {
    if (!SURELY.test(words)) return letThrough(way);
    return say("stop", "Not sent", [
      `This page draws "${words}" in a way that cannot be read, so nobody could tell you what it does.`,
      "To go on without a check, turn approvals off in the extension.",
    ]);
  }
  const { fn, args, effect, spends } = JSON.parse(found) as Found;
  const asks = spends || (settings?.mode === "changes" && effect === "mutating");
  if (!asks) return letThrough(way);

  const form = way.el instanceof HTMLFormElement ? way.el : (way.el as HTMLButtonElement).form;
  if (form && button && (button as HTMLButtonElement).type === "submit" && button !== mainButton(form)) {
    if (!SURELY.test(words)) return letThrough(way);
    return say("stop", "Not sent", [
      `"${words}" is not the main button of its form. Only that one can be approved.`,
    ]);
  }

  say("wait", "Reading the page", []);
  const key = await tell<string>({ t: "key" });
  const given = JSON.stringify(args);
  const html = snapshot();
  const mirror = await look(html, fn, given).catch(() => undefined);
  const id = random(16);
  const at = Math.floor(Date.now() / 1000);
  const text = engine.prepare_seal(html, url, fn, given, true, key, id, at, at + LIFETIME);
  const answer = await ask({ id, text, mirror }, (cancel) =>
    say("wait", "Approve on your phone", [`"${words || fn}" waits for you.`], cancel),
  );
  if ("refused" in answer) return say("stop", "Not sent", [`${answer.refused}.`]);
  finish(way, answer.seal, key);
}

/** From here to the end nothing else can run on the page. */
function finish(way: Way, text: string, key: string) {
  const seal = JSON.parse(text) as Shape["Seal"];
  const once = () => true;
  let outcome: Outcome;
  let scripted: Outcome | undefined;
  judge = (form) => {
    const verdict = covers(engine, seal, key, form) as Outcome;
    scripted = { ...verdict, sent: verdict.ok };
    return verdict.ok;
  };
  passing = true;
  try {
    if (way.by === "click") outcome = press(engine, seal, key, way.el, once);
    else if (way.by === "submit") outcome = submit(engine, seal, key, once);
    else {
      outcome = covers(engine, seal, key, way.el) as Outcome;
      if (outcome.ok) HTMLFormElement.prototype.submit.call(way.el);
      outcome.sent = outcome.ok;
    }
  } finally {
    passing = false;
    judge = undefined;
  }
  if (scripted) outcome = scripted;
  const why = outcome.refused
    ? [`${outcome.refused}.`]
    : outcome.changes
        .filter((c) => c.weight === "break")
        .map((c) => `${c.what}: ${c.was ? `was ${c.was}, ` : ""}${c.now ? `now ${c.now}` : "is gone"}`);
  void tell({
    t: "outcome",
    id: seal.id,
    terms: outcome.terms,
    outcome: outcome.ok ? "used" : outcome.refused ? `refused: ${outcome.refused}` : "stopped",
    notes: why,
  });
  if (!outcome.ok) return say("stop", "Not sent: the page changed after you approved", why);
  say("good", "Approved and sent", []);
  if (outcome.sent === "by the page") void settle({ id: seal.id, seal: text });
}

/** Compares the page after the action with the approval, until the page says something or time is up. */
async function settle({ id, seal }: Pending) {
  await ready();
  let last: Shape["Settlement"] = { outcome: "unknown", notes: [] };
  for (const pause of [300, 700, 1500, 2500, 5000]) {
    await new Promise((r) => setTimeout(r, pause));
    last = JSON.parse(engine.settle_seal(seal, snapshot(), location.href));
    // A page often shows its result in steps, so a contradiction has to last.
    if (last.outcome === "confirmed") break;
  }
  await tell({ t: "settled", id, settlement: last });
  if (last.outcome === "confirmed") say("good", "Confirmed", ["The site states the amount you approved."]);
  if (last.outcome === "different") say("stop", "This is not what you approved", last.notes);
  if (last.outcome === "failed") say("stop", "It did not go through", last.notes);
}

const suspicious = (form: HTMLFormElement, button: HTMLElement | null) =>
  (settings?.mode === "changes" && form.method !== "get") ||
  MAYBE.test(button ? label(button) : "") ||
  form.querySelector(CARD) !== null ||
  MAYBE.test([...form.elements].map((e) => (e instanceof HTMLButtonElement ? label(e) : "")).join(" "));

const stopEvent = (e: Event) => {
  e.preventDefault();
  e.stopImmediatePropagation();
};

addEventListener(
  "click",
  (e) => {
    if (passing || !active()) return;
    const [first] = e.composedPath();
    if (!(first instanceof Element)) return;
    const path =
      'button, input[type="submit"], input[type="button"], input[type="image"], a[href], [role="button"]';
    const el = first.closest<HTMLElement>(path);
    if (!el || (el as HTMLButtonElement).type === "reset") return;
    const form = (el as HTMLButtonElement).form;
    const sends = form && ["submit", "image"].includes((el as HTMLButtonElement).type);
    if (!(MAYBE.test(label(el)) || (sends && suspicious(form, el)) || settings?.mode === "changes")) return;
    // A link to another page is a visit. The button that pays comes after it.
    const here = (s: string) => s.split("#")[0];
    if (el instanceof HTMLAnchorElement && /^https?:/.test(el.href) && here(el.href) !== here(location.href))
      return;
    stopEvent(e);
    void hold({ by: "click", el });
  },
  true,
);

addEventListener(
  "submit",
  (e) => {
    if (passing || !active() || !(e.target instanceof HTMLFormElement)) return;
    if (!suspicious(e.target, e.submitter)) return;
    stopEvent(e);
    void hold({ by: "submit", el: e.target, button: e.submitter });
  },
  true,
);

addEventListener(
  "aether:submit",
  (e) => {
    if (!(e.target instanceof HTMLFormElement)) return;
    if (judge) {
      if (!judge(e.target)) stopEvent(e);
      return;
    }
    if (passing || !active() || !suspicious(e.target, null)) return;
    stopEvent(e);
    void hold({ by: "script", el: e.target });
  },
  true,
);

async function arrive() {
  await loaded;
  if (!active()) return;
  const pending = await tell<Pending | null>({ t: "pending" });
  if (pending) await settle(pending);
}
if (document.readyState === "loading")
  addEventListener("DOMContentLoaded", () => void arrive(), { once: true });
else void arrive();
