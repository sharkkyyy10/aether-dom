// Runs before anything else on the page.
// 1. Applies the reduced-motion preference and refuses to run inside another site's frame.
(() => {
  const root = document.documentElement;
  const query = matchMedia("(prefers-reduced-motion: reduce)");
  const apply = () => {
    root.dataset.motion = query.matches ? "off" : "on";
  };
  apply();
  query.addEventListener("change", apply);
  if (window.top !== window.self) root.hidden = true;
})();

// 2. Right after a deploy, a page and its scripts can briefly come from different versions. The missing
//    script then arrives as an HTML page and nothing starts. Reload a few times, with a pause, until they match.
(() => {
  const KEY = "aether-dom:reloads";
  const retry = () => {
    try {
      const n = Number(sessionStorage.getItem(KEY) ?? 0);
      if (n >= 4) return;
      sessionStorage.setItem(KEY, String(n + 1));
      setTimeout(() => location.reload(), 500 * 2 ** n);
    } catch {
      // Without storage there is no way to count, and so no safe way to retry.
    }
  };
  addEventListener("error", (e) => e.target instanceof HTMLScriptElement && retry(), true);
  addEventListener("load", () => {
    setTimeout(() => {
      try {
        sessionStorage.removeItem(KEY);
      } catch {
        // Nothing was counted.
      }
    }, 10_000);
  });
})();
