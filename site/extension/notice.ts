// The notice in the corner of the page. It lives in a closed shadow root, outside the body.

const STYLE = `
:host { all: initial; }
div { position: fixed; inset: auto 16px 16px auto; box-sizing: border-box; width: min(380px, calc(100vw - 32px));
  margin: 0; padding: 16px; border: 2px solid #47616e; background: #0b1117; color: #e6f1f5;
  font: 400 14px/1.5 ui-monospace, "JetBrains Mono", Menlo, Consolas, monospace; overflow-wrap: anywhere; }
div[data-kind="good"] { border-color: #5ce1e6; }
div[data-kind="stop"] { border: 2px dashed #ffb547; }
strong { display: block; font-size: 16px; }
[data-kind="good"] strong { color: #5ce1e6; }
[data-kind="stop"] strong { color: #ffb547; }
p { margin: 8px 0 0; }
button { margin: 12px 0 0; min-height: 40px; padding: 8px 16px; border: 1px solid #47616e; background: #06080b;
  color: #e6f1f5; font: inherit; cursor: pointer; }
button:focus-visible { outline: 2px solid #5ce1e6; outline-offset: 2px; }`;

let host: HTMLElement | undefined;
let root: ShadowRoot | undefined;

export function say(kind: "wait" | "good" | "stop", title: string, lines: string[], cancel?: () => void) {
  if (!host || !root) {
    host = document.createElement("aether-notice");
    root = host.attachShadow({ mode: "closed" });
  }
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(STYLE);
  root.adoptedStyleSheets = [sheet];
  const box = document.createElement("div");
  box.dataset.kind = kind;
  box.setAttribute("role", kind === "stop" ? "alert" : "status");
  const strong = document.createElement("strong");
  strong.textContent = title;
  box.append(strong);
  for (const line of lines.slice(0, 6)) {
    const p = document.createElement("p");
    p.textContent = line;
    box.append(p);
  }
  if (kind === "stop" || cancel) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = cancel ? "Take it back" : "Close";
    button.addEventListener("click", (e) => {
      e.stopPropagation();
      if (cancel) cancel();
      else host?.remove();
    });
    box.append(button);
  }
  root.replaceChildren(box);
  if (!host.isConnected) document.documentElement.append(host);
  // Above dialogs of the page.
  box.popover = "manual";
  box.showPopover();
  if (kind === "good") {
    const mine = box;
    setTimeout(() => mine.isConnected && host?.remove(), 6000);
  }
}
