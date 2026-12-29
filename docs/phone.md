# Approve on your phone

The browser extension holds every payment until you have approved it on your phone. Your phone shows what the page
says, signs it, and the browser sends exactly that or nothing. It works on sites that know nothing about it, and it
does not matter whether you or an agent pressed the button.

## Set it up

1. Download `aether-extension.zip` from the [latest release](https://github.com/sharkkyyy10/aether-dom/releases/latest)
   and unpack it into a folder that you keep.
2. Open `chrome://extensions` in Chrome, Edge or Brave (version 137 or later), switch on **Developer mode**, choose
   **Load unpacked** and pick the folder.
3. Open the extension, choose **Pair a phone**, and scan the QR code with your phone's camera.
4. Compare the six digits on both screens and confirm in the browser.
5. On the phone, choose **Wake this phone when something waits**. On an iPhone, first add the page to the home screen
   and pair from there with **Copy the link instead**; Apple allows notifications only for such pages.

The phone needs no app: the approval page is a web page that keeps its key on the phone.

## Four checks around one payment

| Check | Question | What you see |
|---|---|---|
| **Mirror** | Do other visitors get the same deal? | "Without your account the page says £129.00. You are shown £142.00." |
| **Memory** | Is this the recipient from last time? | "Hidden payee was NK-2291 and is now XX-9917." |
| **Guard** | Is the page still what you approved when the button is pressed? | Nothing is sent, and the difference is named |
| **Settlement** | Does the page afterwards say what you approved? | "Approved GBP 142.00, the page says GBP 162.00" |

**Mirror** fetches the address of the page once more without cookies and compares the amounts of the same action. It
is skipped when the address contains something like a token, and it says nothing when the page needs a login or is
built by scripts. A gap can have a good reason, such as a discount code.

**Memory** stays on the phone. It looks at the destination, hidden fields and named parties. A value that differs from
order to order, such as an order number, is reported once and then no longer.

**Settlement** reads the next page for up to ten seconds and answers `confirmed`, `different`, `failed` or `unknown`.
It reports a mismatch; it cannot undo a payment. On the command line:

```sh
aether settle seal.json confirmation.html      # exit code 0 only when the approved amount is confirmed
aether mirror mine.html others.html --fn place_order
```

The extension keeps a receipt for each approval in a hash chain. **Save receipts** writes the file that
`aether audit` checks.

## What is held

The extension looks at buttons, submitted forms, and forms that a script sends with `form.submit()`. The engine then
decides what the action does. **Ask before payments** holds what spends
money. That includes a button such as "Finish" or "Confirm" on a page that states a total. **Ask before anything that changes
something** also holds actions such as posting or deleting. When a button says "Pay now" but cannot be read, for
example because it is in a shadow root, it stays shut.

## How the two talk

- The QR code holds a random 256-bit secret. Everything between browser and phone is encrypted with AES-GCM under a
  key derived from it.
- The [relay](../relay/index.js) passes the encrypted messages on. It learns that two devices talk, when, how much and
  from which addresses, and it keeps the last message for each side for ten minutes. It cannot read or change them.
- The phone makes an Ed25519 key that cannot be exported. The browser remembers its public key when you confirm the
  six digits, and accepts no other signature. Pairing stops when two phones answer the same code.
- The phone signs the text that it draws the slip from. An approval works once, for ten minutes, for one page and one
  action.
- A wake-up call carries no content. Google, Apple or Mozilla deliver it and learn that something waits.
- The phone is told when approvals are turned off or the browser is unpaired.

## Run your own relay

```sh
bash scripts/deploy-relay.sh     # one Cloudflare worker with a Durable Object
cd site
export VITE_RELAY=wss://your-relay.example VITE_PHONE=https://your-site.example/phone
npm run build                    # the site in dist, the extension in dist-extension
```

`npm run relay` starts one on your machine.

## Limits

- An agent that controls the whole browser, for example through DevTools, can turn the extension off or send requests
  without pressing a button. The phone is told when approvals are turned off the regular way, not when the extension
  is removed. To hold such an agent, give it no saved cards and use `aether redeem` in front of its tools.
- Payments that a site makes without a button or a form are not seen: a saved card charged by a background request, a
  payment sheet of the browser or the operating system, or a button in another app.
- A payment form inside a frame from another company is judged by what that frame says.
- After the approval, the extension checks what the form sends. When a script handles the button, it cannot see what
  the script sends; settlement is then the check that is left.
- Whoever has your unlocked phone can approve. Whoever photographs the QR code before you scan it can answer first;
  compare the digits.
- A button that only says "Continue" or "Next" is not held, even if it pays.
- Words that mark a payment are known in English and French, with some in German, Spanish, Italian and Dutch.
- The tests run the real extension in Chromium against an emulated phone. The wake-up call was tested with Chrome's
  push service. Physical phones have not been tested.
