import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";

test("the home page loads without console errors or failed requests", async ({ page }) => {
  const problems: string[] = [];
  page.on("console", (m) => m.type() === "error" && problems.push(m.text()));
  page.on("pageerror", (e) => problems.push(e.message));
  page.on("requestfailed", (r) => problems.push(r.url()));
  page.on("response", (r) => r.status() >= 400 && problems.push(`${r.status()} ${r.url()}`));
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  expect(problems).toEqual([]);
});

test("the title starts with the product name", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveTitle(/^Aether-DOM/);
});

test("the home page has no serious accessibility problems", async ({ page }) => {
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.filter((v) => v.impact === "serious" || v.impact === "critical")).toEqual([]);
});

test("reduced motion turns animation off", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-motion", "off");
});

const start = async (page: Page, path = "/") => {
  await page.goto(path);
  await expect(page.locator("html")).toHaveAttribute("data-ready", "true");
};

test("the playground outlines at least three regions of a sample", async ({ page }) => {
  await start(page);
  const sheet = page.frameLocator("#page");
  await expect(sheet.locator("[data-aether]").nth(2)).toBeVisible();
  await expect(sheet.locator('[data-aether="call"]').first()).toHaveAttribute(
    "data-label",
    /search\(query: string\)/,
  );
  await page.getByLabel("Page", { exact: true }).selectOption("login");
  await expect(sheet.locator('[data-label^="login("]')).toBeVisible();
});

test("the budget slider changes the token count and the count stays within it", async ({ page }) => {
  await start(page);
  const tokens = async () => Number((await page.locator("#tokens").textContent())?.replace(/\D/g, ""));
  const before = await tokens();
  expect(before).toBeLessThanOrEqual(500);
  await page.getByLabel("Token budget").fill("150");
  const after = await tokens();
  expect(after).toBeLessThan(before);
  expect(after).toBeLessThanOrEqual(150);
});

test("a marker opens the part that was left out", async ({ page }) => {
  await start(page);
  await page.getByLabel("Token budget").fill("200");
  const graph = page.getByRole("region", { name: "Intent graph" });
  const marker = graph.locator("[data-expand]").first();
  await marker.focus();
  await page.keyboard.press("Enter");
  await expect(graph.locator(".opened").first()).not.toBeEmpty();
  await expect(page.locator("#versus")).toContainText("more opened");
});

test("pasted HTML is compiled and cannot run or load anything", async ({ page }) => {
  await start(page);
  const outside: string[] = [];
  page.on("request", (r) => new URL(r.url()).hostname !== "localhost" && outside.push(r.url()));
  await page.getByRole("button", { name: "Paste HTML" }).click();
  await page
    .getByLabel("HTML source")
    .fill(
      '<body onload="top.hacked=1"><script>top.hacked=1</script><img src="https://evil.example/x.png" alt="Pic">' +
        '<link rel=stylesheet href="https://evil.example/x.css"><div style="background:url(https://evil.example/y)">hi</div>' +
        '<form action="https://evil.example"><input type=email name=email><button>Subscribe</button></form>',
    );
  await page.getByRole("button", { name: "Compile" }).click();
  await expect(page.frameLocator("#page").locator('[data-label^="subscribe("]')).toBeVisible();
  expect(await page.evaluate(() => "hacked" in window)).toBe(false);
  expect(outside).toEqual([]);
});

test("the chart switches between live and sample pages", async ({ page }) => {
  await start(page);
  const big = page.locator("#chart .big");
  const live = await big.textContent();
  await page.getByRole("button", { name: "Sample pages" }).click();
  await expect(big).not.toHaveText(live ?? "");
  await expect(page.locator(".rows li")).toHaveCount(30);
});

test("nothing is wider than a small phone", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await start(page);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
});

test("the contract check judges the two sample versions and follows edits", async ({ page }) => {
  await start(page);
  const verdict = page.locator("#verdict");
  await expect(verdict).toContainText("Fails: this needs version 2.0.0");
  await expect(verdict).toContainText("legacy_cart was removed");
  await expect(verdict).toContainText("Call search instead of search_v1.");
  await page.getByLabel("Version you want to publish").fill("2.0.0");
  await expect(verdict).toContainText("Passes: 2.0.0 is enough");
  await page.getByLabel("Version you want to publish").fill("two");
  await expect(verdict).toContainText("No verdict");
  await page.getByLabel("Version you want to publish").fill("1.1.0");
  await page.getByLabel("Your change").fill(await page.getByLabel("Published page").inputValue());
  await expect(verdict).toContainText("Passes: nothing changed");
});

test("the timeline shows five versions with their migrations", async ({ page }) => {
  await start(page);
  const timeline = page.locator("#timeline");
  await expect(timeline.locator("svg .moved")).toHaveCount(2);
  await expect(timeline.locator("li").first()).toContainText("2.0.0: Call search instead of search_v1.");
});

test("an approval survives a redesign and stops at a hidden change", async ({ page }) => {
  await start(page);
  const stamp = page.locator("#stamp");
  await expect(page.getByRole("button", { name: "Raise the price" })).toBeDisabled();
  await page.getByRole("button", { name: "Approve this order" }).click();
  await expect(stamp).toHaveAttribute("data-state", "holds");
  for (const [name, says] of [
    ["Raise the price", "£142.00"],
    ["Swap the hidden payee", "NK-2291"],
    ["Send it to another site", "pay.example.net"],
    ["Pre-tick an extra", "protection"],
    ["Add small print", "per month"],
    ["Swap the item", "Harbour lamp"],
  ] as const) {
    await page.getByRole("button", { name }).click();
    await expect(stamp).toHaveAttribute("data-state", "broken");
    await expect(stamp).toContainText(says);
  }
  for (const name of [
    "Rename every class",
    "Move the form",
    "Renew the form token",
    "Show an advert",
    "Recommend other items",
    "Tick a visitor counter",
  ]) {
    await page.getByRole("button", { name }).click();
    await expect(stamp).toHaveAttribute("data-state", "holds");
    await expect(stamp).toContainText("Still approved");
  }
});
