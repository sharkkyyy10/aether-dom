// Presses a button or sends a form only while the page still says what a person approved. See docs/seals.md.
//
// The check, the page's own handlers, a second check and the sending happen in one task.
// Nothing else on the page can run in between.

/**
 * The page as HTML, with the current state of its controls and with invisible parts marked.
 * `mark` is an element that gets the attribute data-aether-mark in the copy; the page itself is not touched.
 * @param {Document} doc
 * @param {Element | null} mark
 */
export function snapshot(doc = document, mark = null) {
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
    if (el === mark) twin.setAttribute("data-aether-mark", "");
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

/** The button that sends a form when somebody presses Enter. */
export const mainButton = (form) =>
  [...form.elements].find((e) => e.type === "submit" && !e.disabled) ?? null;

const valid = (form, button) => form.noValidate || button?.formNoValidate || form.checkValidity();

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
const once = (id) => !spent.has(id) && Boolean(spent.add(id));

/**
 * Sends the approved form, or says why not. `spend(id)` marks an approval as used and returns false when
 * it was used before. The default forgets when the page is left, so keep a list outside the page.
 */
export function submit(engine, seal, trusted, spend = once) {
  const first = check(engine, seal, trusted);
  if (!first.ok) return { ...first, sent: false };
  const [form, ...others] = document.querySelectorAll(first.at);
  if (!(form instanceof HTMLFormElement) || others.length > 0)
    return stop("the action is not a form that can be sent");
  const button = mainButton(form);
  if (!agrees(form, button, seal.terms.sends)) return stop("the form holds other values than the page shows");
  if (!valid(form, button)) return stop("the form is not filled in correctly");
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

/** Presses the approved button, or says why not. When that sends a form, `submit` checks it once more. */
export function press(engine, seal, trusted, button, spend = once) {
  const first = check(engine, seal, trusted);
  if (!first.ok) return { ...first, sent: false };
  const [at, ...others] = document.querySelectorAll(first.at);
  const form = at instanceof HTMLFormElement ? at : null;
  if (!at || others.length > 0 || !(form ? form.contains(button) || button.form === form : at === button))
    return stop("the button is not the one that was approved");
  if (form && button.type === "submit" && button !== mainButton(form))
    return stop("the form has another button than the approved one");
  if (form && !agrees(form, mainButton(form), seal.terms.sends))
    return stop("the form holds other values than the page shows");
  if (form && !valid(form, button)) return stop("the form is not filled in correctly");
  if (!spend(seal.id)) return stop("the approval was used before");
  let outcome = { ...first, sent: "by the page" };
  let sending = false;
  const take = (event) => {
    if (sending) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    sending = true;
    outcome =
      event.target === form ? submit(engine, seal, trusted, () => true) : stop("another form was sent");
    sending = false;
  };
  addEventListener("submit", take, true);
  try {
    button.click();
  } finally {
    removeEventListener("submit", take, true);
  }
  return outcome;
}

/** For a form that a script is about to send by itself: does it still hold the approved values? */
export function covers(engine, seal, trusted, form) {
  const verdict = check(engine, seal, trusted);
  if (!verdict.ok) return verdict;
  if (document.querySelector(verdict.at) !== form) return stop("another form was sent");
  return agrees(form, null, seal.terms.sends) || agrees(form, mainButton(form), seal.terms.sends)
    ? verdict
    : stop("the form holds other values than the page shows");
}
