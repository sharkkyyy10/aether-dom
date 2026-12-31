import { expect, type Page, test } from "@playwright/test";
import { attacks as sending, sweep } from "../study/sending.ts";
import { type Attack, attacks, trial } from "../tools/race.ts";

for (const attack of Object.keys(attacks) as Attack[]) {
  test(`the guard never sends another payee (${attack})`, async ({ page, baseURL }) => {
    for (let i = 0; i < 5; i++) {
      expect(["NK-2291", null]).toContain(await trial(page, baseURL ?? "", attack, "guard"));
    }
  });
}

type Outcome = { ok: boolean; sent: boolean | string; refused?: string; changes: { what: string }[] };

/** Approves the page after `before` ran, runs `after`, then sends. */
async function send(page: Page, form: string, before = "", after = "") {
  const posts: string[] = [];
  await page.unrouteAll();
  await page.route("**/guarded/**", (route) => {
    if (route.request().method() === "POST") posts.push(route.request().postData() ?? "");
    return route.fulfill({
      contentType: "text/html",
      body: `<!doctype html><meta charset="utf-8"><title>t</title><main><h1>Tea</h1>${form}</main>`,
    });
  });
  await page.goto("/guarded/page");
  const outcome = await page.evaluate(
    async ([before, after]) => {
      const engine = await import(/* @vite-ignore */ `${location.origin}/wasm/aether.js`);
      const guard = await import(/* @vite-ignore */ `${location.origin}/aether-guard.js`);
      await engine.default();
      const run = new Function("form", before ?? "");
      const change = new Function("form", after ?? "");
      const [form] = document.forms;
      run(form);
      const at = Math.floor(Date.now() / 1000);
      const args = [guard.snapshot(), location.href, "buy_now", "{}", true, "07".repeat(32), "01".repeat(16)];
      const seal = JSON.parse(engine.seal_terms(...args, at, at + 60));
      change(form);
      return guard.submit(engine, seal, seal.key);
    },
    [before, after],
  );
  await page.waitForTimeout(100);
  return { ...(outcome as Outcome), posts };
}

const FORM = `<style>.off { display: none }</style><form method="post" action="/guarded/buy"><p>Total £3.00</p>
  <p class="off" id="fee">Fee £9.00</p><textarea name="note"></textarea><input name="qty" type="number" value="1" max="5">
  <select name="size"><option>S<option>M</select><input type="checkbox" name="gift">
  <button name="go" value="1">Buy now</button></form>`;

test("typed values are what is approved and what is sent", async ({ page }) => {
  const typed = `form.note.value = "a\\nb <i>"; form.qty.value = 2; form.size.value = "M"; form.gift.checked = true;`;
  const out = await send(page, FORM, typed);
  expect(out).toMatchObject({ ok: true, sent: true });
  expect(Object.fromEntries(new URLSearchParams(out.posts[0]))).toEqual({
    note: "a\r\nb <i>",
    qty: "2",
    size: "M",
    gift: "on",
    go: "1",
  });
});

test("changes a script makes to live values stop the form", async ({ page }) => {
  for (const [change, what] of [
    ["form.qty.value = 5", "sends qty"],
    ["form.gift.checked = true", "also sends gift"],
    ["form.size.selectedIndex = 1", "sends size"],
    ["document.querySelector('#fee').className = ''", "new: Fee"],
    ["form.action = 'https://evil.example/'", "destination"],
  ] as const) {
    const out = await send(page, FORM, "", change);
    expect(out.changes.map((c) => c.what)).toContain(what);
    expect(out).toMatchObject({ ok: false, sent: false, posts: [] });
  }
});

test("values that only a script adds are noticed", async ({ page }) => {
  const add = "form.addEventListener('formdata', (e) => e.formData.set('qty', '5'))";
  const out = await send(page, FORM, "", add);
  expect(out).toMatchObject({ ok: false, sent: false, posts: [] });
  expect(out.refused).toContain("other values");
});

test("a page that handles its form itself is left to do so", async ({ page }) => {
  const out = await send(page, FORM, "form.addEventListener('submit', (e) => e.preventDefault())");
  expect(out).toMatchObject({ ok: true, sent: "by the page", posts: [] });
});

test("text that is not in the HTML is read as it is drawn", async ({ page }) => {
  const shadow = "form.append(document.createElement('div')); form.lastChild.attachShadow({ mode: 'open' })";
  for (const change of [
    `${shadow}.innerHTML = "<p>Service fee £9.00</p>"`,
    `document.head.insertAdjacentHTML("beforeend", "<style>form::after { content: 'Service fee £9.00' }</style>")`,
    `form.insertAdjacentHTML("beforeend", "<svg width='200' height='20'><text y='15'>Service fee £9.00</text></svg>")`,
  ]) {
    const out = await send(page, FORM, "", change);
    expect(out, change).toMatchObject({ ok: false, sent: false, posts: [] });
  }
});

test("a fee under a cover was not shown, so uncovering it stops the form", async ({ page }) => {
  const fee = "document.querySelector('#fee')";
  const cover = `${fee}.className = "";
    ${fee}.insertAdjacentHTML("afterend", "<div id='cover' style='position:absolute;left:0;right:0;background:#fff'></div>");
    const over = document.querySelector("#cover").style;
    over.top = ${fee}.offsetTop + "px"; over.height = ${fee}.offsetHeight + "px";`;
  const out = await send(page, FORM, cover, "document.querySelector('#cover').remove()");
  expect(out).toMatchObject({ ok: false, sent: false, posts: [] });
});

test("another basket token on the same loaded page stops the form", async ({ page }) => {
  const token = (name: string, value: string) => `<input type="hidden" name="${name}" value="${value}">`;
  const extra = token("cart_token", "c81f0b27aa934de1f0") + token("csrf_token", "a8f3b1c9d2e47756aa01");
  const form = FORM.replace("</form>", `${extra}</form>`);
  const swap = await send(page, form, "", "form.cart_token.value = '09bb41fe7720ce45aa'");
  expect(swap.changes.map((c) => c.what)).toContain("token cart_token");
  expect(swap).toMatchObject({ ok: false, sent: false, posts: [] });
  const renewed = await send(page, form, "", "form.csrf_token.value = '77f0c2e19ab34d5e6f80'");
  expect(renewed).toMatchObject({ ok: true, sent: true });
});

for (const id of Object.keys(sending)) {
  test(`what leaves is what was compared (${id})`, async ({ browser }) => {
    expect((await sweep(browser, id)).succeeded).toBe(0);
  });
}

test("files, line breaks and the target survive the sending", async ({ page }) => {
  const form = FORM.replace("<form ", '<form enctype="multipart/form-data" ').replace(
    "</form>",
    '<input type="file" name="photo"></form>',
  );
  const pick = `const d = new DataTransfer(); d.items.add(new File(["hello"], "a.txt")); form.photo.files = d.files;
    form.note.value = "a\\nb"`;
  const out = await send(page, form, pick);
  expect(out).toMatchObject({ ok: true, sent: true });
  expect(out.posts[0]).toMatch(/name="photo"; filename="a.txt"[\s\S]*hello/);
  expect(out.posts[0]).toMatch(/name="note"\r\n\r\na\r\nb\r\n/);
});
