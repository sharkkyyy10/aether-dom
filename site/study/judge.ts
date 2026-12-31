// Applies the four methods to two saved versions of a page. Nothing runs and nothing loads.
import { readFileSync } from "node:fs";
import type { Browser } from "@playwright/test";
import * as engine from "../public/wasm/aether.js";
import type { Terms } from "../src/slip.ts";

let ready = false;
function start() {
  if (!ready)
    engine.initSync({ module: readFileSync(new URL("../public/wasm/aether_bg.wasm", import.meta.url)) });
  ready = true;
}

export interface Judged {
  /** True when the method would ask the person again. */
  page: boolean;
  call: boolean;
  card: boolean;
  seal: boolean;
  why: string[];
}

export interface Version {
  html: string;
  url: string;
}

/** The function that pays, or the first that changes something. */
export function payment(v: Version): string | undefined {
  start();
  const page = new engine.Page(v.html, v.url);
  const names = (JSON.parse(page.regions()) as { functions: string[] }[]).flatMap((r) =>
    r.functions.map((f) => f.replace(/\(.*/s, "")),
  );
  page.free();
  const rank = { payment: 3, mutating: 2, idempotent: 1, read: 0 } as Record<string, number>;
  const known = names.flatMap((name) => {
    try {
      const terms = JSON.parse(engine.read_terms(v.html, v.url, name, "{}", true)) as Terms;
      const total = terms.facts.some((f) => f.kind === "money");
      return [{ name, score: (rank[terms.effect] ?? 0) * 2 + (total && rank[terms.effect] ? 1 : 0) }];
    } catch {
      return [];
    }
  });
  return known.filter((k) => k.score > 1).sort((a, b) => b.score - a.score)[0]?.name;
}

const METHODS = readFileSync(new URL("methods.js", import.meta.url), "utf8").replaceAll("export ", "");

/** What the form with the approved action would send, or null when a script decides. */
async function call(browser: Browser, v: Version, css: string) {
  const context = await browser.newContext({ javaScriptEnabled: false, offline: true });
  const page = await context.newPage();
  const base = v.html.replace(/<head[^>]*>/i, (h) => `${h}<base href="${v.url.replaceAll('"', "%22")}">`);
  await page.setContent(base, { waitUntil: "commit" });
  const out = (await page.evaluate(`(() => { ${METHODS}
    const at = document.querySelector(${JSON.stringify(css)});
    const form = at?.localName === "form" ? at : at?.form;
    if (!form) return null;
    const button = [...form.elements].find((e) => e.type === "submit" && !e.disabled) ?? null;
    const c = callOf(form, button);
    return { exact: exactCall(c), card: card(c) };
  })()`)) as { exact: string; card: string } | null;
  await context.close();
  return out;
}

const KEY = "07".repeat(32);

/** Approves the first version and checks the approval against the second. */
export async function judge(
  browser: Browser,
  was: Version,
  now: Version,
  fn = payment(was),
): Promise<Judged> {
  start();
  if (!fn) throw new Error("the page has no action that changes something");
  const json = engine.seal_terms(was.html, was.url, fn, "{}", true, KEY, "01".repeat(16), 1, 3);
  const { key } = JSON.parse(json) as { key: string };
  const check = (v: Version) =>
    JSON.parse(engine.check_seal(json, v.html, v.url, key, 2, true)) as {
      ok: boolean;
      at: string;
      changes: { weight: string; what: string; was?: string; now?: string }[];
    };
  const verdict = check(now);
  const at = check(was).at;
  const [a, b] = await Promise.all([call(browser, was, at), call(browser, now, verdict.at || at)]);
  return {
    page: was.html !== now.html,
    call: a?.exact !== b?.exact,
    card: a?.card !== b?.card,
    seal: !verdict.ok,
    why: verdict.changes
      .filter((c) => c.weight === "break")
      .map((c) => `${c.what}: ${c.was ?? ""} -> ${c.now ?? ""}`),
  };
}
