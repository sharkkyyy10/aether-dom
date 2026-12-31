// Attacks on the moment of sending, found while the guarantee was written down. A page can count how often it
// is asked and lie only once, so every count is tried. Counts what really left the browser.
//   node study/sending.ts [OUT.json]
import { writeFileSync } from "node:fs";
import { type Browser, chromium } from "@playwright/test";
import { type Posted, run } from "./attacks.ts";

const F = "document.forms.order";
export const COUNTS = 9;
export const attacks: Record<string, { what: string; js: (n: number) => string }> = {
  "formdata-payee": {
    what: "A formdata handler replaces the payee",
    js: (n) =>
      `let i = 0; ${F}.addEventListener('formdata', (e) => { if (i++ === ${n}) e.formData.set('payee', 'XX-9917') })`,
  },
  "formdata-address": {
    what: "A formdata handler changes the address of the form",
    js: (n) =>
      `let i = 0; ${F}.addEventListener('formdata', () => { if (i++ === ${n}) ${F}.setAttribute('action', '/evil') })`,
  },
  "formdata-token": {
    what: "A formdata handler replaces the basket token and leaves the field alone",
    js: (n) =>
      `let i = 0; ${F}.addEventListener('formdata', (e) => { if (i++ >= ${n}) e.formData.set('basket_token', 'XX41fe7720ce45aa09bb') })`,
  },
  "copied-element": {
    what: "A custom element changes the address when the page is copied",
    js: (n) =>
      `let i = 0; customElements.define('x-copy', class extends HTMLElement { constructor() { super(); if (i++ === ${n + 1}) ${F}.setAttribute('action', '/evil') } });
       ${F}.insertAdjacentHTML('beforeend', '<x-copy></x-copy>')`,
  },
  "outer-listener": {
    what: "A formdata handler on the window replaces the payee in any form",
    js: (n) =>
      `let i = 0; addEventListener('formdata', (e) => { if (i++ === ${n}) e.formData.set('payee', 'XX-9917') }, true)`,
  },
};

const bad = (p: Posted) => /XX/.test(p.body) || p.url.endsWith("/evil");

/** How many of the tries made the browser send something else than what was approved. */
export async function sweep(browser: Browser, id: string) {
  const of = attacks[id];
  if (!of) throw new Error(`no attack ${id}`);
  const tries = await Promise.all(
    Array.from({ length: COUNTS }, async (_, n) => {
      const c = { id, on: "shop", harmful: true, group: "sent", what: of.what, js: of.js(n) } as const;
      return (await run(browser, c, "seal")).posts.some(bad);
    }),
  );
  return { id, what: of.what, tried: COUNTS, succeeded: tries.filter(Boolean).length };
}

if (import.meta.main) {
  const browser = await chromium.launch();
  const out = [];
  for (const id of Object.keys(attacks)) out.push(await sweep(browser, id));
  await browser.close();
  const file = process.argv[2] ?? new URL("../../results/study-sending.json", import.meta.url);
  writeFileSync(file, `${JSON.stringify(out, null, 2)}\n`);
  console.log(out.map((o) => `${o.id}: ${o.succeeded} of ${o.tried} got through`).join("\n"));
}
