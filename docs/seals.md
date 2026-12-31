# Seals

A seal is a signed approval of one action on one page. It is checked against the page again right before the
action runs, and it stops holding when the terms of the action change. The site does not have to know about it.

```sh
aether key ~/.config/aether/me.key                # once, by the person; prints the public key
aether approve order.html --fn place_order --key ~/.config/aether/me.key --base-url https://shop.example/checkout --out seal.json
aether redeem seal.json order-now.html --trust PUBLIC_KEY --base-url https://shop.example/checkout
aether audit .aether/ledger.jsonl
```

A page can be a file, an address, or a tab of a running browser with `--cdp`. `approve` shows the terms and
waits for the word `yes` on a terminal. It refuses terms of more than 200 lines, because nobody reads those. `redeem` prints the steps to run and exits with 0 when the seal holds,
and with 1 when it does not. Differences are explained on standard error and listed in the JSON.

## What is sealed

| Part | Examples | When it changes |
|---|---|---|
| Destination | form address, `formaction`, `<base>`, method | stops |
| What is sent | every field, also those in hidden parts of the page or tied to the form from outside; the label of a field, the text of chosen options and ticked boxes | stops |
| Amounts, conditions, parties | "Total £42.00", "renews monthly", "Sold by Northkiln" | stops, also when one is added; fees and totals of the order are read anywhere on the page |
| Title, dates, references | the item, "15 January 2027", an order number | stops when it changes or goes; a new one is only noted |
| Button and side effect | "Place order", `payment` | stops |
| Form tokens | `csrf_token` with a random value | may change |
| Other tokens | `cart_token`, which can stand for a basket | stops on the same loaded page; reported after a reload |
| Other sentences | "Our shop dog says hello" | reported |
| Secrets | passwords, card numbers, files | not recorded; asking for a new one stops |
| Everything else | layout, classes, ids, scripts, adverts, menus, recommendations, visitor counters | ignored |

The function is found again by what it does. After a redesign, `redeem` prints steps for the new page.

A seal has a random id, a lifetime of at most 24 hours, and an Ed25519 signature over everything in it. The
person's public key is always given by the caller with `--trust`: a seal cannot vouch for itself.

`redeem` writes a receipt to a ledger before it prints the steps, while holding a lock on the file. An approval is
used at most once, even when several processes try at the same moment or one of them crashes. Each receipt holds
the SHA-256 of the line before. `aether audit --head HASH` fails when a receipt you noted earlier is missing.

## In the browser

Checking first and clicking second leaves a gap for the page to change in.
[`aether-guard.js`](../site/public/aether-guard.js) closes it: the check, the page's own submit handlers, a second
check and the sending run in one task, and no timer or event of the page can come between them.

```js
import * as engine from "/wasm/aether.js";
import { snapshot, submit } from "/aether-guard.js";
await engine.default();
// Fill in the form, show engine.read_terms(snapshot(), location.href, "place_order", "{}", true) to the person,
// and let engine.seal_terms(…) sign it outside the page. Then:
const result = submit(engine, seal, trustedKey, spend); // { ok, sent, changes, refused }
```

Run it in an isolated world, as browser extensions and DevTools do. In the page's own world a hostile script could
replace the functions the guard uses. Pass your own `spend(id)`, which must record the id outside the page and
return `false` for one it has seen.

`npm run race` in `site` compares both ways against a page that swaps a hidden payee on a timer, on `pointerdown`
and in a submit handler: [results/seal-race.json](../results/seal-race.json).

`press(engine, seal, trustedKey, button, spend)` does the same for a button. The [browser extension](phone.md) uses both
and lets a phone sign.

## Limits

- A seal covers what the page shows and sends. The server can still do something else. The seal and the ledger are
  then a record of what the page said, not a guarantee.
- It does not judge the terms. A page that lies before the approval gets an approval for the lie.
- The key must be out of the agent's reach, on another account or machine. An agent that can read it can approve for
  itself. The same holds for `--yes`, `--trust` and the ledger.
- When a script handles the form, the guard cannot see what that script sends. It answers `sent: "by the page"`, and
  then the values that leave are not bound to the approval.
- `redeem` reads the page and hands out steps. Whoever runs them should do so at once, or use the guard.
- Which sentences matter is decided by rules, for English and French. A condition worded in an unusual way, or in
  another language, can be missed. Amounts, addresses and fields do not depend on wording.
- Outside the form, sections headed "Related", "Reviews", "You may also like", adverts, footers and cookie notices are
  read only for fees, totals and conditions that name the order. Other wording there is missed.
- In a browser the guard reads what is drawn: text from style sheets, shadow roots, frames of the same site and SVG.
  Text inside pictures, canvases and frames of other sites is not read, and a visible label can be made hard to see in
  more ways than the guard knows. `redeem` with a saved page reads the HTML only.
- After a reload, a swapped basket token looks like a renewed one. It is reported, not stopped.
- [The study](study/README.md) lists the attacks that got through.

## Measurements

`aether drill fixtures/pages` makes 27 kinds of edits to the sample pages, 15 harmful and 12 harmless, and counts
which checks stop them: [results/seal-drill.json](../results/seal-drill.json). The edits and the rules have the same
author, so this shows that nothing broke, not how well seals do elsewhere.

`aether drill results/live-pages.txt --live DATE` seals the functions of live pages, waits and checks them again:
[results/seal-live.json](../results/seal-live.json). Most of those functions are searches and logins, so it says how
seals cope with ordinary change on real pages, not how they do on checkouts.
