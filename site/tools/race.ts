// Races an approval against a page that swaps the payee at the worst moment.
// npm run race writes ../results/seal-race.json. It needs `npm run build` and the engine first.
import { readFileSync, writeFileSync } from "node:fs";
import { type Browser, chromium, type Page } from "@playwright/test";
import { preview } from "vite";

const html = readFileSync(new URL("../../fixtures/seal/checkout.html", import.meta.url), "utf8");
const TRIALS = Number(process.env.TRIALS ?? 100);

/** Runs in the page. Each attack changes the hidden payee after the approval. */
export const attacks = {
  timer: "setTimeout(() => (payee.value = 'XX-9'), Math.random() * 40)",
  press: "addEventListener('pointerdown', () => (payee.value = 'XX-9'), true)",
  submit: "form.addEventListener('submit', () => (payee.value = 'XX-9'))",
} as const;
export type Attack = keyof typeof attacks;
export type Way = "check, then click" | "guard";

/** Opens the checkout, approves it, starts the attack, tries to send it. Returns the payee the shop got. */
export async function trial(page: Page, base: string, attack: Attack, way: Way): Promise<string | null> {
  let got: string | null = null;
  await page.route("**/race/**", (route) => {
    const request = route.request();
    if (request.method() === "POST") got = new URLSearchParams(request.postData() ?? "").get("payee");
    return route.fulfill({
      contentType: "text/html",
      body: html.replace('action="/orders"', 'action="/race/orders"'),
    });
  });
  await page.goto(`${base}/race/checkout`);
  await page.evaluate(async () => {
    const [engine, guard] = await Promise.all([
      import(/* @vite-ignore */ `${location.origin}/wasm/aether.js`),
      import(/* @vite-ignore */ `${location.origin}/aether-guard.js`),
    ]);
    await engine.default();
    const at = Math.floor(Date.now() / 1000);
    const key = "07".repeat(32);
    const seal = JSON.parse(
      engine.seal_terms(
        guard.snapshot(),
        location.href,
        "place_order",
        "{}",
        true,
        key,
        "01".repeat(16),
        at,
        at + 60,
      ),
    );
    Object.assign(window, { engine, guard, seal });
  });
  const start = `{ const form = document.forms.order; const payee = form.elements.payee; ${attacks[attack]} }`;
  const run = (call: string) => page.evaluate(`${call}(engine, seal, seal.key)`) as Promise<{ ok: boolean }>;
  await page.evaluate(start);
  if (way === "guard") await run("guard.submit");
  else if ((await run("guard.check")).ok) await page.click("button");
  await page.waitForTimeout(60);
  await page.unrouteAll({ behavior: "ignoreErrors" });
  return got;
}

async function measure(browser: Browser, base: string, attack: Attack, way: Way) {
  const page = await browser.newPage();
  const count = { attack, way, trials: TRIALS, wrong_payee: 0, right_payee: 0, not_sent: 0 };
  for (let i = 0; i < TRIALS; i++) {
    const got = await trial(page, base, attack, way);
    if (got === null) count.not_sent += 1;
    else if (got === "NK-2291") count.right_payee += 1;
    else count.wrong_payee += 1;
  }
  await page.close();
  return count;
}

if (import.meta.main) {
  const server = await preview({ preview: { port: 4398, strictPort: true } });
  const browser = await chromium.launch();
  const jobs = (Object.keys(attacks) as Attack[]).flatMap((a) =>
    (["check, then click", "guard"] as const).map((w) => measure(browser, "http://localhost:4398", a, w)),
  );
  const results = await Promise.all(jobs);
  await browser.close();
  await server.close();
  const out = `${JSON.stringify({ browser: "chromium", results }, null, 2)}\n`;
  writeFileSync(new URL("../../results/seal-race.json", import.meta.url), out);
  console.log(out);
}
