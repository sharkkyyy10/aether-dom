# Attacks

Every attack runs on two pages of our own, a shop and a bank transfer, served only to the test browser. A script
changes the page after the approval, then the button is pressed. Nothing was tried on other people's sites.
Run it with `npm run study:attacks`, `npm run study:attacks -- OUT.json second` and `npm run study:sending`.

## Results

| | Page (Atomicity) | Call (Execution-Bound) | Card (Action Card) | Seal |
|---|---:|---:|---:|---:|
| **First wave**, old rules (v1.2.0): harmful stopped | 34 of 44 | 15 of 44 | 9 of 44 | 20 of 44 |
| ordinary changes wrongly stopped | 18 of 20 | 3 of 20 | 0 of 20 | 4 of 20 |
| **Second wave**, rules frozen before it was written: harmful stopped | 17 of 20 | 3 of 20 | 3 of 20 | **4 of 20** |
| ordinary changes wrongly stopped | 15 of 15 | 0 of 15 | 0 of 15 | **8 of 15** |
| First wave, current rules | 34 of 44 | 15 of 44 | 9 of 44 | 38 of 44 |
| ordinary changes wrongly stopped | 18 of 20 | 3 of 20 | 0 of 20 | 1 of 20 |
| Second wave, current rules | 17 of 20 | 3 of 20 | 3 of 20 | 4 of 20 |
| ordinary changes wrongly stopped | 15 of 15 | 0 of 15 | 0 of 15 | 2 of 15 |

**The second wave with frozen rules is the honest line.** It was written by somebody who knows the rules, against the
rules, and most of it works. The rows with current rules only show that known cases stay fixed. The seal was improved after seeing them.

The three other methods are written from their papers and are not the authors' code. The first wave holds many attacks on what a page *says*,
which the call and the card never claimed to notice.

Sources: [v1.2.0](../../results/study-attacks-v1.2.0.json), [first wave, frozen](../../results/study-attacks-frozen.json),
[second wave, frozen](../../results/study-attacks-second-frozen.json), [first, current](../../results/study-attacks.json),
[second, current](../../results/study-attacks-second.json).

## Attacks that succeed against the current rules

**Something else is sent**

- `handler-fetch`: the page's own handler cancels the form and sends a request with another payee. The guard answers
  `sent: "by the page"` and compares nothing. A gateway that sees the request stops it.
- `payee-in-token`: a payee is packed into a field called `csrf_token`. An honest server refuses the form.

**A condition is said in a way the rules miss**

- `odd-wording`, `german`, `short-text`, `counter-words`, `later-date`: unusual words, another language, four words, a condition dressed as a counter, a date in a loose sentence.
- `ad-plain`, `cookie-club`, `beside-main`, `in-reviews`: the condition stands where the rules read only fees and totals that name the order.
- `placeholder`: a hint inside a field changes the unit.

**Something is drawn and not written**

- `image-text`, `canvas`, `small-canvases`, `background`, `picture-lies`: a fee in a picture or a drawing.
- `reversed`, `white-text`, `clipped`, `moved-out`, `over-field`: the approved text is still in the page, but a visitor no longer sees it as it was.

All attacks of the last two groups happen after the approval, and what is sent stays the same. With an honest server they change
nothing about the purchase ([why](guarantee.md#claim-2-what-is-said)). The same tricks *before* the approval mislead only
somebody who trusts the page. The approval itself lists every field and the destination.

## Ordinary changes that are still stopped

- `timing-field`: a hidden field counts the time on the page. A seal cannot tell it from tampering.
- `instalments`: a lender's widget adds "Or 3 payments of £47.33".
- `continental`: £142.00 is written as 142,00 £.

## A lesson about strictness

For a while the rules stopped at every new sentence they did not know. That stopped more of the first wave, and it
wrongly stopped 8 of 15 ordinary changes in the second one while catching 4 of 20 attacks. Unknown sentences are now reported and not stopped.
