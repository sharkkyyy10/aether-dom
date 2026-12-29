// Sends a form only while it still says what a person approved. See docs/seals.md.
//
// The check, the page's own submit handlers, a second check and the sending happen in one task.
// Nothing else on the page can run in between.

/** The page as HTML, with the current state of its controls and with invisible parts marked. */
export function snapshot(doc = document) {
  const copy = doc.documentElement.cloneNode(true);
  const all = (root) => root.querySelectorAll("body *");
  const live = all(doc);
  all(copy).forEach((twin, i) => {
    const el = live[i];
    const type = el.localName === "input" ? el.type : el.localName;
    if (type === "checkbox" || type === "radio") twin.toggleAttribute("checked", el.checked);
    else if (type === "option") twin.toggleAttribute("selected", el.selected);
    else if (type === "textarea") twin.textContent = el.value;
    else if (type === "password" || type === "file") twin.removeAttribute("value");
    else if (el.localName === "input") twin.setAttribute("value", el.value);
    const drawn = !["option", "optgroup", "script", "style", "template"].includes(type);
    if (drawn)
      twin.toggleAttribute(
        "hidden",
        !el.checkVisibility({ opacityProperty: true, visibilityProperty: true }),
      );
  });
  return `<!doctype html>${copy.outerHTML}`;
}

const now = () => Math.floor(Date.now() / 1000);
const stop = (refused) => ({ ok: false, refused, changes: [], sent: false });

/** Checks a seal against the page as it is at this moment. */
export function check(engine, seal, trusted) {
  return JSON.parse(engine.check_seal(JSON.stringify(seal), snapshot(), location.href, trusted, now(), true));
}

/** True when the browser would send exactly the approved values. */
function agrees(form, button, sends) {
  const line = (name, value) => JSON.stringify([name, value]);
  const held = new Map(sends.filter((s) => s.held).map((s) => [s.name, s.held]));
  const real = [...new FormData(form, button)].map(([k, v]) =>
    line(k, held.get(k) ?? String(v).replace(/\r\n?/g, "\n")),
  );
  const approved = sends.map((s) => line(s.name, s.held ?? (s.value ?? "").replace(/\r\n?/g, "\n")));
  return real.sort().join() === approved.sort().join();
}

const spent = new Set();

/**
 * Sends the approved form, or says why not. `spend(id)` marks an approval as used and returns false when
 * it was used before. The default forgets when the page is left, so keep a list outside the page.
 */
export function submit(engine, seal, trusted, spend = (id) => !spent.has(id) && spent.add(id)) {
  const first = check(engine, seal, trusted);
  if (!first.ok) return { ...first, sent: false };
  const [form, ...others] = document.querySelectorAll(first.at);
  if (!(form instanceof HTMLFormElement) || others.length > 0)
    return stop("the action is not a form that can be sent");
  const button = [...form.elements].find((e) => e.type === "submit" && !e.disabled) ?? null;
  if (!agrees(form, button, seal.terms.sends)) return stop("the form holds other values than the page shows");
  if (!form.checkValidity()) return stop("the form is not filled in correctly");
  if (!spend(seal.id)) return stop("the approval was used before");
  const event = new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter: button });
  // A page that handles the form itself has done so when this returns.
  if (!form.dispatchEvent(event)) return { ...first, sent: "by the page" };
  const last = check(engine, seal, trusted);
  if (!last.ok) return { ...last, sent: false };
  if (document.querySelector(last.at) !== form || !agrees(form, button, seal.terms.sends))
    return stop("the form changed while it was being sent");
  if (button?.name) {
    const value = Object.assign(document.createElement("input"), {
      type: "hidden",
      name: button.name,
      value: button.value,
    });
    form.append(value);
  }
  for (const key of ["action", "method", "enctype", "target"]) {
    const own = button?.getAttribute(`form${key}`);
    if (own) form.setAttribute(key, own);
  }
  HTMLFormElement.prototype.submit.call(form);
  return { ...last, sent: true };
}
