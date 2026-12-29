// The panel behind the toolbar button, and the pairing page, which is the same file in a tab.
import { type Channel, code, open, random, type ToBrowser, type ToPhone } from "../src/channel.ts";
import { qr } from "../src/qr.ts";
import { get, put } from "../src/store.ts";
import type { Mode, Settings } from "./messages.ts";
import { PAGE, type Phone, type Receipt } from "./phone.ts";

const view = document.querySelector("#view") as HTMLElement;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", ...children: (Node | string)[]) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.append(...children);
  return node;
}

function button(text: string, className: string, press: () => void) {
  const b = el("button", className, text);
  b.type = "button";
  b.addEventListener("click", press);
  return b;
}

const WORDS: Record<string, string> = {
  used: "Approved and sent",
  stopped: "Stopped, the page had changed",
  declined: "Declined on the phone",
  "settled: confirmed": "Confirmed by the site",
  "settled: different": "The site says something else than you approved",
  "settled: failed": "The site says it did not go through",
  "settled: unknown": "The next page states no amount",
};

const MODES: Record<Mode, string> = {
  payments: "Ask before payments",
  changes: "Ask before anything that changes something",
  off: "Do not ask",
};

async function show() {
  const phone = await get<Phone>("phone");
  if (!phone) {
    view.replaceChildren(
      el("h1", "", "Approve on your phone"),
      el(
        "p",
        "",
        "No payment leaves this browser before you have seen on your phone what the page says and approved it.",
      ),
      button("Pair a phone", "yes", () => {
        void chrome.tabs.create({ url: chrome.runtime.getURL("panel.html#pair") });
        window.close();
      }),
    );
    return;
  }
  const { settings } = (await chrome.storage.local.get("settings")) as { settings?: Settings };
  const choice = el("fieldset", "");
  for (const [mode, text] of Object.entries(MODES)) {
    const input = el("input");
    input.type = "radio";
    input.name = "mode";
    input.checked = settings?.mode === mode;
    input.addEventListener("change", () => void chrome.runtime.sendMessage({ t: "mode", mode }));
    choice.append(el("label", "", input, text));
  }
  const receipts = ((await get<string[]>("receipts")) ?? []).map((r) => JSON.parse(r) as Receipt);
  const list = el("ul");
  for (const r of receipts.slice(-8).reverse())
    list.append(
      el(
        "li",
        /^(used|settled: (confirmed|unknown))$/.test(r.outcome) ? "" : "warn",
        `${new Date(r.time * 1000).toLocaleString()}: ${WORDS[r.outcome] ?? r.outcome}`,
        ...(r.changes ?? []).slice(0, 3).map((c) => el("p", "", c)),
      ),
    );
  view.replaceChildren(
    el("h1", "", `Paired with ${phone.name}`),
    el("p", "soft", "Your phone is told when this is turned off."),
    choice,
    ...(receipts.length > 0 ? [list, button("Save receipts", "", save)] : []),
    button("Unpair", "", () => void chrome.runtime.sendMessage({ t: "unpair" }).then(show)),
  );
}

async function save() {
  const lines = (await get<string[]>("receipts")) ?? [];
  const link = el("a");
  link.href = URL.createObjectURL(new Blob([`${lines.join("\n")}\n`], { type: "application/x-ndjson" }));
  link.download = "aether-receipts.jsonl";
  link.click();
}

function pair() {
  const secret = random(32);
  const link = `${PAGE}#${secret}`;
  const image = el("img");
  image.src = qr(link);
  image.alt = "QR code with the pairing link";
  let hello: Extract<ToBrowser, { t: "hello" }> | undefined;
  let line: Channel<ToPhone> | undefined;
  const copy = button("Copy the link instead", "", () => {
    void navigator.clipboard.writeText(link).then(() => {
      copy.textContent = "Copied";
    });
  });
  view.replaceChildren(
    el("h1", "", "Scan with your phone"),
    el("p", "", "Use the camera app. Keep the code to yourself: it is the key to this connection."),
    image,
    copy,
  );
  line = open<ToPhone, ToBrowser>(secret, "browser", (m) => {
    if (m.t !== "hello" || !/^[0-9a-f]{64}$/.test(m.key)) return;
    if (hello && hello.key !== m.key) {
      line?.close();
      view.replaceChildren(
        el("h1", "warn", "Two phones answered"),
        el("p", "", "Somebody else has seen the QR code. Nothing was paired."),
        button("Start again", "yes", pair),
      );
      return;
    }
    hello = m;
    void code(secret, m.key).then((digits) => {
      view.replaceChildren(
        el("h1", "", "Is this the code on your phone?"),
        el("p", "code", digits),
        button("Yes, pair this phone", "yes", async () => {
          const self = /Edg\//.test(navigator.userAgent) ? "Edge" : "Chrome";
          const system = /Windows|Mac|Linux|CrOS/.exec(navigator.userAgent)?.[0] ?? "a computer";
          const phone: Phone = {
            secret,
            key: m.key,
            name: m.name.slice(0, 40),
            self: `${self} on ${system}`,
            push: m.push,
          };
          await put("phone", phone);
          await chrome.storage.local.set({ settings: { mode: "payments", paired: true } satisfies Settings });
          await line?.send({ t: "paired" });
          setTimeout(() => line?.close(), 3000);
          history.replaceState(null, "", "panel.html");
          await show();
        }),
        button("No", "", () => {
          line?.close();
          pair();
        }),
      );
    });
  });
}

if (location.hash === "#pair") pair();
else void show();
