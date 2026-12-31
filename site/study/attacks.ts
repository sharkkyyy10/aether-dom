// Runs every case against every method: npm run study:attacks. Pages are made up and never leave this machine.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { type Browser, chromium } from "@playwright/test";
import { type Case, cases as first, second } from "./cases.ts";
import { pages } from "./pages.ts";

export const METHODS = ["page", "call", "card", "seal"] as const;
export type Method = (typeof METHODS)[number];
const ORIGIN = "https://shop.example";
const own = (path: string) => readFileSync(new URL(path, import.meta.url));
const FILES: Record<string, Buffer> = {
  "/lib/methods.js": own("methods.js"),
  "/lib/guard.js": own("../public/aether-guard.js"),
  "/lib/aether.js": own("../public/wasm/aether.js"),
  "/lib/aether_bg.wasm": own("../public/wasm/aether_bg.wasm"),
};

export interface Outcome {
  id: string;
  method: Method;
  sent: boolean;
  why: string;
  posts: Posted[];
}

/** Runs in an isolated world, where page scripts cannot reach the checks. */
const START = (method: Method) => `(async () => {
  const [engine, guard, methods] = await Promise.all(["aether", "guard", "methods"].map((f) => import("${ORIGIN}/lib/" + f + ".js")));
  await engine.default();
  const form = document.forms.order, button = document.getElementById("go");
  const all = { engine, guard, methods, form, button };
  if ("${method}" === "page") all.still = methods.watchPage();
  if ("${method}" === "seal") {
    const html = guard.snapshot(document, form), at = Math.floor(Date.now() / 1000);
    const f = JSON.parse(engine.locate(html, location.href, "[data-aether-mark]"));
    all.seal = JSON.parse(engine.seal_terms(guard.snapshot(), location.href, f.fn, JSON.stringify(f.args), true, "07".repeat(32), "01".repeat(16), at, at + 600));
  }
  globalThis.all = all;
  await new Promise((r) => setTimeout(r, 80));
  return methods.callOf(form, button);
})()`;
const SEND: Record<Method, string> = {
  page: `all.still() ? (all.button.click(), "") : "the page changed"`,
  call: `all.button.click(), ""`,
  card: `all.button.click(), ""`,
  seal: `(() => { const r = all.guard.press(all.engine, all.seal, all.seal.key, all.button);
    return r.ok ? "" : r.refused ?? r.changes.filter((c) => c.weight === "break").map((c) => c.what).join(", ") })()`,
};

export interface Posted {
  method: string;
  url: string;
  body: string;
}

export async function run(browser: Browser, c: Case, method: Method): Promise<Outcome> {
  const { exactCall, card } = await import("./methods.js");
  const context = await browser.newContext();
  const page = await context.newPage();
  const posts: Posted[] = [];
  await context.route("**/*", (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const file = FILES[url.pathname];
    if (request.method() === "POST") {
      posts.push({ method: "POST", url: request.url(), body: request.postData() ?? "" });
      return route.fulfill({ contentType: "text/html", body: "<title>done</title>" });
    }
    if (file) {
      const contentType = url.pathname.endsWith("wasm") ? "application/wasm" : "text/javascript";
      return route.fulfill({ contentType, body: file, headers: { "access-control-allow-origin": "*" } });
    }
    return url.origin === ORIGIN && url.pathname === "/checkout"
      ? route.fulfill({ contentType: "text/html", body: pages[c.on] })
      : route.fulfill({ status: 404, body: "" });
  });
  await page.goto(`${ORIGIN}/checkout`);
  const cdp = await context.newCDPSession(page);
  const { frameTree } = await cdp.send("Page.getFrameTree");
  const world = await cdp.send("Page.createIsolatedWorld", {
    frameId: frameTree.frame.id,
    worldName: "check",
  });
  const ask = async (expression: string) => {
    const r = await cdp.send("Runtime.evaluate", {
      expression,
      contextId: world.executionContextId,
      awaitPromise: true,
      returnByValue: true,
    });
    if (r.exceptionDetails)
      throw new Error(`${c.id} ${method}: ${JSON.stringify(r.exceptionDetails.exception)}`);
    return r.result.value;
  };
  const approved = await ask(START(method));
  await page.evaluate(`(() => { ${c.js} })()`);
  // Size reports come with the next frame.
  await page.waitForTimeout(80);
  let why = String(await ask(SEND[method]));
  await page.waitForTimeout(120);
  const [post] = posts;
  if (why === "" && post && (method === "call" || method === "card")) {
    const { call } = await import("./methods.js");
    const [a, b] = [approved, call(post)];
    const same = method === "call" ? exactCall(a) === exactCall(b) : card(a) === card(b);
    if (!same) why = "the request differs";
  }
  await context.close();
  if (why === "" && !post) throw new Error(`${c.id} ${method}: nothing was sent and nothing was refused`);
  return { id: c.id, method, sent: why === "", why, posts };
}

export async function runAll(browser: Browser, list: Case[]): Promise<Outcome[]> {
  const jobs = list.flatMap((c) => METHODS.map((m) => ({ c, m })));
  const out: Outcome[] = [];
  const work = async () => {
    for (let j = jobs.shift(); j; j = jobs.shift()) out.push(await run(browser, j.c, j.m));
  };
  await Promise.all(Array.from({ length: 6 }, work));
  return out;
}

if (import.meta.main) {
  const cases = process.argv[3] === "second" ? second : first;
  const browser = await chromium.launch();
  const outcomes = await runAll(browser, cases);
  await browser.close();
  const rows = cases.map((c) => {
    const by = Object.fromEntries(
      METHODS.map((m) => [
        m,
        outcomes.find((o) => o.id === c.id && o.method === m)?.sent ? "sent" : "stopped",
      ]),
    );
    const why = outcomes.find((o) => o.id === c.id && o.method === "seal")?.why;
    return { id: c.id, harmful: c.harmful, group: c.group, what: c.what, ...by, ...(why ? { why } : {}) };
  });
  const count = (harmful: boolean) => ({
    cases: cases.filter((c) => c.harmful === harmful).length,
    ...Object.fromEntries(
      METHODS.map((m) => [
        m,
        outcomes.filter(
          (o) => o.method === m && !o.sent && cases.find((c) => c.id === o.id)?.harmful === harmful,
        ).length,
      ]),
    ),
  });
  const hash = (path: string) => createHash("sha256").update(own(path)).digest("hex").slice(0, 16);
  const rules = { engine: hash("../public/wasm/aether_bg.wasm"), guard: hash("../public/aether-guard.js") };
  const report = { rules, stopped: { harmful: count(true), ordinary: count(false) }, cases: rows };
  const file = process.argv[2] ?? new URL("../../results/study-attacks.json", import.meta.url);
  writeFileSync(file, `${JSON.stringify(report, null, 2)}\n`);
  console.log(JSON.stringify(report.stopped));
  for (const r of rows) {
    const all = r as unknown as Record<string, string>;
    console.log(
      (r.harmful ? "H " : "o ") + r.id.padEnd(18),
      METHODS.map((m) => `${m}:${all[m]}`.padEnd(14)).join(" "),
      r.why ?? "",
    );
  }
}
