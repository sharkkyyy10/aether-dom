// Prints a view as indented JSON. Markers become buttons that open the part they stand for.
import type { Json } from "./engine.ts";

const WIDTH = 64;

const el = (tag: string, className: string, text = ""): HTMLElement => {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
};

function button(id: string, text: string): HTMLElement {
  const b = el("button", "more", text);
  b.setAttribute("type", "button");
  b.dataset.expand = id;
  return b;
}

function scalar(key: string, value: Json): Node {
  const text = JSON.stringify(value);
  if (key === "expand" && typeof value === "string") return button(value, text);
  // `filter(price_max?: number)` stands for a function whose steps did not fit.
  if (key === "sig" && typeof value === "string") return button(value.slice(0, value.indexOf("(")), text);
  if (key === "fn") return el("span", "call", text);
  return el("span", typeof value === "string" ? "text" : "value", text);
}

export function print(value: Json, indent = 0, key = ""): Node {
  if (value === null || typeof value !== "object") return scalar(key, value);
  const out = document.createDocumentFragment();
  const list = Array.isArray(value);
  const entries: [string, Json][] = list ? value.map((v) => [key, v]) : Object.entries(value);
  const [open, close] = list ? "[]" : "{}";
  if (entries.length === 0) {
    out.append(`${open}${close}`);
    return out;
  }
  const flat = JSON.stringify(value).length + indent * 2 <= WIDTH;
  const line = (depth: number) => (flat ? "" : `\n${"  ".repeat(depth)}`);
  out.append(open ?? "");
  entries.forEach(([k, v], n) => {
    out.append(n === 0 ? line(indent + 1) : flat ? ", " : `,${line(indent + 1)}`);
    if (!list) out.append(el("span", "key", JSON.stringify(k)), ": ");
    out.append(print(v, indent + 1, k));
  });
  out.append(line(indent), close ?? "");
  return out;
}
