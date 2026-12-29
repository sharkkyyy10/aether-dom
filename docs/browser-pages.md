# Pages built by scripts

`aether fetch` never runs scripts. For a page that scripts build, let a browser do that work and read the
finished document from it:

```sh
chromium --headless=new --remote-debugging-port=9222 --user-data-dir=/tmp/aether-profile about:blank &
curl -s http://127.0.0.1:9222/json          # copy webSocketDebuggerUrl of the entry with type "page"
aether fetch https://example.com/app --cdp ws://127.0.0.1:9222/devtools/page/ID
```

The tab opens the address unless it already shows it, so a page that needs a login can be prepared by hand
in a window without `--headless`. The command waits for the load event and then until the document has kept
its length for 0.8 seconds, within the usual limit of 10 seconds. `robots.txt` applies as usual.

Anyone who can reach the debugging port controls that browser. Keep it on `127.0.0.1` and use a separate
profile, as above.

## Manual test

1. In `fixtures/devtools`, run `python3 -m http.server 4398 --bind 127.0.0.1`.
2. `aether fetch http://127.0.0.1:4398/app.html` prints no functions: the source only says "Loading".
3. With `--cdp` it prints `search` and `export_orders`, and a table with two orders.

The automatic test replays `fixtures/devtools/session.json`, which was recorded from Chromium during step 3.
Content inside shadow roots and frames is not read.
