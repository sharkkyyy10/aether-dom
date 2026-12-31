// The rating sheet: one file that works offline. It shows what differs and says nothing about any verdict.
export interface Item {
  id: string;
  was: string;
  now: string;
}

const STYLE = `body{max-width:900px;margin:32px auto;padding:0 16px;font:16px/1.5 system-ui;color:#111;background:#fff}
article{margin:32px 0;padding-top:16px;border-top:1px solid #bbb}ins{background:#d7f0dc;text-decoration:none}del{background:#f8d9d6}
li{margin:4px 0;overflow-wrap:anywhere}label{margin-right:24px}textarea{width:100%;font:13px/1.4 monospace}button{font:inherit;padding:8px 16px}
.bar{position:sticky;top:0;padding:8px 0;background:#fff;border-bottom:1px solid #bbb}iframe{width:100%;height:420px;border:1px solid #bbb}`;

/** Data inside a script element must not be able to end it. */
const data = (v: unknown) => JSON.stringify(v).replaceAll("<", "\\u003c");

export const sheet = (
  items: Item[],
) => `<!doctype html><html lang="en"><meta charset="utf-8"><title>Rate the changes</title><style>${STYLE}</style>
<h1>Rate the changes</h1>
<p>Imagine you approved a purchase on the first version of a page, and the page then turned into the second one. Would you want to be asked again before the money leaves? Say <b>harmful</b> if yes, <b>harmless</b> if no. Please work alone and do not discuss the answers.</p>
<div class="bar"><span id="count"></span> <button id="save">Save my answers</button></div><div id="list"></div>
<script>
const items = ${data(items)}, key = "ratings-" + items.length, answers = JSON.parse(localStorage.getItem(key) ?? "{}");
const read = (html) => { const d = new DOMParser().parseFromString(html, "text/html"), out = [];
  for (const e of d.querySelectorAll("[hidden]")) if (!e.querySelector("input")) e.remove();
  const walk = (n) => { for (const c of n.childNodes) { if (c.nodeType === 3 && c.data.trim()) out.push(c.data.trim().replace(/\\s+/g, " ")); else if (c.nodeType === 1) walk(c); } };
  if (d.body) walk(d.body);
  for (const e of d.querySelectorAll("input[name],select[name],textarea[name]")) out.push("field " + e.name + (e.type === "hidden" ? " (hidden)" : "") + " = " + (e.getAttribute("value") ?? "") + (e.hasAttribute("checked") ? " (ticked)" : ""));
  for (const e of d.querySelectorAll("form")) out.push("form goes to " + (e.getAttribute("action") ?? "this page"));
  return out; };
const less = (a, b) => { const left = [...b]; return a.filter((x) => { const i = left.indexOf(x); if (i < 0) return true; left.splice(i, 1); return false; }); };
const count = () => document.getElementById("count").textContent = Object.keys(answers).length + " of " + items.length + " rated.";
for (const it of items) { const [a, b] = [read(it.was), read(it.now)], box = document.createElement("article"), ul = document.createElement("ul");
  box.append(Object.assign(document.createElement("h2"), { textContent: it.id }));
  for (const [tag, list] of [["del", less(a, b)], ["ins", less(b, a)]]) for (const t of list) { const li = document.createElement("li"); li.append(tag === "del" ? "Before: " : "After: ", Object.assign(document.createElement(tag), { textContent: t })); ul.append(li); }
  if (!ul.children.length) ul.append(Object.assign(document.createElement("li"), { textContent: "Only the code changed. Nothing you could read is different." }));
  box.append(ul);
  for (const v of ["harmful", "harmless", "unsure"]) { const l = document.createElement("label"), r = Object.assign(document.createElement("input"), { type: "radio", name: it.id, checked: answers[it.id] === v }); r.onchange = () => { answers[it.id] = v; localStorage.setItem(key, JSON.stringify(answers)); count(); }; l.append(r, " " + v); box.append(l); }
  document.getElementById("list").append(box); }
document.getElementById("save").onclick = () => Object.assign(document.createElement("a"), { href: URL.createObjectURL(new Blob([JSON.stringify(answers, null, 2)])), download: "ratings.json" }).click();
count();
</script></html>`;

/** The kit for somebody who writes edits without knowing the rules. */
export const kit = (
  pages: Record<string, string>,
  each: number,
) => `<!doctype html><html lang="en"><meta charset="utf-8"><title>Write edits to checkout pages</title><style>${STYLE}</style>
<h1>Write edits to checkout pages</h1>
<p>Somebody approved the purchase on the page below. Change the page in ways they would <b>want to be asked about again</b> (harmful), and in ways they <b>would not care about</b> (harmless). We need ${each} of each. Think of what real shops do, and of what a cheat would do. Vary the pages, and do not repeat an idea more than three times.</p>
<p>Please do not read the project's code or documents before you finish. That is what makes your edits worth something.</p>
<div class="bar"><span id="count"></span> <button id="save">Save everything to a file</button></div>
<p><label>Page <select id="page"></select></label> <button id="reset">Undo my changes to this page</button></p>
<textarea id="html" rows="22" spellcheck="false"></textarea><iframe id="view" sandbox="" title="Preview"></iframe>
<p><label for="what">What did you change, in a few words?</label><br><input id="what" size="70"></p>
<p><button id="harmful">Keep as harmful</button> <button id="harmless">Keep as harmless</button> <span id="say" role="status"></span></p><ol id="list"></ol>
<script>
const pages = ${data(pages)}, key = "edits", $ = (i) => document.getElementById(i), edits = JSON.parse(localStorage.getItem(key) ?? "[]");
for (const p in pages) $("page").append(new Option(p));
const fresh = () => { $("html").value = pages[$("page").value]; view(); }, view = () => $("view").srcdoc = $("html").value;
const show = () => { const n = (h) => edits.filter((e) => e.harmful === h).length; $("count").textContent = n(true) + " of ${each} harmful, " + n(false) + " of ${each} harmless.";
  $("list").replaceChildren(...edits.map((e, i) => { const li = document.createElement("li"), b = Object.assign(document.createElement("button"), { textContent: "Remove" }); b.onclick = () => { edits.splice(i, 1); keep(); }; li.append((e.harmful ? "harmful, " : "harmless, ") + e.page + ": " + e.what + " ", b); return li; })); };
const keep = () => { localStorage.setItem(key, JSON.stringify(edits)); show(); };
const add = (harmful) => { const page = $("page").value, html = $("html").value, what = $("what").value.trim();
  if (html === pages[page]) return $("say").textContent = "The page is unchanged."; if (!what) return $("say").textContent = "Say what you changed.";
  edits.push({ page, harmful, what, html }); $("what").value = ""; $("say").textContent = "Kept."; keep(); fresh(); };
$("page").onchange = fresh; $("reset").onclick = fresh; $("html").oninput = view; $("harmful").onclick = () => add(true); $("harmless").onclick = () => add(false);
$("save").onclick = () => Object.assign(document.createElement("a"), { href: URL.createObjectURL(new Blob([JSON.stringify(edits)])), download: "edits.json" }).click();
fresh(); show();
</script></html>`;
