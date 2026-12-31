// Turns recordings into numbers and into a rating sheet:
//   node study/analyse.ts RECORDINGS OUT [RATINGS_A.json RATINGS_B.json]
// Recordings and rating sheets hold private data. Only the counts in report.json are meant to be shared.
import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "@playwright/test";
import { type Judged, judge, payment } from "./judge.ts";
import { type Item, sheet } from "./sheet.ts";
import { kappa, wilson } from "./stats.ts";

interface Recording {
  at: string;
  url: string;
  html: string;
}
const DAY = 86_400_000;
const [from, out, ...ratings] = process.argv.slice(2);
if (!from || !out) throw new Error("usage: node study/analyse.ts RECORDINGS OUT [RATINGS_A RATINGS_B]");
mkdirSync(out, { recursive: true });

const read = (file: string) => JSON.parse(readFileSync(file, "utf8"));
const sites = readdirSync(from).filter((d) => statSync(join(from, d)).isDirectory());
const browser = await chromium.launch();
const start = Math.min(
  ...sites.flatMap((s) => readdirSync(join(from, s)).map((f) => Date.parse(read(join(from, s, f)).at))),
);

interface Pair extends Judged {
  id: string;
  site: string;
  week: number;
  /** Minutes apart, or a day and more. */
  gap: "visit" | "day";
}
const pairs: Pair[] = [];
const items: Item[] = [];
const skipped: { site: string; at: string; why: string }[] = [];
for (const site of sites) {
  const all = readdirSync(join(from, site))
    .sort()
    .map((f) => read(join(from, site, f)) as Recording);
  for (const [i, was] of all.slice(0, -1).entries()) {
    const now = all[i + 1] as Recording;
    const fn = payment(was);
    if (!fn) {
      skipped.push({ site, at: was.at, why: "no paying action found" });
      continue;
    }
    const id = `${site}-${String(i + 1).padStart(3, "0")}`;
    const judged = await judge(browser, was, now, fn);
    const apart = Date.parse(now.at) - Date.parse(was.at);
    const week = Math.floor((Date.parse(now.at) - start) / (7 * DAY)) + 1;
    pairs.push({ id, site, week, gap: apart < DAY / 4 ? "visit" : "day", ...judged });
    if (judged.page) items.push({ id, was: was.html, now: now.html });
  }
}
await browser.close();
writeFileSync(join(out, "rate-me.html"), sheet(items));

type Label = "harmful" | "harmless" | "unsure";
const labels = ratings.map((f) => read(f) as Record<string, Label>);
/** A pair counts as unchanged when both people say so, or when nothing changed at all. */
const unchanged = (p: Pair) => !p.page || (labels.length >= 2 && labels.every((l) => l[p.id] === "harmless"));
const harmful = (p: Pair) => labels.length >= 2 && labels.every((l) => l[p.id] === "harmful");
const rate = (list: Pair[], m: "page" | "call" | "card" | "seal") => {
  const n = list.filter((p) => p[m]).length;
  return { stopped: n, of: list.length, ci95: wilson(n, list.length) };
};
const by = (list: Pair[]) => ({
  page: rate(list, "page"),
  call: rate(list, "call"),
  card: rate(list, "card"),
  seal: rate(list, "seal"),
});
const weeks = [...new Set(pairs.map((p) => p.week))].sort((a, b) => a - b);
const visits = pairs.filter((p) => p.gap === "visit" && unchanged(p));
const blocked = visits.filter((p) => p.seal).length / Math.max(1, visits.length);
const report = {
  sites: sites.length,
  pairs: pairs.length,
  labelled: labels.length >= 2,
  skipped,
  false_stops: by(pairs.filter(unchanged)),
  false_stops_where_something_changed: by(pairs.filter((p) => p.page && unchanged(p))),
  right_stops: by(pairs.filter(harmful)),
  asked_again: {
    visit: rate(
      pairs.filter((p) => p.gap === "visit"),
      "seal",
    ),
    day: rate(
      pairs.filter((p) => p.gap === "day"),
      "seal",
    ),
  },
  false_stops_by_site_and_week: Object.fromEntries(
    sites.map((s) => [
      s,
      Object.fromEntries(
        weeks.map((w) => [
          `week ${w}`,
          rate(
            pairs.filter((p) => p.site === s && p.week === w && unchanged(p)),
            "seal",
          ),
        ]),
      ),
    ]),
  ),
  not_agreed: labels.length >= 2 ? pairs.filter((p) => p.page && !unchanged(p) && !harmful(p)).length : null,
  agreement:
    labels.length >= 2
      ? kappa(items.map((i) => [labels[0]?.[i.id] ?? "unsure", labels[1]?.[i.id] ?? "unsure"]))
      : null,
  decision:
    labels.length < 2
      ? "open: two people have to rate the changes first"
      : visits.length < 30
        ? `open: ${visits.length} unchanged purchases are too few to decide`
        : blocked > 0.1
          ? "stop, unless the causes can be fixed safely"
          : "go",
  unchanged_purchases_blocked: { share: blocked, of: visits.length },
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
writeFileSync(join(out, "private-pairs.json"), `${JSON.stringify(pairs, null, 2)}\n`);
console.log(
  JSON.stringify({ pairs: report.pairs, false_stops: report.false_stops.seal, decision: report.decision }),
);
