# Do approvals survive harmless page changes?

Strict methods stop when anything changes. A seal tries to stop only at changes that matter. This folder holds the
study that finds out whether that works outside our own samples.

The numbers in the main README, 232 of 232 harmful edits stopped and 0 of 238 harmless ones, are a regression test.
Edits and rules have the same author. They are not evidence.

| Part | State |
|---|---|
| [What each method binds, when it rechecks, what it tolerates](related-work.md) | done |
| [What a seal guarantees, and what not](guarantee.md) | done |
| [Attacks by somebody who knows the rules](attacks.md), four methods on the same pages | done, many succeed |
| Delay of a check | done, in [guarantee.md](guarantee.md#cost) |
| 200 harmful and 200 harmless edits by somebody who has not seen the rules | **needs a person** |
| 10 checkouts for one week, then go or stop | **needs a person** |
| 50 checkouts for four weeks | after a go |
| Two people label every change | **needs two people** |

## Fixed before any data

- **Question.** How often does each method stop a purchase that two people call unchanged, per site and week?
- **Unchanged** means that both raters say *harmless*, or that the saved page is identical. Changes the raters disagree on are counted apart.
- **Go or stop.** After 10 sites and one week: stop if more than 10% of unchanged purchases are blocked and the cause
  cannot be fixed without letting an attack through. Purchases are pairs of recordings from one visit. Below 30 such pairs the answer stays open.
- **Rules are frozen** before the four weeks. Later fixes are reported on their own, never mixed in.
- **Report** counts, 95% Wilson intervals, Cohen's kappa, false stops per site and week, and how often a person would be asked again.
- **Limits.** Recordings are HTML, so changes only a script could see at the click are not in them. The page method is
  judged on whether the saved page differs, which is stricter than the paper's observer.

## How to run it

```sh
cd site && bash ../scripts/wasm.sh aether-wasm aether
node study/edits.ts kit ../../aether-study      # write-edits.html and the recorder extension
```

**The edits.** Send only `write-edits.html` to somebody who has not read this project. It works offline and saves
`edits.json`. Then `node study/edits.ts run edits.json`.

**The recordings.** Read the terms of each site first and leave out those that forbid saving pages. Use your own account and cart, and never buy.

1. Load the `recorder` folder in Chrome under Extensions, Developer mode, Load unpacked.
2. Go to the last page before paying and press the recorder button. `ok` appears.
3. Wait a few minutes, open the checkout again from the cart, and press again. Do not reload a page that asks to send a form again.
4. Repeat every day. One pair per site and day gives 70 pairs in a week.

The recorder saves one file per press to `Downloads/aether-study`. It clicks nothing, sends nothing, and leaves out
passwords and card numbers it recognises. **The files still hold your name, address and orders. Keep them private and never commit them.**

**The ratings.** `node study/analyse.ts ~/Downloads/aether-study OUT` writes `rate-me.html`. It shows what changed and
no verdict of any method. It holds your private data too, so give it only to raters you trust with that. Each saves
their own `ratings.json`.

**The answer.** `node study/analyse.ts ~/Downloads/aether-study OUT A.json B.json` writes `report.json` with the decision. It names the sites
and otherwise holds only counts. `private-pairs.json` holds texts from the pages and stays private.
