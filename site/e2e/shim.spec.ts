import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

const root = new URL("../../", import.meta.url);
const html = readFileSync(new URL("fixtures/versions/3.0.0.html", root), "utf8");
const contract = readFileSync(
  new URL("site/public/samples/northkiln/.well-known/agent-contract.json", root),
  "utf8",
);

test("an old tool name fills in the new form", async ({ page }) => {
  await page.addInitScript(() => {
    const tools: Record<string, { execute: (input: object) => unknown }> = {};
    const api = {
      registerTool: (t: { name: string; execute: (input: object) => unknown }) => {
        tools[t.name] = t;
      },
    };
    Object.assign(window, { tools });
    for (const [holder, key] of [
      [window, "toolManager"],
      [document, "modelContext"],
    ] as const) {
      Object.defineProperty(holder, key, { value: undefined, configurable: true });
    }
    Object.defineProperty(navigator, "modelContext", { value: api, configurable: true });
  });
  await page.route("**/old-shop/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    return path.endsWith("agent-contract.json")
      ? route.fulfill({ contentType: "application/json", body: contract })
      : route.fulfill({
          contentType: "text/html",
          body: `<script src="/aether-shim.js" data-contract="/old-shop/agent-contract.json"></script>${html}`,
        });
  });
  await page.goto("/old-shop/");
  await page.waitForFunction(() => "search_v1" in (window as unknown as { tools: object }).tools);
  const said = await page.evaluate(() =>
    (
      window as unknown as { tools: Record<string, { execute: (i: object) => unknown }> }
    ).tools.search_v1?.execute({ q: "blue mug" }),
  );
  expect(said).toContain("Ask the visitor");
  await expect(page.locator("input[name=query]")).toHaveValue("blue mug");
  await expect(page.getByRole("button", { name: "Search" })).toBeFocused();
});
