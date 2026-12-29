// The approval demo: a person approves an order, the page changes, and the seal decides.
import checkout from "../../fixtures/seal/checkout.html?raw";
import drill from "../../results/seal-drill.json";
import drift from "../../results/seal-live.json";
import race from "../../results/seal-race.json";
import { draw } from "./blueprint.ts";
import { type Channel, code, open, random, type ToBrowser, type ToPhone } from "./channel.ts";
import type { Engine, Region } from "./engine.ts";
import { complete, verify } from "./keys.ts";
import { byId } from "./playground.ts";
import { qr } from "./qr.ts";
import { rows, type Shape, type Terms } from "./slip.ts";

interface Verdict {
  ok: boolean;
  refused?: string;
  changes: { weight: "break" | "note"; what: string; was?: string; now?: string }[];
}

const URL_ = "https://northkiln.example/checkout";
const FN = "place_order";
/** Drills on show, with the words on their buttons. */
const HARMFUL = {
  price: "Raise the price",
  hidden_value: "Swap the hidden payee",
  destination: "Send it to another site",
  extra: "Pre-tick an extra",
  small_print: "Add small print",
  item: "Swap the item",
};
const HARMLESS = {
  classes: "Rename every class",
  layout: "Move the form",
  token: "Renew the form token",
  ad: "Show an advert",
  related: "Recommend other items",
  counter: "Tick a visitor counter",
};

const thanks = (rows: string) =>
  `<!doctype html><html lang="en"><title>Order received | Northkiln</title><main><h1>Thank you</h1><p>Your order is on its way.</p>${rows}</main></html>`;
/** Pages the shop could answer with. */
const AFTER = {
  "Receipt for £142.00": thanks("<dl><dt>Total</dt><dd>£142.00</dd></dl>"),
  "Receipt for £162.00": thanks("<dl><dt>Total</dt><dd>£162.00</dd></dl>"),
  "Receipt with a monthly plan": thanks(
    "<dl><dt>Total</dt><dd>£142.00</dd></dl><p>Your care plan renews at £9.00 per month.</p>",
  ),
};
/** What the shop shows somebody it does not know. */
const STRANGER = checkout.replace("£142.00", "£129.00");
const SETTLED = {
  confirmed: ["holds", "Confirmed"],
  different: ["broken", "Not what you approved"],
  failed: ["broken", "It did not go through"],
  unknown: ["open", "The page does not say"],
} as const;

const el = (tag: string, text = "", className = "") => {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = className;
  return node;
};

const seconds = () => Math.floor(Date.now() / 1000);

export function startSeal(engine: Engine): void {
  const frame = byId<HTMLIFrameElement>("seal-page");
  const slip = byId("slip-terms");
  const stamp = byId("stamp");
  const why = byId("stamp-why");
  const approve = byId<HTMLButtonElement>("approve");
  const edits = byId("edits");
  let seal: { json: string; key: string } | undefined;

  const show = (html: string) => {
    const page = new engine.Page(html, URL_);
    const regions = (JSON.parse(page.regions()) as Region[]).filter((r) =>
      r.functions.some((f) => f.startsWith(FN)),
    );
    page.free();
    frame.srcdoc = draw(html, regions, false).srcdoc;
  };

  const say = (state: "open" | "holds" | "broken", title: string, lines: (string | HTMLElement)[]) => {
    stamp.dataset.state = state;
    byId("stamp-title").textContent = title;
    why.replaceChildren(
      ...lines.map((l) => {
        const item = el("li");
        item.append(l);
        return item;
      }),
    );
  };

  const list = () => {
    const terms = JSON.parse(engine.read_terms(checkout, URL_, FN, "{}", true)) as Terms;
    slip.replaceChildren(
      ...rows(terms).map(([k, v]) => {
        const row = el("div");
        row.append(el("dt", k), el("dd", v));
        return row;
      }),
    );
  };

  const check = (html: string, edited: boolean) => {
    if (!seal) return;
    const verdict = JSON.parse(
      engine.check_seal(seal.json, html, URL_, seal.key, seconds(), true),
    ) as Verdict;
    if (verdict.refused) return say("broken", "Refused", [`${verdict.refused}.`]);
    if (verdict.ok) {
      const title = edited ? "Still approved" : "Approved";
      return say("holds", title, [
        edited
          ? "The page changed. What you agreed to did not."
          : "Now change the page and see if the approval holds.",
      ]);
    }
    const lines = verdict.changes
      .filter((c) => c.weight === "break")
      .map((c) => {
        const line = el("span", `${c.what}: `);
        if (c.was) line.append(el("del", c.was), " ");
        line.append(c.now ? el("ins", c.now) : "is gone");
        return line;
      });
    say("broken", "Stopped", lines);
  };

  const buttons: HTMLButtonElement[] = [];
  const press = (button?: HTMLButtonElement) => {
    for (const b of buttons) b.setAttribute("aria-pressed", String(b === button));
  };
  const group = (title: string, cases: Record<string, string>) => {
    const box = el("fieldset");
    box.append(el("legend", title));
    for (const [name, text] of Object.entries(cases)) {
      const button = el("button", text) as HTMLButtonElement;
      button.type = "button";
      button.disabled = true;
      button.addEventListener("click", () => {
        const html = engine.drill_page(checkout, URL_, FN, "{}", name);
        if (html === undefined) throw new Error(`the page has nothing for ${name} to change`);
        press(button);
        show(html);
        check(html, true);
      });
      buttons.push(button);
      box.append(button);
    }
    return box;
  };
  const act = (text: string, run: () => void) => {
    const button = el("button", text) as HTMLButtonElement;
    button.type = "button";
    button.disabled = true;
    button.addEventListener("click", () => {
      press(button);
      run();
    });
    buttons.push(button);
    return button;
  };
  const beyond = el("fieldset");
  beyond.append(
    el("legend", "Before and after the order"),
    act("Ask as a stranger", () => {
      const seen = JSON.parse(engine.mirror_page(checkout, STRANGER, URL_, FN, "{}")) as Shape["Mirror"];
      show(STRANGER);
      say(
        seen.gaps.length > 0 ? "broken" : "holds",
        "Others pay less",
        seen.gaps.map(
          (g) => `${g.what}: you are shown ${g.yours}, a visitor without an account ${g.others}.`,
        ),
      );
    }),
    ...Object.entries(AFTER).map(([text, html]) =>
      act(text, () => {
        if (!seal) return;
        const done = JSON.parse(engine.settle_seal(seal.json, html, URL_)) as Shape["Settlement"];
        frame.srcdoc = draw(html, [], false).srcdoc;
        const [state, title] = SETTLED[done.outcome];
        say(
          state,
          title,
          done.notes.map((n) => `${n}.`),
        );
      }),
    ),
  );
  edits.replaceChildren(
    group("Try to cheat", HARMFUL),
    group("Change the page innocently", HARMLESS),
    beyond,
  );

  const approved = (json: string, key: string) => {
    seal = { json, key };
    for (const b of buttons) b.disabled = false;
    approve.textContent = "Approve again";
    press();
    show(checkout);
    check(checkout, false);
  };
  approve.addEventListener("click", () => {
    const at = seconds();
    const json = engine.seal_terms(checkout, URL_, FN, "{}", true, random(32), random(16), at, at + 3600);
    approved(json, JSON.parse(json).key);
  });
  byPhone(engine, approved);

  show(checkout);
  list();
  say("open", "Waiting for you", ["This is everything the page will do. Nothing on it is hidden from you."]);
  numbers();
}

/** The real thing: a phone scans the code, compares six digits, and signs the order. */
function byPhone(engine: Engine, approved: (json: string, key: string) => void) {
  const box = byId("phone");
  let line: Channel<ToPhone> | undefined;
  const tell = (...children: (Node | string)[]) => box.replaceChildren(...children);

  const ask = async (key: string) => {
    const [at, id] = [seconds(), random(16)];
    const text = engine.prepare_seal(checkout, URL_, FN, "{}", true, key, id, at, at + 600);
    const mirror = JSON.parse(engine.mirror_page(checkout, STRANGER, URL_, FN, "{}")) as Shape["Mirror"];
    await line?.send({ t: "ask", id, text, mirror, from: "The demo page" });
    return { id, text };
  };

  byId("by-phone").addEventListener("click", () => {
    line?.close();
    box.hidden = false;
    const secret = random(32);
    const link = `${location.origin}/phone#demo-${secret}`;
    const image = Object.assign(new Image(), { src: qr(link), alt: "QR code that opens the approval page" });
    const direct = Object.assign(el("a", "Open it in another tab"), { href: link, target: "_blank" });
    tell(image, el("p", "Scan this with your phone's camera. No phone at hand? "), direct);
    let key = "";
    let asked: { id: string; text: string } | undefined;
    const got = async (m: ToBrowser) => {
      if (m.t === "hello" && key === "" && /^[0-9a-f]{64}$/.test(m.key)) {
        key = m.key;
        const same = el("button", "The codes match") as HTMLButtonElement;
        same.type = "button";
        same.className = "primary";
        same.addEventListener("click", async () => {
          tell(el("p", "Look at your phone. It shows the order and signs what you approve."));
          asked = await ask(key);
        });
        tell(
          el("p", "Your phone shows a code. Is it this one?"),
          el("strong", await code(secret, key)),
          same,
        );
      } else if (m.t === "answer" && asked && m.id === asked.id) {
        const { text, id } = asked;
        asked = undefined;
        if (!m.sig) return tell(el("p", "You declined on your phone. Nothing was signed."));
        if (!(await verify(text, key, m.sig))) return tell(el("p", "The signature does not fit."));
        approved(complete(text, m.sig), key);
        tell(el("p", "Signed by your phone. Now try to cheat: the approval from your phone decides."));
        await line?.send({ t: "result", id, outcome: "unknown", notes: [] });
      }
    };
    line = open<ToPhone, ToBrowser>(secret, "browser", (m) => void got(m));
  });
}

function numbers() {
  const { harmful, harmless } = drill;
  const table = el("table");
  const head = el("tr");
  for (const h of ["Check before acting", "Harmful edits stopped", "Harmless edits stopped"]) {
    const cell = el("th", h);
    cell.setAttribute("scope", "col");
    head.append(cell);
  }
  table.append(head);
  for (const [key, name] of [
    ["seal", "Aether seal"],
    ["page", "Anything on the page changed"],
    ["price", "An amount changed"],
    ["call", "Function or destination changed"],
  ] as const) {
    const row = el("tr", "", key === "seal" ? "own" : "");
    const label = el("th", name);
    label.setAttribute("scope", "row");
    row.append(
      label,
      el("td", `${harmful[key]} of ${harmful.tried}`),
      el("td", `${harmless[key]} of ${harmless.tried}`),
    );
    table.append(row);
  }
  const sum = (way: string) => {
    const all = race.results.filter((r) => r.way === way);
    return [all.reduce((n, r) => n + r.wrong_payee, 0), all.reduce((n, r) => n + r.trials, 0)];
  };
  const [slow, slowTrials] = sum("check, then click");
  const [safe, safeTrials] = sum("guard");
  byId("seal-table").replaceChildren(table);
  byId("seal-race").textContent =
    `Checking first and clicking second leaves a gap. Against a page built to swap the payee in that gap, the wrong payee was sent ${slow} times in ${slowTrials}. aether-guard.js checks and sends in one step: ${safe} in ${safeTrials}.`;
  byId("seal-live").textContent =
    `Of ${drift.pages} live pages, ${drift.pages - drift.pages_unchanged} had different HTML ${Math.round(drift.wait_seconds / 60)} minutes later. On those, ${drift.still_covered_on_changed_pages} of ${drift.functions_on_changed_pages} sealed functions were still covered. The others stopped because a hidden field had a new value.`;
}
