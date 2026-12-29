import before from "../../fixtures/versions/1.1.0.html?raw";
import after from "../../fixtures/versions/2.0.0.html?raw";
import type { Engine } from "./engine.ts";
import { byId } from "./playground.ts";

export interface Migrations {
  rename: Record<string, string>;
  param_map: Record<string, Record<string, string>>;
  removed: string[];
}

interface Report {
  ok: boolean;
  from: string;
  to: string;
  next: string;
  changes: { level: string; tool: string; param?: string; what: string }[];
  migrations: Migrations;
}

export function advice({ rename, param_map }: Migrations): string[] {
  return [
    ...Object.entries(rename).map(([old, now]) => `Call ${now} instead of ${old}.`),
    ...Object.entries(param_map).flatMap(([tool, map]) =>
      Object.entries(map).map(([old, now]) => `In ${tool}, ${old} is now called ${now}.`),
    ),
  ];
}

/** Only the part a visitor edits: the forms. */
const forms = (html: string) => html.slice(html.indexOf("<form")).trim();

export function startContract(engine: Engine): void {
  const oldPage = byId<HTMLTextAreaElement>("old-page");
  const newPage = byId<HTMLTextAreaElement>("new-page");
  const version = byId<HTMLInputElement>("new-version");
  const verdict = byId("verdict");
  oldPage.value = forms(before);
  newPage.value = forms(after);

  const line = (tag: string, text: string, className = "") => {
    const node = document.createElement(tag);
    node.textContent = text;
    node.className = className;
    return node;
  };

  const check = () => {
    let report: Report;
    try {
      report = JSON.parse(engine.compare_pages(oldPage.value, "1.1.0", newPage.value, version.value.trim()));
    } catch (e) {
      verdict.dataset.ok = "false";
      verdict.replaceChildren(line("h3", "No verdict"), line("p", `${e}.`));
      return;
    }
    verdict.dataset.ok = String(report.ok);
    const list = document.createElement("ul");
    for (const c of report.changes) {
      const item = document.createElement("li");
      item.append(
        line("span", c.level, c.level),
        line("span", `${c.tool}${c.param ? `.${c.param}` : ""} ${c.what}`),
      );
      list.append(item);
    }
    const title = report.ok
      ? report.changes.length === 0
        ? "Passes: nothing changed for agents"
        : `Passes: ${report.to} is enough for these changes`
      : `Fails: this needs version ${report.next}`;
    const help = __MOONSHOT__ ? advice(report.migrations) : [];
    verdict.replaceChildren(line("h3", title), list);
    if (help.length > 0) verdict.append(line("p", `For agents: ${help.join(" ")}`));
  };

  for (const field of [oldPage, newPage, version]) field.addEventListener("input", check);
  check();
}
