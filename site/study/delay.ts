// How long the check before a click takes: npm run study:delay. Writes results/study-delay.json.
import { readFileSync, writeFileSync } from "node:fs";
import { cpus } from "node:os";
import { chromium } from "@playwright/test";
import { shop } from "./pages.ts";

const RUNS = 30;
const own = (path: string) => readFileSync(new URL(path, import.meta.url));
const files: Record<string, Buffer> = {
  "/guard.js": own("../public/aether-guard.js"),
  "/aether.js": own("../public/wasm/aether.js"),
  "/aether_bg.wasm": own("../public/wasm/aether_bg.wasm"),
};
/** A shop page around the checkout: menus, cards, reviews. */
const filler = (cards: number) =>
  Array.from(
    { length: cards },
    (_, i) =>
      `<section class="card c${i % 7}"><h3>Item ${i}</h3><p>A plain <b>object</b> for the home, made in batch ${i}.</p><ul><li>Oak</li><li>Steel</li></ul><a href="/item/${i}">See item ${i}</a><span>£${(i % 90) + 5}.00</span></section>`,
  ).join("");

const browser = await chromium.launch();
const page = await browser.newPage();
const results = [];
for (const cards of [0, 100, 400, 1600]) {
  const html = shop.replace("</main>", `</main><aside>${filler(cards)}</aside>`);
  await page.unrouteAll();
  await page.route("**/*", (r) => {
    const { pathname } = new URL(r.request().url());
    const body = files[pathname];
    if (!body) return r.fulfill({ contentType: "text/html", body: html });
    return r.fulfill({
      contentType: pathname.endsWith("wasm") ? "application/wasm" : "text/javascript",
      body,
    });
  });
  await page.goto("https://shop.example/checkout");
  const times = (await page.evaluate(`(async () => {
    const [engine, guard] = await Promise.all([import("/aether.js"), import("/guard.js")]);
    await engine.default();
    const at = Math.floor(Date.now() / 1000), form = document.forms.order;
    const seal = JSON.parse(engine.seal_terms(guard.snapshot(), location.href, "place_order", "{}", true, "07".repeat(32), "01".repeat(16), at, at + 600));
    const out = [];
    for (let i = 0; i < ${RUNS + 3}; i++) {
      const a = performance.now(); guard.snapshot();
      const b = performance.now(); const v = guard.check(engine, seal, seal.key);
      if (!v.ok) throw new Error(JSON.stringify(v.changes));
      out.push([b - a, performance.now() - b]);
    }
    return out.slice(3);
  })()`)) as [number, number][];
  const at = (k: 0 | 1, q: number) =>
    Math.round((times.map((t) => t[k]).sort((a, b) => a - b)[Math.floor(q * (RUNS - 1))] ?? 0) * 10) / 10;
  const elements = await page.evaluate("document.querySelectorAll('*').length");
  results.push({
    html_kb: Math.round(html.length / 1024),
    elements,
    snapshot_ms: at(0, 0.5),
    check_ms: at(1, 0.5),
    check_p95_ms: at(1, 0.95),
  });
}
await browser.close();
const report = {
  cpu: cpus()[0]?.model,
  runs: RUNS,
  note: "press() checks once before the click and once before the form leaves",
  results,
};
writeFileSync(
  new URL("../../results/study-delay.json", import.meta.url),
  `${JSON.stringify(report, null, 2)}\n`,
);
console.log(JSON.stringify(report, null, 1));
