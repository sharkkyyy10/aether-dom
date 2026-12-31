# What the known methods bind

Read for this table: Atomicity for Agents, [arXiv 2603.00476v2](https://arxiv.org/abs/2603.00476); Execution-Bound
Authorization, [arXiv 2612.00103](https://arxiv.org/abs/2612.00103); Verifiable Action Card,
[arXiv 2609.18411v2](https://arxiv.org/abs/2609.18411).

| | Atomicity for Agents | Execution-Bound Authorization | Verifiable Action Card | Seal |
|---|---|---|---|---|
| **Asks** | Is the page still the one the agent looked at? | Is this the call that was authorised? | Does the request match the card the person saw? | Do the terms still say what the person approved? |
| **Binds** | Child nodes, text, watched attributes (`id`, `class`, `href`, `disabled`, `hidden`, ARIA) and element sizes | SHA-256 of one canonical call (tool, operation, resource, arguments), policy version, epoch, and optionally a digest of the resource's state | Verb, target host, recipient, amount, file and accessible name, read from the form | Destination, method, every field, labels, amounts, parties, conditions, title, dates, button, side effect |
| **Does not bind** | Field values set by a script; what the submit handler does | The page and what it says | A price shown outside the form; other fields | What a page's own handler sends; text in pictures; wording outside its rules; the server |
| **Rechecks** | From observation until dispatch, then about 0.13 s pass before the action | On admission at a gateway, once per authorisation | At dispatch, against the outgoing request | In the browser twice in the task that sends the form; on the command line when the steps are handed out |
| **Tolerates** | Nothing it watches: any recorded change stops the action and the page is read again | Any change of the page; no change of the call | Any change outside the card; white space, case and the way digits are written | Layout, classes, ids, scripts, adverts, form tokens, other spellings of an amount or a date; unknown sentences are reported |
| **Needs** | Browser instrumentation | A gateway in front of every tool | Control of the outgoing request | A saved page, or an isolated world in the browser |
| **Reported by its authors** | Adaptive attackers still trigger 1.5 to 2.2% of 1,000 trials | 0.60 to 3.28 ms per decision | 24 scenarios, no attack succeeded and none was wrongly blocked | See [attacks](attacks.md): many succeed |

The methods answer different questions, and one does not replace another. A gateway that compares the request catches
what a seal cannot see, namely a page's own handler that sends something else. A seal catches what a gateway cannot
see, namely a page that now says something else about the same request.

How the comparison is built: [methods.js](../../site/study/methods.js) holds the three methods as written down in the papers. It is not the
authors' code. Where a paper leaves something open, the reading that favours the other method was taken.
