import { draw } from "./blueprint.ts";
import type { Engine, Json, Page, Region } from "./engine.ts";
import { print } from "./json.ts";

const EXPAND_BUDGET = 300;
const MOST_BYTES = 5 * 1024 * 1024;

interface Sample {
  page: string;
  html: string;
}

export function byId<T extends HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`#${id} is missing`);
  return el as T;
}

export const count = (n: number) => n.toLocaleString("en-GB");

export function startPlayground(engine: Engine, samples: Sample[]): void {
  const select = byId<HTMLSelectElement>("sample");
  const slider = byId<HTMLInputElement>("budget");
  const json = byId("json");
  const paste = byId<HTMLFormElement>("paste");
  const toggle = byId("paste-toggle");
  const problem = byId("problem");
  let page: Page | undefined;
  let source = 0;
  let view = 0;
  let opened = 0;

  const showCount = () => {
    byId("tokens").textContent = count(view);
    const extra = opened > 0 ? ` and ${count(opened)} more opened` : "";
    byId("versus").textContent = `of ${count(source)} in the HTML${extra}`;
  };

  const show = () => {
    if (!page) return;
    const budget = Number(slider.value);
    byId("budget-value").textContent = count(budget);
    const text = page.view(budget);
    view = engine.estimate_tokens(text);
    opened = 0;
    json.replaceChildren(print(JSON.parse(text) as Json));
    showCount();
  };

  const compile = (html: string, url: string) => {
    problem.textContent = "";
    if (new Blob([html]).size > MOST_BYTES) {
      problem.textContent = "That is more than 5 MB. Try a smaller page.";
      return;
    }
    const start = performance.now();
    page?.free();
    page = new engine.Page(html, url);
    const took = performance.now() - start;
    source = engine.estimate_tokens(html);
    const { srcdoc, shown } = draw(
      html,
      JSON.parse(page.regions()) as Region[],
      document.documentElement.dataset.motion === "on",
    );
    byId<HTMLIFrameElement>("page").srcdoc = srcdoc;
    byId("page-note").textContent =
      `${shown} ${shown === 1 ? "region" : "regions"} outlined. Compiled in ${took < 10 ? took.toFixed(1) : Math.round(took)} ms.`;
    show();
  };

  for (const { page: name } of samples) select.add(new Option(name.replaceAll("-", " "), name));
  const choose = () => {
    const sample = samples.find((s) => s.page === select.value);
    if (sample) compile(sample.html, `https://fixtures.example/${sample.page}`);
  };
  select.value = "shop-category";
  select.addEventListener("change", choose);
  slider.addEventListener("input", show);
  toggle.addEventListener("click", () => {
    paste.hidden = !paste.hidden;
    toggle.setAttribute("aria-expanded", String(!paste.hidden));
    if (!paste.hidden) byId("paste-html").focus();
  });
  paste.addEventListener("submit", (e) => {
    e.preventDefault();
    const html = byId<HTMLTextAreaElement>("paste-html").value;
    if (html.trim()) compile(html, "");
    else problem.textContent = "Paste the HTML of a page first.";
  });
  json.addEventListener("click", (e) => {
    const marker = (e.target as Element).closest<HTMLElement>("[data-expand]");
    if (!marker || !page) return;
    if (marker.getAttribute("aria-expanded") === "true") return;
    const text = page.expand(marker.dataset.expand ?? "", EXPAND_BUDGET);
    if (text === undefined) return;
    const part = document.createElement("div");
    part.className = "opened";
    part.append(print(JSON.parse(text) as Json));
    marker.after(part);
    marker.setAttribute("aria-expanded", "true");
    opened += engine.estimate_tokens(text);
    showCount();
  });
  choose();
}
