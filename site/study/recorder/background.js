// One press saves one page to Downloads/aether-study. There is no other way to start it and no request leaves.

/** Runs in the open tab. guard.js has to be loaded before. */
async function capture(guardUrl) {
  const { snapshot } = await import(guardUrl);
  const doc = new DOMParser().parseFromString(snapshot(), "text/html");
  const secret = /card.?(num|no)|cc.?num|cvc|cvv|security.?code|password|otp/i;
  for (const e of doc.querySelectorAll("input")) {
    const names = `${e.name} ${e.id} ${e.getAttribute("autocomplete") ?? ""}`;
    if (secret.test(names) || /\bcc-/.test(names)) e.removeAttribute("value");
  }
  for (const e of doc.querySelectorAll("script, style, noscript")) e.remove();
  return { url: location.href, html: `<!doctype html>${doc.documentElement.outerHTML}` };
}

chrome.action.onClicked.addListener(async (tab) => {
  const say = (text, color) => {
    chrome.action.setBadgeBackgroundColor({ color });
    chrome.action.setBadgeText({ text, tabId: tab.id });
  };
  try {
    const [{ result }] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: capture,
      args: [chrome.runtime.getURL("guard.js")],
    });
    const at = new Date().toISOString();
    const file = JSON.stringify({ at, ...result });
    const host = new URL(result.url).hostname.replace(/[^a-z0-9.-]/gi, "_");
    await chrome.downloads.download({
      url: `data:application/json;charset=utf-8,${encodeURIComponent(file)}`,
      filename: `aether-study/${host}/${at.replaceAll(":", "-")}.json`,
    });
    say("ok", "#1d7a46");
  } catch (e) {
    console.error(e);
    say("!", "#b3261e");
  }
});
