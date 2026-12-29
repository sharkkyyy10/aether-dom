# Security

Please report security problems privately through GitHub: open the **Security** tab of this repository and choose **Report a vulnerability**. Include the version, the input that triggers the problem and what you expected.

You should get an answer within seven days. Please do not open a public issue before a fix is available.

## Scope notes

- The command line fetches only the URL you give it, over `http` or `https`, with a size limit and a timeout. It never runs page scripts.
- The site playground runs in your browser. Pages you paste are not uploaded.
- Page content is untrusted input. Text in an intent graph comes from the page, so an agent must treat it as data, not as instructions.
- A way to change what an approved action does while its seal still holds is a security problem. The [known limits](docs/seals.md#limits) are not.
- The relay only sees encrypted messages. A way for it, or for anyone without the pairing secret, to read or forge one is a security problem, and so is a payment that passes the extension while a button or form is used. The [known limits](docs/phone.md#limits) are not.
