# What a seal guarantees

## Definitions

- **Page state** `P`: what the browser holds at one moment, with the document, the live values of its controls and the computed styles.
- **Terms** `T(P, f)`: what the rules read from `P` about function `f`. They have a sent part `S`, namely the destination,
  the method and the list of (name, value) pairs, and a said part `D`, namely amounts, parties, conditions, title,
  dates and labels.
- **Token**: a hidden field with a long random value and a name for tokens. *Form tokens* (`csrf`, `xsrf`,
  `authenticity`, bot checks) are recorded by name only. For any *other token* the terms hold the first 64 bits of the SHA-256 of its value.
- **Seal** `σ`: `(id, f, T(P₀, f), t₁, t₂)` with an Ed25519 signature by the person's key.
- **Load**: the life of one document, from navigation to navigation.

## Who acts against it

- **Drift**: an honest page that changes. New prices, stock, fees, layouts, tokens.
- **Script**: hostile code in the page's own world, for example from an advert. The server is honest.
- **Merchant**: the server itself is dishonest.

Assumed: the person's key is out of reach of the page and the agent; the guard runs in an isolated world; the browser
is correct; SHA-256 and Ed25519 hold; `spend` records ids outside the page.

## Claim 1: what is sent

> If the guard returns `sent: true` for `σ`, then within the lifetime of `σ`, and at most once per `σ`, the browser
> was told to send a form whose destination, method and (name, value) pairs equal those in `σ`, except for the values of
> secrets and form tokens. If the approval was given in the same load, every other token has the approved value too,
> up to a collision in 64 bits.

*Why.* The signature and the times are checked first, so `σ` is what the person signed. `spend` succeeds once per id.
The guard dispatches the submit event itself, so the page's handlers run now or never. Then it takes the list of
values, which runs the page's `formdata` handlers. That is the last time code of the page runs. The guard reads the
terms again, compares the list with the approved pairs, and requires that tokens and passwords come from the fields it
has just read. It sends that same list from a new form in a closed shadow root, whose events do not reach the page.
All of this is one task, so no timer, network answer or user event comes between.

Writing this down found three real holes. Until then the guard sent the page's own form. A `formdata` handler that
counts its calls could answer honestly to the check and lie to the browser. A handler could swap a token in the
list and leave the field alone. A custom element could run its constructor while the guard copied the page. All five
attacks built on this got through ([before](../../results/study-sending-before.json)), and none does now
([after](../../results/study-sending.json), each tried at nine different counts).

The claim holds against Drift and against a Script that tampers with this form. The argument is on paper and in tests.
It is not machine-checked.

## Claim 2: what is said

> If the guard returns `sent: true`, the rules found no difference in `D` that they treat as a change of terms.

This is a statement about the rules, not about meaning. It is weak on purpose, because the rules can miss a sentence.
How often that happens can only be measured. Against Drift the measurement is the [protocol](README.md). Against a
Script or a Merchant there is no such promise, and [the attacks](attacks.md) show why.

It matters less than it seems. Once the approval is given, a Script that only changes what is *displayed* gains
nothing, since the honest server gets the approved request. What it displays *before* the approval does matter,
because the person then signs a picture that differs from the request. That is why the terms are shown outside the page and include every field.

## What is not covered

1. **The server.** It can charge another amount after a correct request. A seal is then a signed record of what the page said, no more.
2. **`sent: "by the page"`.** The page handled the form itself. What it sent is not compared.
3. **Requests without the guard.** A Script can send its own request with the visitor's cookies and never touch the
   form. No check in the page prevents that. It takes a gateway, or a server that asks for the seal.
4. **Form tokens.** A payee hidden in a field called `csrf_token` is not noticed. An honest server refuses such a form.
   A dishonest one does not need the trick.
5. **Other tokens after a reload.** See below.
6. **Pictures, canvases, frames of other sites**, and wording outside the rules.

## Tokens that change on every load

A strict rule stops at every reload. A loose rule lets a Script swap the token of the basket.

| Field | Same load | After a reload |
|---|---|---|
| Form token | ignored | ignored |
| Bot check | ignored, may be filled in late | ignored |
| Other token | a change stops | a change is reported |
| Hidden field that is not a token | a change stops | a change stops |

The last column is the hole that remains. After a reload nobody outside the server can tell a renewed basket token
from another basket. A Script that is still present after the reload can use that, as long as everything the page
says stays the same. Approving and sending in one load, as the extension does, avoids it.

## Cost

Median and 95th percentile of one check, 30 runs on an Intel i7-11850H that was busy with other work: [study-delay.json](../../results/study-delay.json).

| Elements on the page | One check | 95th percentile |
|---:|---:|---:|
| 32 | 2.2 ms | 11.5 ms |
| 932 | 18.5 ms | 23.0 ms |
| 3,632 | 65.3 ms | 74.2 ms |
| 14,432 | 283.3 ms | 304.0 ms |

A press checks up to three times. How often a person has to approve again is not known yet. The analysis reports it
as `asked_again`, for two presses in one visit and for one day to the next.
