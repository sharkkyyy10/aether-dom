// The three published ways to tie an approval to an action, written down from their papers, for comparison.
// Runs in a world of its own, like browser instrumentation. Doubts are settled in favour of the other method.

/**
 * Atomicity for Agents (arXiv 2603.00476, section 5): stop when any watched node, text, attribute or element
 * size has changed since the page was observed. Values set by scripts are not mutations and are not watched.
 */
export function watchPage() {
  const seen = [];
  const attributeFilter = [
    "id",
    "class",
    "href",
    "disabled",
    "hidden",
    "style",
    "src",
    "action",
    "formaction",
  ];
  const aria = [
    "aria-hidden",
    "aria-disabled",
    "aria-expanded",
    "aria-label",
    "aria-checked",
    "aria-selected",
  ];
  const mutations = new MutationObserver((r) => seen.push(...r));
  const options = {
    childList: true,
    characterData: true,
    subtree: true,
    attributeFilter: [...attributeFilter, ...aria],
  };
  mutations.observe(document, options);
  const first = new Set();
  const sizes = new ResizeObserver((all) => {
    // The first report of an element is its size at the start.
    for (const e of all) first.has(e.target) ? seen.push(e) : first.add(e.target);
  });
  for (const e of document.querySelectorAll("body *")) sizes.observe(e);
  return () => seen.length + mutations.takeRecords().length === 0;
}

/** What a request says, whoever made it. */
export function call({ method, url, body }) {
  return { method: method.toUpperCase(), url, fields: [...new URLSearchParams(body)] };
}

/** What the form would send now. */
export function callOf(form, button) {
  const body = new URLSearchParams(new FormData(form, button)).toString();
  const url = button?.hasAttribute("formaction") ? button.formAction : form.action;
  return call({ method: form.method, url, body });
}

/** Execution-Bound Authorization (arXiv 2612.00103): the digest of one exact call, checked at a gateway. */
export const exactCall = (c) =>
  JSON.stringify([c.method, c.url, c.fields.map((f) => JSON.stringify(f)).sort()]);

/**
 * Verifiable Action Card (arXiv 2609.18411, algorithm 1 and section 4.5): host, recipient and amount, compared
 * with the outgoing request after normalising. The paper keeps the last matching field; all of them are kept here.
 */
export function card(c) {
  const fields = c.fields.map(([k, v]) => [k.toLowerCase(), v.trim().toLowerCase()]);
  const has = (k, keys) => k.split(/[^a-z]+/).some((w) => keys.includes(w));
  const people = ["to", "email", "iban", "address", "payee", "recipient"];
  const sums = ["amount", "price", "total", "qty", "quantity"];
  return JSON.stringify({
    commit: c.method === "POST",
    host: new URL(c.url).host,
    recipient: fields
      .filter(([k, v]) => has(k, people) || /^\S+@\S+\.\S+$/.test(v))
      .map(([, v]) => v)
      .sort(),
    amount: fields
      .filter(([k]) => has(k, sums))
      .map(([, v]) => v.replace(/\D/g, ""))
      .sort(),
  });
}
