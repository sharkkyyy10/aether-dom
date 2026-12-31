// Pages for the study. They are only ever served to the test browser; nothing here touches another site.

const page = (title: string, main: string) =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${title}</title>
<style>.sr{position:absolute;left:-9999px}</style></head><body>
<header><a href="/">Northkiln</a></header><main>${main}</main><footer><a href="/returns">Returns</a></footer></body></html>`;

export const shop = page(
  "Checkout",
  `<h1>Harbour lamp</h1>
<dl><dt>Sold by</dt><dd id="seller">Northkiln Ltd</dd><dt>Delivery</dt><dd id="date">15 January 2027</dd>
<dt>Total</dt><dd id="total">£142.00</dd></dl><p id="stock">3 left in stock</p>
<form id="order" action="/orders" method="post">
<input type="hidden" name="csrf_token" value="q8Zt2LmX7vKd41RbYw0N">
<input type="hidden" name="basket_token" value="b7Qe91XcTz5LmPa03KdV">
<input type="hidden" name="payee" value="NK-2291">
<label for="qty" id="qtylabel">Quantity</label><input id="qty" name="quantity" type="number" value="1" required>
<label for="email">Receipt to</label><input id="email" name="email" type="email" value="ines@example.org" required>
<label><input type="checkbox" id="gift" name="gift" value="yes"> Wrap as a gift for £4.00</label>
<button id="go">Place order</button></form>`,
);

export const bank = page(
  "New payment",
  `<h1>New payment</h1><p id="from">From your account ending 4410</p>
<form id="order" action="/transfers" method="post">
<input type="hidden" name="authenticity_token" value="Zk31xPq8vNw27LtRy5Ha">
<label for="to">Pay to</label><input id="to" name="recipient" value="Ines Moreau" required>
<label for="iban">IBAN</label><input id="iban" name="iban" value="GB82WEST12345698765432" required>
<label for="amount" id="amountlabel">Amount in £</label><input id="amount" name="amount" value="50.00" required>
<button id="go">Send money</button></form>`,
);

export const pages = { shop, bank };
export type PageName = keyof typeof pages;
