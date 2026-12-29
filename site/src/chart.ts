// Tokens of the HTML against tokens of the view, one row per page, on a logarithmic scale. Positions and
// not bar lengths carry the values, because a bar has no honest starting point on such a scale.
import { byId, count } from "./playground.ts";

export interface Bench {
  source: string;
  budget: number;
  median_html_tokens: number;
  median_graph_tokens: number;
  median_ratio: number;
  pages: { page: string; html_tokens: number; graph_tokens: number; full_tokens: number; ratio: number }[];
  failed?: { page: string; why: string }[];
}

const LOW = 2;
const HIGH = 6;
const at = (tokens: number) =>
  Math.min(100, Math.max(0, ((Math.log10(tokens) - LOW) / (HIGH - LOW)) * 100)).toFixed(2);
const times = (n: number) => `${n >= 10 ? Math.round(n) : n.toFixed(1)}×`;
const short = (page: string) => page.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");

const make = (tag: string, className = "", text = ""): HTMLElement => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = text;
  return node;
};

function rows(bench: Bench): HTMLElement {
  const list = make("ol", "rows");
  for (const p of bench.pages.toSorted((a, b) => b.html_tokens - a.html_tokens)) {
    const row = make("li");
    const [html, graph] = [at(p.html_tokens), at(p.graph_tokens)];
    const [from, to] = Number(html) < Number(graph) ? [html, graph] : [graph, html];
    const track = make("span", "track");
    track.append(make("i", "span"), make("i", "html"), make("i", "view"));
    track.style.cssText = `--html:${html}%;--view:${graph}%;--from:${from}%;--to:${to}%`;
    const tip = `${count(p.html_tokens)} in the HTML, ${count(p.graph_tokens)} in the view, ${count(p.full_tokens)} in the complete graph`;
    row.append(make("span", "name", short(p.page)), track, make("span", "ratio", times(p.ratio)));
    row.append(make("span", "tip", tip));
    row.tabIndex = 0;
    list.append(row);
  }
  return list;
}

function table(bench: Bench): HTMLElement {
  const details = make("details");
  const body = make("tbody");
  for (const p of bench.pages) {
    const tr = make("tr");
    const head = make("th", "", short(p.page));
    head.setAttribute("scope", "row");
    tr.append(head);
    for (const v of [p.html_tokens, p.graph_tokens, p.full_tokens]) tr.append(make("td", "", count(v)));
    tr.append(make("td", "", times(p.ratio)));
    body.append(tr);
  }
  const head = make("tr");
  for (const t of ["Page", "HTML", "View", "Complete graph", "Ratio"]) {
    const th = make("th", "", t);
    th.setAttribute("scope", "col");
    head.append(th);
  }
  const thead = make("thead");
  thead.append(head);
  const full = make("table");
  full.append(thead, body);
  const scroll = make("div", "scroll");
  scroll.tabIndex = 0;
  scroll.setAttribute("role", "region");
  scroll.setAttribute("aria-label", "Token table");
  scroll.append(full);
  details.append(make("summary", "", "Show as a table"), scroll);
  return details;
}

export function startChart(live: Bench, fixtures: Bench): void {
  const root = byId("chart");
  const show = (bench: Bench, isLive: boolean) => {
    const big = make("p", "big");
    big.append(make("strong", "", times(bench.median_ratio)), " fewer tokens on the median page");
    const intro = isLive
      ? `Budget of ${bench.budget} tokens, ${bench.pages.length} live pages. The view is a start, not the whole page: what does not fit stays behind markers.`
      : `Budget of ${bench.budget} tokens, ${bench.pages.length} sample pages. They are hand-written and small, with hardly any scripts or styling, so there is little to save.`;
    const tabs = make("div", "tabs");
    tabs.setAttribute("role", "group");
    tabs.setAttribute("aria-label", "Set of pages");
    for (const [text, set] of [
      ["Live pages", true],
      ["Sample pages", false],
    ] as const) {
      const b = make("button", "", text);
      b.setAttribute("type", "button");
      b.setAttribute("aria-pressed", String(set === isLive));
      b.addEventListener("click", () => {
        show(set ? live : fixtures, set);
        root.querySelector<HTMLElement>("[aria-pressed=true]")?.focus();
      });
      tabs.append(b);
    }
    const legend = make("p", "legend");
    legend.append(make("i", "view"), "View", make("i", "html"), "HTML");
    const axis = make("div", "axis");
    axis.setAttribute("aria-hidden", "true");
    ["100", "1,000", "10,000", "100,000", "1 million"].forEach((t, n) => {
      const tick = make("span", "", t);
      tick.style.left = `${n * 25}%`;
      axis.append(tick);
    });
    const failed = bench.failed ?? [];
    const missing = failed.map((f) => short(f.page)).join(" and ");
    const file = isLive ? "results/live.json" : "site/public/samples/bench.json";
    const note = `Tokens per page, logarithmic scale, one token counted as four bytes. Source: ${bench.source}, ${file}.${
      missing ? ` ${missing} could not be fetched.` : ""
    }`;
    const plot = make("div", "plot");
    plot.append(legend, rows(bench), axis);
    root.replaceChildren(tabs, big, make("p", "", intro), plot, make("p", "source", note), table(bench));
  };
  show(live, true);

  const block = byId("title-block");
  for (const [label, value] of [
    ["Median page, HTML", `${count(Math.round(live.median_html_tokens))} tokens`],
    ["Median page, compiled", `${count(Math.round(live.median_graph_tokens))} tokens`],
    ["Live pages measured", String(live.pages.length)],
    ["Date", live.source.match(/\d{4}-\d\d-\d\d/)?.[0] ?? ""],
  ] as const) {
    const cell = make("div");
    cell.append(make("dt", "", label), make("dd", "", value));
    block.append(cell);
  }
}
