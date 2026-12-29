// Talks to the phone, keeps the receipts, and fetches pages the way a stranger sees them.
import { type Channel, hash, hex, open, type Push, type ToBrowser, type ToPhone } from "../src/channel.ts";
import { complete, knock, verify } from "../src/keys.ts";
import { get, put } from "../src/store.ts";
import type { Answer, Ask, Pending, Request, Settings } from "./messages.ts";
import { PAGE, type Phone, type Receipt } from "./phone.ts";

const MOST_HTML = 5_000_000;
/** How long after sending a page still counts as the result of the action. */
const RESULT_MS = 120_000;

let line: Channel<ToPhone> | undefined;
let sleep: ReturnType<typeof setTimeout> | undefined;
let waiting: { id: string; text: string; phone: Phone; tab: string; done(a: Answer): void } | undefined;

function talk(phone: Phone) {
  line ??= open<ToPhone, ToBrowser>(phone.secret, "browser", (m) => void heard(m));
  rest();
  return line;
}

/** Hangs up after a while without a question. */
function rest() {
  clearTimeout(sleep);
  sleep = setTimeout(() => {
    if (waiting) return rest();
    line?.close();
    line = undefined;
  }, RESULT_MS);
}

async function heard(m: ToBrowser) {
  if (m.t === "push") {
    const phone = await get<Phone>("phone");
    if (phone) await put("phone", { ...phone, push: m.push });
  }
  if (m.t !== "answer" || m.id !== waiting?.id) return;
  const { id, text, phone, tab, done } = waiting;
  waiting = undefined;
  if (!m.sig) {
    await record(id, text, "declined", []);
    return done({ refused: "you declined on your phone" });
  }
  if (!(await verify(text, phone.key, m.sig)))
    return done({ refused: "the answer was not signed by your phone" });
  const seal = complete(text, m.sig);
  // Written down before the approval is handed out: the page may be gone a moment later.
  await chrome.storage.session.set({ [tab]: { id, seal, until: Date.now() + RESULT_MS } });
  done({ seal });
}

const wake = (push: Push | undefined) =>
  push ? knock(push, PAGE).catch((e: unknown) => console.warn("the phone could not be woken", e)) : undefined;

chrome.runtime.onConnect.addListener((port) => {
  if (port.name !== "ask") return;
  const tab = `${port.sender?.tab?.id} ${port.sender?.frameId}`;
  let id: string | undefined;
  port.onMessage.addListener(async (q: Ask) => {
    const say = (a: Answer) => port.postMessage(a);
    const phone = await get<Phone>("phone");
    if (!phone) return say({ refused: "no phone is paired" });
    if (waiting) return say({ refused: "another request is waiting for your phone" });
    id = q.id;
    waiting = { id: q.id, text: q.text, phone, tab, done: say };
    await talk(phone).send({ t: "ask", id: q.id, text: q.text, mirror: q.mirror, from: phone.self });
    void wake(phone.push);
    setTimeout(
      () => {
        if (waiting?.id !== q.id) return;
        waiting = undefined;
        say({ refused: "your phone did not answer within ten minutes" });
      },
      10 * 60 * 1000,
    );
  });
  port.onDisconnect.addListener(() => {
    if (!id || waiting?.id !== id) return;
    waiting = undefined;
    void line?.send({ t: "cancel", id });
  });
});

/** One receipt after the other, or two could point at the same one before them. */
let writing: Promise<void> = Promise.resolve();

/** Adds a receipt in the format that `aether audit` checks. */
function record(id: string, seal: string, outcome: string, changes: string[], terms = "") {
  writing = writing.then(async () => {
    const all = (await get<string[]>("receipts")) ?? [];
    const last = all.at(-1);
    const receipt: Receipt = {
      n: all.length + 1,
      time: Math.floor(Date.now() / 1000),
      seal: id,
      outcome,
      seal_sha256: hex(await hash(seal)),
      terms_sha256: terms,
      ...(changes.length > 0 ? { changes } : {}),
      prev: last === undefined ? "0".repeat(64) : hex(await hash(last)),
    };
    await put("receipts", [...all, JSON.stringify(receipt)]);
  });
  return writing;
}

async function asStranger(url: string): Promise<string | null> {
  const res = await fetch(url, {
    credentials: "omit",
    cache: "no-store",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(4000),
  });
  if (!res.ok || !res.headers.get("content-type")?.includes("html")) return null;
  if (Number(res.headers.get("content-length") ?? 0) > MOST_HTML) return null;
  const html = await res.text();
  return html.length > MOST_HTML ? null : html;
}

async function engine() {
  const bytes = new Uint8Array(await (await fetch("aether_bg.wasm")).arrayBuffer());
  let raw = "";
  for (let i = 0; i < bytes.length; i += 32768) raw += String.fromCharCode(...bytes.subarray(i, i + 32768));
  return btoa(raw);
}

type Kept = Pending & { until: number };

async function respond(m: Request, from: chrome.runtime.MessageSender): Promise<unknown> {
  const tab = `${from.tab?.id} ${from.frameId}`;
  const kept = async () => {
    const all = (await chrome.storage.session.get(tab)) as Record<string, Kept | undefined>;
    return all[tab];
  };
  const phone = await get<Phone>("phone");
  switch (m.t) {
    case "engine":
      return engine();
    case "key":
      if (!phone) throw new Error("no phone is paired");
      return phone.key;
    case "mirror":
      return asStranger(m.url).catch(() => null);
    case "pending": {
      const p = await kept();
      return p && p.until > Date.now() ? { id: p.id, seal: p.seal } : null;
    }
    case "outcome": {
      const p = await kept();
      if (p?.id !== m.id) return null;
      await record(m.id, p.seal, m.outcome, m.notes, m.terms);
      if (m.outcome !== "used") {
        await chrome.storage.session.remove(tab);
        if (phone) await talk(phone).send({ t: "result", id: m.id, outcome: "failed", notes: m.notes });
      }
      return null;
    }
    case "settled": {
      const p = await kept();
      if (p?.id !== m.id) return null;
      await chrome.storage.session.remove(tab);
      const { outcome, notes } = m.settlement;
      await record(m.id, p.seal, `settled: ${outcome}`, notes);
      if (phone) await talk(phone).send({ t: "result", id: m.id, outcome, notes });
      return null;
    }
  }
}

chrome.runtime.onMessage.addListener(
  (m: Request | { t: "unpair" | "mode"; mode?: Settings["mode"] }, from, reply) => {
    if (from.id !== chrome.runtime.id) return false;
    const work = m.t === "unpair" || m.t === "mode" ? change(m, from) : respond(m as Request, from);
    work.then(reply, (e: unknown) => {
      console.warn(e);
      reply(null);
    });
    return true;
  },
);

/** Settings change only in the extension's own pages, and the phone hears about it. */
async function change(m: { t: string; mode?: Settings["mode"] }, from: chrome.runtime.MessageSender) {
  if (!from.url?.startsWith(chrome.runtime.getURL(""))) return;
  const phone = await get<Phone>("phone");
  if (m.t === "mode" && m.mode) {
    await chrome.storage.local.set({ settings: { mode: m.mode, paired: Boolean(phone) } satisfies Settings });
    if (phone && m.mode === "off") {
      await talk(phone).send({ t: "off" });
      void wake(phone.push);
    }
    if (phone && m.mode !== "off") await talk(phone).send({ t: "paired" });
    return;
  }
  await chrome.storage.local.set({ settings: { mode: "off", paired: false } satisfies Settings });
  if (phone) {
    await talk(phone).send({ t: "gone", why: "Your browser was unpaired. It no longer asks this phone." });
    void wake(phone.push);
  }
  await put("phone", undefined);
  // Give the last message time to leave.
  const old = line;
  line = undefined;
  setTimeout(() => old?.close(), 5000);
}
