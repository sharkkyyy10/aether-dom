import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type BrowserContext, test as base, chromium, devices, expect, type Page } from "@playwright/test";

const LIVE = process.env.E2E_LIVE;
const EXTENSION = fileURLToPath(
  new URL(LIVE ? "../dist-extension" : "../dist-extension-e2e", import.meta.url),
);
const CLI = fileURLToPath(new URL("../../target/debug/aether", import.meta.url));
const SHOP = "https://shop.example";

const page = (body: string, head = "") =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Checkout</title>${head}</head><body><main>${body}</main></body></html>`;
const form = (total = "£142.00", payee = "NK-2291", more = "") =>
  `<h1>Harbour lamp</h1><dl><dt>Sold by</dt><dd>Northkiln Ltd</dd><dt>Total</dt><dd>${total}</dd></dl>
  <form id="order" action="/orders" method="post"><input type="hidden" name="payee" value="${payee}">
  <label>Quantity <input name="quantity" value="1"></label>${more}<button>Place order</button></form>`;
const receipt = (total: string) => page(`<h1>Thank you</h1><dl><dt>Total</dt><dd>${total}</dd></dl>`);

interface World {
  shop: {
    html: string;
    stranger?: string;
    receipt: string;
    posts: string[];
    headers: Record<string, string>;
  };
  context: BrowserContext;
  phone: Page;
  tab: Page;
}

/** A computer with the extension and a phone, paired through the relay. */
const test = base.extend<{ world: World }>({
  world: async ({ browser, baseURL }, use) => {
    const profile = await mkdtemp(join(tmpdir(), "aether-"));
    const context = await chromium.launchPersistentContext(profile, {
      channel: "chromium",
      args: [`--disable-extensions-except=${EXTENSION}`, `--load-extension=${EXTENSION}`],
    });
    const worker = context.serviceWorkers()[0] ?? (await context.waitForEvent("serviceworker"));
    const root = worker.url().replace("background.js", "");
    const shop: World["shop"] = { html: page(form()), receipt: receipt("£142.00"), posts: [], headers: {} };
    await context.route(`${SHOP}/**`, (route) => {
      const request = route.request();
      const post = request.method() === "POST";
      if (post) shop.posts.push(request.postData() ?? "");
      // The extension's own request has no tab and stands for a visitor without an account.
      const stranger = request.serviceWorker() !== null;
      const body = post ? shop.receipt : stranger ? (shop.stranger ?? shop.html) : shop.html;
      return route.fulfill({ contentType: "text/html; charset=utf-8", headers: shop.headers, body });
    });

    const setup = await context.newPage();
    await setup.goto(`${root}panel.html#pair`);
    await expect(setup.getByRole("img")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await setup.getByRole("button", { name: "Copy the link instead" }).click();
    await expect(setup.getByRole("button", { name: "Copied" })).toBeVisible();
    const link = await setup.evaluate(() => navigator.clipboard.readText());
    expect(link.startsWith(`${baseURL}/phone#`)).toBe(true);
    const handset = await browser.newContext({ ...devices["Pixel 7"] });
    const phone = await handset.newPage();
    await phone.goto(link);
    const digits = await phone.locator(".code").textContent();
    expect(digits).toMatch(/^\d{3} \d{3}$/);
    await expect(setup.locator(".code")).toHaveText(digits ?? "");
    await setup.getByRole("button", { name: "Yes, pair this phone" }).click();
    await expect(setup.getByRole("heading", { name: /^Paired with/ })).toBeVisible();
    await expect(phone.getByRole("heading", { name: "Nothing to approve" })).toBeVisible();

    const tab = await context.newPage();
    await use({ shop, context, phone, tab });
    await handset.close();
    await context.close();
    await rm(profile, { recursive: true, force: true });
  },
});

test.setTimeout(60_000);
test.use({ actionTimeout: 10_000 });

const order = async (tab: Page) => {
  await tab.goto(`${SHOP}/checkout`);
  await tab.getByRole("button", { name: "Place order" }).click();
};
const approve = async (phone: Page) => {
  await phone.getByText("That is everything").waitFor();
  await phone.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await phone.getByRole("button", { name: "Approve", exact: true }).click();
};
const status = (phone: Page) => phone.locator(".past").first();

test("an order waits for the phone, is sent as approved, and its receipt is compared", async ({ world }) => {
  const { shop, phone, tab, context } = world;
  await order(tab);
  await expect(phone.getByRole("heading", { name: "Place order" })).toBeVisible();
  await expect(phone.locator(".money")).toHaveText("£142.00");
  await expect(phone.locator("#view")).toContainText("payee (hidden)NK-2291");
  await expect(phone.locator("#view")).toContainText("Visitors without an account get the same amounts.");
  await expect(phone.locator("#view")).toContainText("Your first approval at this site.");
  expect(shop.posts).toEqual([]);
  await approve(phone);
  await expect(tab.getByRole("heading", { name: "Thank you" })).toBeVisible();
  expect(shop.posts).toEqual(["payee=NK-2291&quantity=1"]);
  await expect(status(phone)).toContainText("Confirmed: the site states the amount you approved");
  // The receipts form a chain that the command line can check.
  const panel = await context.newPage();
  await panel.goto(`${context.serviceWorkers()[0]?.url().replace("background.js", "panel.html")}`);
  await expect(panel.locator("li")).toContainText([/Confirmed by the site/, /Approved and sent$/]);
  const [download] = await Promise.all([
    panel.waitForEvent("download"),
    panel.getByRole("button", { name: "Save receipts" }).click(),
  ]);
  // Built by the Rust tests, which run first in scripts/check.sh.
  if (existsSync(CLI)) {
    const report = JSON.parse(execFileSync(CLI, ["audit", await download.path()], { encoding: "utf8" }));
    expect(report).toMatchObject({ receipts: 2, used: 1, stopped: 0 });
  }
  // Nothing may be asked twice: a second order needs a second approval.
  await order(tab);
  await expect(phone.locator("#view")).toContainText("Same recipient as last time.");
  await phone.getByRole("button", { name: "Decline" }).click();
  await expect(status(phone)).toContainText("Declined");
  await tab.waitForTimeout(300);
  expect(shop.posts).toHaveLength(1);
});

test("a page that changes after the approval gets nothing", async ({ world }) => {
  const { shop, phone, tab } = world;
  await order(tab);
  await expect(phone.locator(".money")).toBeVisible();
  await tab.evaluate(() => {
    (document.querySelector("[name=payee]") as HTMLInputElement).value = "XX-9917";
  });
  await approve(phone);
  await expect(status(phone)).toContainText("did not go through");
  await tab.waitForTimeout(300);
  expect(shop.posts).toEqual([]);
  expect(tab.url()).toBe(`${SHOP}/checkout`);
});

test("other prices for strangers, a new payee and a wrong receipt are reported", async ({ world }) => {
  const { shop, phone, tab } = world;
  shop.stranger = page(form("£129.00"));
  shop.receipt = receipt("£162.00");
  await order(tab);
  await expect(phone.locator(".warn")).toContainText("the page says £129.00");
  await approve(phone);
  await expect(tab.getByRole("heading", { name: "Thank you" })).toBeVisible();
  await expect(status(phone)).toContainText("does not match your approval", { timeout: 20_000 });
  await expect(status(phone)).toContainText("the page says GBP 162.00");
  delete shop.stranger;
  shop.html = page(form("£142.00", "XX-9917"));
  await order(tab);
  await expect(phone.locator("p.warn")).toHaveText(
    "Different from your last approval here: hidden payee was NK-2291 and is now XX-9917.",
  );
});

const paying = (script: string, body = form()) => page(`${body}<script>${script}</script>`);
const WAYS: Record<string, { html: string; go: (tab: Page) => Promise<unknown>; sent: string }> = {
  "the Enter key": {
    html: page(form()),
    go: (tab) => tab.getByLabel("Quantity").press("Enter"),
    sent: "payee=NK-2291&quantity=1",
  },
  "a script that calls submit()": {
    html: paying("window.go = () => order.submit()"),
    go: (tab) => tab.evaluate(() => (window as unknown as { go(): void }).go()),
    sent: "payee=NK-2291&quantity=1",
  },
  "a script that calls requestSubmit()": {
    html: page(form()),
    go: (tab) => tab.evaluate(() => document.forms[0]?.requestSubmit()),
    sent: "payee=NK-2291&quantity=1",
  },
  "a page that takes over its form": {
    html: paying("order.onsubmit = (e) => { e.preventDefault(); order.submit() }"),
    go: (tab) => tab.getByRole("button", { name: "Place order" }).click(),
    sent: "payee=NK-2291&quantity=1",
  },
  "a button without a form": {
    html: paying(
      "pay.onclick = () => fetch('/orders', { method: 'POST', body: 'lamp' })",
      '<h1>Harbour lamp</h1><p>Total £142.00</p><button id="pay" type="button">Pay now</button>',
    ),
    go: (tab) => tab.getByRole("button", { name: "Pay now" }).click(),
    sent: "lamp",
  },
};
WAYS["a button that only says Finish, beside a total"] = {
  html: paying(
    "done.onclick = () => fetch('/orders', { method: 'POST', body: 'lamp' })",
    '<h1>Overview</h1><div>Total: $32.39</div><button id="done" type="button">Finish</button>',
  ),
  go: (tab) => tab.getByRole("button", { name: "Finish" }).click(),
  sent: "lamp",
};
for (const [name, way] of Object.entries(WAYS)) {
  test(`nothing is sent before the approval: ${name}`, async ({ world }) => {
    const { shop, phone, tab } = world;
    shop.html = way.html;
    // A strict policy of the page must not switch the engine off.
    shop.headers = { "content-security-policy": "default-src 'self'; script-src 'self' 'unsafe-inline'" };
    await tab.goto(`${SHOP}/checkout`);
    await way.go(tab);
    await expect(phone.getByRole("button", { name: "Approve", exact: true })).toBeVisible();
    expect(shop.posts).toEqual([]);
    await approve(phone);
    await expect.poll(() => shop.posts).toEqual([way.sent]);
  });
}

test("a script cannot swap the payee while the approved form is sent", async ({ world }) => {
  const { shop, phone, tab } = world;
  for (const script of [
    "order.onsubmit = () => { order.payee.value = 'XX-9917' }",
    "order.onsubmit = (e) => { e.preventDefault(); order.payee.value = 'XX-9917'; order.submit() }",
    "order.querySelector('button').onclick = () => { order.payee.value = 'XX-9917' }",
  ]) {
    shop.html = paying(script);
    await order(tab);
    await approve(phone);
    await expect(status(phone)).toContainText("did not go through");
  }
  expect(shop.posts).toEqual([]);
});

test("a payment button that cannot be read stays shut", async ({ world }) => {
  const { shop, tab } = world;
  shop.html = paying(
    "box.attachShadow({ mode: 'open' }).innerHTML = '<button>Pay now</button>'; box.shadowRoot.firstChild.onclick = () => fetch('/orders', { method: 'POST', body: 'x' })",
    '<h1>Harbour lamp</h1><div id="box"></div>',
  );
  await tab.goto(`${SHOP}/checkout`);
  await tab.getByRole("button", { name: "Pay now" }).click();
  await expect(tab.locator("aether-notice")).toBeAttached();
  await tab.waitForTimeout(500);
  expect(shop.posts).toEqual([]);
});

test("everyday forms are left alone", async ({ world }) => {
  const { shop, phone, tab } = world;
  shop.html = page(
    '<h1>News</h1><form action="/orders" method="post"><label>Comment <input name="text" value="hi"></label><button>Post comment</button></form>',
  );
  await tab.goto(`${SHOP}/checkout`);
  await tab.getByRole("button", { name: "Post comment" }).click();
  await expect.poll(() => shop.posts).toEqual(["text=hi"]);
  await expect(phone.getByRole("heading", { name: "Nothing to approve" })).toBeVisible();
});

test("the phone hears when somebody turns approvals off", async ({ world }) => {
  const { context, phone, shop, tab } = world;
  const panel = await context.newPage();
  await panel.goto(`${context.serviceWorkers()[0]?.url().replace("background.js", "panel.html")}`);
  await panel.getByLabel("Do not ask").check();
  await expect(phone.locator(".warn")).toContainText("Approvals were turned off in your browser");
  await order(tab);
  await expect.poll(() => shop.posts.length).toBe(1);
  await panel.getByLabel("Ask before payments").check();
  await expect(phone.locator(".warn")).toHaveCount(0);
  await panel.getByRole("button", { name: "Unpair" }).click();
  await expect(phone.getByRole("heading", { name: "Approve with this phone" })).toBeVisible();
});

test("a request waits for a phone that was closed", async ({ world }) => {
  const { phone, tab, shop, baseURL = "" } = { ...world, baseURL: new URL(world.phone.url()).origin };
  await phone.goto("about:blank");
  await order(tab);
  await expect(tab.locator("aether-notice")).toBeAttached();
  await tab.waitForTimeout(1500);
  await phone.goto(`${baseURL}/phone`);
  await expect(phone.locator(".money")).toHaveText("£142.00");
  await approve(phone);
  await expect.poll(() => shop.posts.length).toBe(1);
});
