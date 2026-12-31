// Presses a button or sends a form only while the page still says what a person approved. See docs/seals.md.
//
// The check, the page's own handlers, a second check and the sending happen in one task.
// Nothing else on the page can run in between.

/** Smaller text than this many pixels cannot be read. */
const TINY = 6;
/** A drawing or a picture of this size in square pixels can hold a sentence. */
const LARGE = 5000;
const LETTERS = /[\p{L}\p{N}]{2}|\p{Sc}/u;
const NOTICE = "aether-notice";
/**
 * Copies are made in a document of their own. In the page's document a copy would run the constructors of its
 * custom elements, in the middle of a check, and load its pictures again.
 */
const inert = document.implementation.createHTMLDocument("");

/** The shadow root of an element, also a closed one when an extension asks. */
function shadow(el) {
  if (el.shadowRoot) return el.shadowRoot;
  if (!el.localName.includes("-") && el.localName !== "div") return null;
  return globalThis.chrome?.dom?.openOrClosedShadowRoot?.(el) ?? null;
}

/** Text that a style sheet puts before or after an element. */
function painted(el, where) {
  const { content } = getComputedStyle(el, where);
  if (!content?.includes('"')) return "";
  const text = [...content.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]).join(" ");
  return LETTERS.test(text) ? text : "";
}

const solid = (el) => {
  const { backgroundColor, backgroundImage, opacity } = getComputedStyle(el);
  const seeThrough = backgroundColor === "transparent" || /, 0\)$/.test(backgroundColor);
  return (
    Number(opacity) > 0.1 && (!seeThrough || backgroundImage !== "none" || el.matches("img, video, canvas"))
  );
};

/** True when something else is drawn over the middle of the element's text. */
function covered(el) {
  const range = document.createRange();
  range.selectNodeContents(el);
  const { left, top, width, height } = range.getBoundingClientRect();
  if (width === 0 || height === 0) return false;
  for (const over of document.elementsFromPoint(left + width / 2, top + height / 2)) {
    if (over.localName === NOTICE) continue;
    if (el.contains(over) || over.contains(el)) return false;
    if (solid(over)) return true;
  }
  return false;
}

const word = (text) => Object.assign(document.createElement("p"), { textContent: text });

const parts = (from) =>
  [...from.childNodes]
    .filter((n) => n.localName !== "style" && n.localName !== "script")
    .map((n) => (n.nodeType === Node.ELEMENT_NODE ? copyOf(n) : n.cloneNode()));

/** What a visitor sees although it is not in the HTML: shadow roots, frames, drawings. */
function drawn(el) {
  const root = shadow(el);
  if (root) return parts(root);
  if (el.localName === "svg") {
    const text = [...el.querySelectorAll("text")].map((t) => t.textContent.trim()).join(" ");
    return LETTERS.test(text) ? [word(text)] : [];
  }
  if (!el.closest("main, [role=main], dialog, [role=dialog], form")) return [];
  if (el.localName === "iframe") {
    let inside;
    try {
      inside = el.contentDocument?.body;
    } catch {
      // Another site's frame.
    }
    if (inside) return parts(inside);
    const from = el.src ? new URL(el.src, location.href).host : "nowhere";
    return [word(`A frame shows content from ${from} that cannot be read here.`)];
  }
  const { width, height } = el.getBoundingClientRect();
  if (width * height < LARGE) return [];
  if (el.localName === "canvas") return [word("A drawing shows something that cannot be read here.")];
  if (el.localName === "img" && !el.hasAttribute("alt"))
    return [word("A picture without a description shows something that cannot be read here.")];
  return [];
}

/** Writes what is seen now into a copy of an element that the document shows. */
function settle(el, twin, mark) {
  const type = el.localName === "input" ? el.type : el.localName;
  if (type === "checkbox" || type === "radio") twin.toggleAttribute("checked", el.checked);
  else if (type === "option") twin.toggleAttribute("selected", el.selected);
  else if (type === "textarea") twin.textContent = el.value;
  else if (type === "password" || type === "file") twin.removeAttribute("value");
  else if (el.localName === "input") twin.setAttribute("value", el.value);
  if (el === mark) twin.setAttribute("data-aether-mark", "");
  if (["option", "optgroup", "script", "style", "template"].includes(type)) return;
  if (el.namespaceURI !== "http://www.w3.org/1999/xhtml" && type !== "svg") return;
  let seen = el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  if (seen) {
    const text = [...el.childNodes].some((n) => n.nodeType === 3 && LETTERS.test(n.data));
    if (text && (Number.parseFloat(getComputedStyle(el).fontSize) < TINY || covered(el))) seen = false;
    const [before, after] = [painted(el, "::before"), painted(el, "::after")];
    if (before) twin.prepend(` ${before} `);
    if (after) twin.append(` ${after} `);
    const extra = drawn(el);
    if (extra.length > 0 && ["svg", "iframe", "canvas", "img"].includes(type)) twin.after(...extra);
    else twin.append(...extra);
  }
  twin.toggleAttribute("hidden", !seen);
}

/** Copies an element with everything in it, as it is seen now. */
function copyOf(el, mark = null) {
  const twin = inert.importNode(el, true);
  const live = [el, ...el.querySelectorAll("*")];
  const twins = [twin, ...twin.querySelectorAll("*")];
  live.forEach((e, i) => {
    settle(e, twins[i], mark);
  });
  return twin;
}

/**
 * The page as HTML, with the current state of its controls. Parts that cannot be seen are marked as hidden, and
 * text that is drawn in other ways than HTML is written out. The page itself is not touched.
 * `mark` is an element that gets the attribute data-aether-mark in the copy.
 * @param {Document} doc
 * @param {Element | null} mark
 */
export function snapshot(doc = document, mark = null) {
  const copy = inert.importNode(doc.documentElement, false);
  if (doc.documentElement === mark) copy.setAttribute("data-aether-mark", "");
  for (const child of doc.documentElement.children)
    if (child.localName === "body") {
      const body = copyOf(child, mark);
      body.removeAttribute("hidden");
      copy.append(body);
    } else if (child.localName !== NOTICE) copy.append(inert.importNode(child, true));
  return `<!doctype html>${copy.outerHTML}`;
}

const now = () => Math.floor(Date.now() / 1000);
const stop = (refused) => ({ ok: false, refused, changes: [], sent: false });

/**
 * Checks a seal against the page as it is at this moment. An approval is given and used on one loaded page, where
 * a token that stands for a basket or an order has no reason to change. Pass `reloaded` when the page was loaded
 * again in between: a new token is then only reported.
 */
export function check(engine, seal, trusted, reloaded = false) {
  const html = snapshot();
  const verdict = JSON.parse(
    engine.check_seal(JSON.stringify(seal), html, location.href, trusted, now(), true),
  );
  if (!verdict.ok || reloaded) return verdict;
  const swapped = verdict.changes.filter((c) => c.what.startsWith("token "));
  if (swapped.length === 0) return verdict;
  for (const c of swapped) c.weight = "break";
  return { ...verdict, ok: false };
}

/** The button that sends a form when somebody presses Enter. */
export const mainButton = (form) =>
  [...form.elements].find((e) => e.type === "submit" && !e.disabled) ?? null;

const valid = (form, button) => form.noValidate || button?.formNoValidate || form.checkValidity();

/** Fields that a bot check fills in at the last moment, and that only the bot check reads. */
const BOT_CHECKS = ["g-recaptcha-response", "h-captcha-response", "cf-turnstile-response"];

/** What the form holds. This runs the page's formdata handlers, so call it before a check and not after. */
const valuesOf = (form, button) => [...new FormData(form, button)];

/** True when these are exactly the approved values. */
function agrees(form, values, sends) {
  const line = (name, value) => JSON.stringify([name, value.replace(/\r\n?/g, "\n")]);
  const held = new Map(sends.filter((s) => s.held).map((s) => [s.name, s.held]));
  // The value of a token or a password is not in the approval, so it has to come from the field that was checked.
  const typed = (name, value) =>
    typeof value !== "string" || [...form.elements].some((e) => e.name === name && e.value === value);
  const real = values
    .filter(([k]) => !BOT_CHECKS.includes(k))
    .map(([k, v]) => line(k, held.has(k) && typed(k, v) ? held.get(k) : String(v)));
  const approved = sends
    .filter((s) => !BOT_CHECKS.includes(s.name))
    .map((s) => line(s.name, s.held ?? s.value ?? ""));
  return real.sort().join() === approved.sort().join();
}

/**
 * Sends the compared values, in a form that the page cannot reach. Sending the page's own form would ask its
 * formdata handlers again, and they could answer something else this time.
 */
function deliver(form, button, values) {
  const attribute = (el, name) => Element.prototype.getAttribute.call(el, name);
  const carrier = document.createElement("form");
  for (const key of ["action", "method", "enctype", "target"]) {
    const own = (button && attribute(button, `form${key}`)) || attribute(form, key);
    if (own) carrier.setAttribute(key, own);
  }
  for (const key of ["accept-charset", "rel"]) {
    const own = attribute(form, key);
    if (own) carrier.setAttribute(key, own);
  }
  for (const [name, value] of values) {
    const field = Object.assign(document.createElement("input"), { name });
    if (typeof value === "string") {
      field.type = "hidden";
      field.value = value;
    } else {
      field.type = "file";
      const files = new DataTransfer();
      if (value.name || value.size > 0) files.items.add(value);
      field.files = files.files;
    }
    carrier.append(field);
  }
  // Events of a form inside a closed shadow root do not reach the page.
  if (carrier.method === "dialog") return HTMLFormElement.prototype.submit.call(form); // Leaves nothing.
  const host = document.createElement("div");
  host.hidden = true;
  host.attachShadow({ mode: "closed" }).append(carrier);
  document.body.append(host);
  HTMLFormElement.prototype.submit.call(carrier);
  host.remove();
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
  if (!agrees(form, valuesOf(form, button), seal.terms.sends))
    return stop("the form holds other values than the page shows");
  if (!valid(form, button)) return stop("the form is not filled in correctly");
  if (!spend(seal.id)) return stop("the approval was used before");
  const event = new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter: button });
  // A page that handles the form itself has done so when this returns.
  if (!form.dispatchEvent(event)) return { ...first, sent: "by the page" };
  // From here on no code of the page runs: its last word is the list of values.
  const values = valuesOf(form, button);
  const last = check(engine, seal, trusted);
  if (!last.ok) return { ...last, sent: false };
  if (document.querySelector(last.at) !== form || !agrees(form, values, seal.terms.sends))
    return stop("the form changed while it was being sent");
  deliver(form, button, values);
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
  if (form && !agrees(form, valuesOf(form, mainButton(form)), seal.terms.sends))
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

/** Sends a form that a script wanted to send by itself, if it still holds the approved values. */
export function release(engine, seal, trusted, form) {
  const values = valuesOf(form, null);
  const verdict = check(engine, seal, trusted);
  if (!verdict.ok) return { ...verdict, sent: false };
  if (document.querySelector(verdict.at) !== form) return stop("another form was sent");
  const button = mainButton(form);
  // A script sends a form without a button. That leaves out the button's own value, which is no harm.
  const pressed = button?.name ? [...values, [button.name, button.value]] : values;
  if (!agrees(form, values, seal.terms.sends) && !agrees(form, pressed, seal.terms.sends))
    return stop("the form holds other values than the page shows");
  deliver(form, null, values);
  return { ...verdict, sent: true };
}
