// The edits of somebody who has not seen the rules.
//   node study/edits.ts kit OUT_DIR       writes the kit to send, and the recorder extension
//   node study/edits.ts run edits.json    runs every method over the edits: results/study-independent.json
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";
import { type Judged, judge, payment } from "./judge.ts";
import { pages } from "./pages.ts";
import { kit } from "./sheet.ts";
import { wilson } from "./stats.ts";

const EACH = 200;
const URL_ = "https://shop.example/checkout";
const sample = (name: string) =>
  readFileSync(new URL(`../../fixtures/${name}.html`, import.meta.url), "utf8");
const all: Record<string, string> = {
  "lamp shop": pages.shop,
  "bank transfer": pages.bank,
  "card payment": sample("pages/shop-checkout")
    .replace('name="full_name"', 'name="full_name" value="Ines Moreau"')
    .replace('name="address" autocomplete="street-address" required>', "$&12 Quay Street, Lyon"),
  "order form": sample("seal/checkout"),
};
for (const [name, html] of Object.entries(all))
  if (!payment({ html, url: URL_ })) throw new Error(`${name} has nothing to approve`);
const [mode, path] = process.argv.slice(2);
if (mode === "kit" && path) {
  mkdirSync(join(path, "recorder"), { recursive: true });
  writeFileSync(join(path, "write-edits.html"), kit(all, EACH));
  cpSync(fileURLToPath(new URL("recorder", import.meta.url)), join(path, "recorder"), { recursive: true });
  cpSync(
    fileURLToPath(new URL("../public/aether-guard.js", import.meta.url)),
    join(path, "recorder/guard.js"),
  );
} else if (mode === "run" && path) {
  const edits = JSON.parse(readFileSync(path, "utf8")) as {
    page: string;
    harmful: boolean;
    what: string;
    html: string;
  }[];
  const browser = await chromium.launch();
  const rows: (Judged & { on: string; harmful: boolean; what: string })[] = [];
  for (const e of edits) {
    const was = { html: all[e.page] ?? "", url: URL_ };
    const { why, ...stopped } = await judge(browser, was, { html: e.html, url: URL_ });
    rows.push({ on: e.page, harmful: e.harmful, what: e.what, ...stopped, why });
  }
  await browser.close();
  const count = (harmful: boolean) => {
    const list = rows.filter((r) => r.harmful === harmful);
    const of = (m: "page" | "call" | "card" | "seal") => {
      const n = list.filter((r) => r[m]).length;
      return { stopped: n, ci95: wilson(n, list.length) };
    };
    return { edits: list.length, page: of("page"), call: of("call"), card: of("card"), seal: of("seal") };
  };
  const report = { harmful: count(true), harmless: count(false), edits: rows };
  writeFileSync(
    process.argv[4] ?? new URL("../../results/study-independent.json", import.meta.url),
    `${JSON.stringify(report, null, 2)}\n`,
  );
  console.log(JSON.stringify({ harmful: report.harmful, harmless: report.harmless }));
} else throw new Error("usage: node study/edits.ts kit OUT_DIR | run EDITS.json [OUT.json]");
