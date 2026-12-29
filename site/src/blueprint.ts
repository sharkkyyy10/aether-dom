// Redraws a page as a blueprint with its detected regions outlined. The result goes into a sandboxed frame.
import type { Region } from "./engine.ts";

const CALLABLE = new Set([
  "search",
  "login",
  "signup",
  "add_to_cart",
  "filter",
  "form_generic",
  "action",
  "paginate",
]);
const DROPPED =
  "script,style,link,meta,base,iframe,frame,object,embed,noscript,template,svg,video,audio,source,[hidden],[aria-hidden=true]";
/** Attributes that load something, style something or go somewhere. */
const KEPT = new Set(["type", "value", "placeholder", "checked", "selected", "colspan", "rowspan", "alt"]);

const STYLE = `
:root { color-scheme: dark; }
* { box-sizing: border-box; }
body { margin: 0; padding: 36px 20px 64px; color: #a9bcc6; background: #06080b;
  background-image: linear-gradient(#5ce1e60d 1px, transparent 1px), linear-gradient(90deg, #5ce1e60d 1px, transparent 1px);
  background-size: 24px 24px; font: 13px/1.6 ui-monospace, monospace; }
h1, h2, h3, h4 { color: #e6f1f5; line-height: 1.3; margin: 1em 0 .5em; font-weight: 600; }
h1 { font-size: 20px; } h2 { font-size: 16px; } h3, h4 { font-size: 14px; }
a { color: #a9bcc6; text-decoration: underline; text-decoration-color: #5ce1e666; }
ul, ol { padding-left: 20px; } nav ul, nav ol { display: flex; flex-wrap: wrap; gap: 4px 16px; list-style: none; padding: 0; margin: 0; }
input, select, textarea, button { font: inherit; color: #e6f1f5; background: #0b1117; border: 1px solid #3b5561;
  border-radius: 0; padding: 4px 8px; max-width: 100%; }
button, [role=button], input[type=submit] { border-color: #ffb547; }
table { border-collapse: collapse; max-width: 100%; } td, th { border: 1px solid #24353e; padding: 4px 8px; text-align: left; }
fieldset { border: 1px solid #24353e; } pre { overflow-x: auto; }
li { margin: 6px 0; } .picture { display: inline-block; margin: 0 12px 0 0; border: 1px dashed #3b5561; padding: 12px; color: #7f97a3; }
[data-aether] { position: relative; outline: 1px solid #5ce1e6; outline-offset: 5px; margin-top: 32px; margin-bottom: 14px;
  box-shadow: 0 0 22px #5ce1e626; }
[data-aether=call] { outline-color: #ffb547; box-shadow: 0 0 22px #ffb54726; }
[data-aether]::before { content: attr(data-label); position: absolute; left: -5px; bottom: calc(100% + 5px); max-width: calc(100% + 10px);
  min-width: 0; padding: 0 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #06080b; background: #5ce1e6;
  font: 600 11px/18px ui-monospace, monospace; }
[data-aether=call]::before { background: #ffb547; }
button[data-aether]::before, a[data-aether]::before, span[data-aether]::before, p[data-aether]::before { max-width: none; }
.draw [data-aether] { animation: draw .5s ease-out both; }
@keyframes draw { from { outline-color: transparent; box-shadow: none; outline-offset: 14px; } }
`;

export interface Drawing {
  srcdoc: string;
  /** Regions that have an outline. */
  shown: number;
}

export function draw(html: string, regions: Region[], animate: boolean): Drawing {
  const doc = new DOMParser().parseFromString(html, "text/html");
  // Regions that share an element, such as a product list and its cart buttons, share one outline.
  const marks = new Map<Element, { call: boolean; labels: string[] }>();
  for (const region of regions) {
    const el = doc.querySelector(region.at);
    if (!el || el === doc.body || el === doc.documentElement) continue;
    const mark = marks.get(el) ?? { call: false, labels: [] };
    const call = CALLABLE.has(region.kind);
    mark.call ||= call;
    mark.labels.push(...(call && region.functions.length > 0 ? region.functions : [region.kind]));
    marks.set(el, mark);
  }
  for (const el of doc.querySelectorAll(DROPPED)) el.remove();
  for (const el of doc.querySelectorAll("*")) {
    for (const { name } of [...el.attributes]) if (!KEPT.has(name)) el.removeAttribute(name);
  }
  let shown = 0;
  for (const [el, { call, labels }] of marks) {
    if (!el.isConnected) continue;
    shown += 1;
    el.setAttribute("data-aether", call ? "call" : "read");
    el.setAttribute("data-label", labels.join("  "));
  }
  for (const img of doc.querySelectorAll("img")) {
    const box = doc.createElement("span");
    box.className = "picture";
    box.textContent = img.alt || "image";
    for (const key of ["data-aether", "data-label"]) {
      const value = img.getAttribute(key);
      if (value !== null) box.setAttribute(key, value);
    }
    img.replaceWith(box);
  }
  doc.body.setAttribute("inert", "");
  if (animate) doc.body.className = "draw";
  const style = doc.createElement("style");
  style.textContent = STYLE;
  doc.head.append(style);
  return { srcdoc: `<!doctype html>${doc.documentElement.outerHTML}`, shown };
}
