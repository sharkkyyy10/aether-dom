import { afterAll, beforeAll, expect, test } from "vitest";
import { type Channel, code, open, random, type ToBrowser, type ToPhone } from "../src/channel.ts";
import { complete, newSigner, readAsk, sign, verify } from "../src/keys.ts";
import { habitKey, headline, learn, plain, rows, since, type Terms } from "../src/slip.ts";
import { localRelay } from "../tools/relay.ts";

const relay = localRelay();
let address = "";
beforeAll(async () => {
  address = String(await relay.ready)
    .replace("http", "ws")
    .replace(/\/$/, "");
}, 30_000);
afterAll(() => relay.dispose());

const until = async (done: () => boolean) => {
  for (let i = 0; i < 100 && !done(); i++) await new Promise((r) => setTimeout(r, 50));
  expect(done()).toBe(true);
};

const phone = (secret: string, got: ToPhone[]): Channel<ToBrowser> =>
  open<ToBrowser, ToPhone>(secret, "phone", (m) => got.push(m), undefined, address);
const browser = (secret: string, got: ToBrowser[]): Channel<ToPhone> =>
  open<ToPhone, ToBrowser>(secret, "browser", (m) => got.push(m), undefined, address);

test("messages arrive once and in order, also when the other side comes later", async () => {
  const secret = random(32);
  const [atPhone, atBrowser]: [ToPhone[], ToBrowser[]] = [[], []];
  const b = browser(secret, atBrowser);
  await b.send({ t: "gone", why: "one" });
  await b.send({ t: "gone", why: "two" });
  await new Promise((r) => setTimeout(r, 200));
  const p = phone(secret, atPhone);
  await until(() => atPhone.length === 1);
  // Only the last message is kept for somebody who was away.
  expect(atPhone).toEqual([{ t: "gone", why: "two" }]);
  await p.send({ t: "answer", id: "x" });
  for (let i = 0; i < 20; i++) await b.send({ t: "cancel", id: String(i) });
  await until(() => atPhone.length === 21 && atBrowser.length === 1);
  expect(atPhone.slice(1)).toEqual(Array.from({ length: 20 }, (_, i) => ({ t: "cancel", id: String(i) })));
  p.close();
  b.close();
});

test("the relay sees neither the words nor the secret, and cannot send a message back", async () => {
  const secret = random(32);
  const got: ToBrowser[] = [];
  const b = browser(secret, got);
  const seen: string[] = [];
  const original = WebSocket.prototype.send;
  let echo: WebSocket | undefined;
  WebSocket.prototype.send = function (data) {
    seen.push(`${this.url} ${data}`);
    echo ??= this;
    original.call(this, data);
  };
  await b.send({ t: "gone", why: "Harbour lamp" });
  await until(() => seen.length === 1);
  WebSocket.prototype.send = original;
  expect(seen.join()).not.toContain("Harbour");
  expect(seen.join()).not.toContain(secret);
  const sent = seen[0]?.slice(seen[0].indexOf("{"));
  echo?.dispatchEvent(new MessageEvent("message", { data: sent }));
  await new Promise((r) => setTimeout(r, 200));
  expect(got).toEqual([]);
  b.close();
});

test("the relay refuses wrong addresses, large messages and floods", async () => {
  const http = address.replace("ws", "http");
  expect((await fetch(`${http}/box/${random(16)}?side=phone`)).status).toBe(426);
  expect((await fetch(`${http}/box/short?side=phone`)).status).toBe(404);
  expect((await fetch(`${http}/box/${random(16)}?side=toString`)).status).toBe(404);
  const closed = (send: (ws: WebSocket) => void) =>
    new Promise<number>((resolve) => {
      const ws = new WebSocket(`${address}/box/${random(16)}?side=phone`);
      ws.onopen = () => send(ws);
      ws.onclose = (e) => resolve(e.code);
    });
  expect(await closed((ws) => ws.send("x".repeat(300_000)))).toBe(1009);
  expect(
    await closed((ws) => {
      for (let i = 0; i < 70; i++) ws.send("x");
    }),
  ).toBe(1008);
});

test("the code depends on the secret and on the phone", async () => {
  const [a, b, c] = await Promise.all([code("s", "k"), code("s", "l"), code("t", "k")]);
  expect(a).toMatch(/^\d{3} \d{3}$/);
  expect(new Set([a, b, c]).size).toBe(3);
});

const TERMS: Terms = {
  page: "https://www.shop.example/checkout",
  fn: "place_order",
  effect: "payment",
  button: "Place order",
  method: "post",
  to: "https://www.shop.example/orders",
  sends: [
    { name: "payee", value: "NK-1", hidden: true },
    { name: "order", value: "1", hidden: true },
    { name: "token", held: "rotating", hidden: true },
    { name: "size", value: "m", says: "Medium" },
  ],
  facts: [
    { kind: "money", label: "Delivery", value: "£4.00" },
    { kind: "money", label: "Total", value: "£14.00" },
    { kind: "party", label: "Sold by", value: "Shop Ltd" },
  ],
};

test("a phone signs only what is meant for it and still valid", async () => {
  const signer = await newSigner();
  const at = Math.floor(Date.now() / 1000);
  const seal = (more = {}) =>
    JSON.stringify({
      aether_seal: 1,
      id: "1",
      issued: at,
      expires: at + 600,
      terms: TERMS,
      key: signer.key,
      sig: "",
      ...more,
    });
  expect(readAsk(seal(), signer.key).terms.button).toBe("Place order");
  expect(() => readAsk(seal({ key: "00" }), signer.key)).toThrow("not for this phone");
  expect(() => readAsk(seal({ expires: at - 1 }), signer.key)).toThrow("too old");
  expect(() => readAsk(seal({ expires: at + 1e6 }), signer.key)).toThrow("too long");
  const sig = await sign(signer, seal());
  expect(await verify(seal(), signer.key, sig)).toBe(true);
  expect(await verify(seal({ id: "2" }), signer.key, sig)).toBe(false);
  expect(complete(seal(), sig)).toContain(`"sig":"${sig}"}`);
  expect(() => complete(seal(), '"}')).toThrow();
  await expect(crypto.subtle.exportKey("pkcs8", signer.pair.privateKey)).rejects.toThrow();
});

test("the slip leads with the total and shows characters that hide", () => {
  expect(headline(TERMS)).toBe("£14.00");
  expect(rows(TERMS)).toContainEqual(["size", "m (Medium)"]);
  expect(rows(TERMS)).toContainEqual(["token (hidden)", "form token, may change"]);
  expect(plain("a\u202eb\u200bc")).toBe("a[U+202E]b[U+200B]c");
  expect(plain("Café 日本 ❤️ £3")).toBe("Café 日本 ❤️ £3");
});

test("a new recipient is noticed, a new order number only once", () => {
  expect(habitKey(TERMS)).toBe("https://www.shop.example place_order");
  expect(since(undefined, TERMS)).toEqual({ first: true, changes: [] });
  const order = (n: string, payee = "NK-1"): Terms => ({
    ...TERMS,
    sends: TERMS.sends.map((s) =>
      s.name === "order" ? { ...s, value: n } : s.name === "payee" ? { ...s, value: payee } : s,
    ),
  });
  let habit = learn(undefined, order("1"));
  expect(since(habit, order("2")).changes.map((c) => c.what)).toEqual(["hidden order"]);
  habit = learn(habit, order("2"));
  expect(since(habit, order("3")).changes).toEqual([]);
  expect(since(habit, order("4", "XX-9")).changes).toEqual([
    { what: "hidden payee", was: "NK-1", now: "XX-9" },
  ]);
});
