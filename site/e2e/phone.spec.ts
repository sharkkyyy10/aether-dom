import AxeBuilder from "@axe-core/playwright";
import { devices, expect, type Page, test } from "@playwright/test";

test.use({ actionTimeout: 10_000 });

const home = async (page: Page) => {
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-ready", "true");
};

test("a phone approves the order of the demo", async ({ page, browser }) => {
  await home(page);
  await page.getByRole("button", { name: "Approve it on my phone" }).click();
  await expect(page.getByRole("img", { name: /^QR code/ })).toBeVisible();
  const link = await page.getByRole("link", { name: "Open it in another tab" }).getAttribute("href");
  const context = await browser.newContext({ ...devices["Pixel 7"] });
  const phone = await context.newPage();
  const problems: string[] = [];
  phone.on("console", (m) => ["error", "warning"].includes(m.type()) && problems.push(m.text()));
  await phone.goto(link ?? "");
  // The secret does not stay in the address bar.
  await expect.poll(() => new URL(phone.url()).hash).toBe("");
  await expect(page.locator("#phone strong")).toHaveText((await phone.locator(".code").textContent()) ?? "");
  await page.getByRole("button", { name: "The codes match" }).click();
  await expect(phone.locator(".money")).toHaveText("£142.00");
  await expect(phone.locator("p.warn")).toContainText("£129.00");
  const { violations } = await new AxeBuilder({ page: phone }).analyze();
  expect(violations.filter((v) => v.impact === "serious" || v.impact === "critical")).toEqual([]);
  expect(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await phone.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await phone.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator("#phone")).toContainText("Signed by your phone");
  await expect(page.locator("#stamp-title")).toHaveText("Approved");
  await page.getByRole("button", { name: "Swap the hidden payee" }).click();
  await expect(page.locator("#stamp-title")).toHaveText("Stopped");
  expect(problems).toEqual([]);
  await context.close();
});

test("a long slip can only be approved after it was read to the end", async ({ page, browser }) => {
  await home(page);
  await page.getByRole("button", { name: "Approve it on my phone" }).click();
  const link = await page.getByRole("link", { name: "Open it in another tab" }).getAttribute("href");
  const context = await browser.newContext({ viewport: { width: 360, height: 420 } });
  const phone = await context.newPage();
  await phone.goto(link ?? "");
  await page.getByRole("button", { name: "The codes match" }).click();
  const yes = phone.getByRole("button", { name: "Approve", exact: true });
  await expect(yes).toBeDisabled();
  await phone.waitForTimeout(1200);
  await expect(yes).toBeDisabled();
  await phone.getByText("That is everything").scrollIntoViewIfNeeded();
  await phone.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await expect(yes).toBeEnabled();
  await phone.getByRole("button", { name: "Decline" }).click();
  await expect(page.locator("#phone")).toContainText("Nothing was signed");
  await context.close();
});

test("the demo compares prices and receipts", async ({ page }) => {
  await home(page);
  await page.getByRole("button", { name: "Approve this order" }).click();
  const title = page.locator("#stamp-title");
  for (const [press, says] of [
    ["Ask as a stranger", "Others pay less"],
    ["Receipt for £142.00", "Confirmed"],
    ["Receipt for £162.00", "Not what you approved"],
    ["Receipt with a monthly plan", "Not what you approved"],
  ] as const) {
    await page.getByRole("button", { name: press }).click();
    await expect(title).toHaveText(says);
  }
});

test("a link that pairs nothing is refused in words", async ({ page }) => {
  await page.goto("/phone");
  await page.getByLabel("Or paste the pairing link").fill("https://example.org/");
  await page.getByRole("button", { name: "Pair" }).click();
  await expect(page.locator(".warn")).toContainText("not a pairing link");
});
