// Draws the social card and the icons. Run `npm run og` after changing the wording; the PNG is committed.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const font = (path: string) =>
  readFileSync(new URL(`../node_modules/@fontsource/${path}`, import.meta.url)).toString("base64");
const html = `<!doctype html><style>
@font-face{font-family:G;src:url(data:font/woff2;base64,${font("space-grotesk/files/space-grotesk-latin-600-normal.woff2")})}
@font-face{font-family:M;src:url(data:font/woff2;base64,${font("jetbrains-mono/files/jetbrains-mono-latin-400-normal.woff2")})}
body{margin:0;width:1200px;height:630px;box-sizing:border-box;padding:72px;background:#06080B;color:#D7E3EA;font:26px/1.6 M;
background-image:linear-gradient(#5CE1E614 1px,transparent 1px),linear-gradient(90deg,#5CE1E614 1px,transparent 1px);background-size:40px 40px}
h1{font:600 84px/1.05 G;margin:28px 0 44px;color:#fff;letter-spacing:-2px}b{color:#5CE1E6;font-weight:400}i{color:#FFB547;font-style:normal}
</style><b>&lt;aether-dom&gt;</b><h1>Every website<br>becomes an API</h1>
<div><i>search</i>(query: string)</div><div><i>filter</i>(price_max: number)</div><div><i>add_to_cart</i>(sku: string, qty: number)</div>`;
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.setContent(html);
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: fileURLToPath(new URL("../public/og.png", import.meta.url)) });
const icon = readFileSync(new URL("../public/favicon.svg", import.meta.url), "utf8");
for (const size of [16, 48, 128, 192, 512]) {
  await page.setViewportSize({ width: size, height: size });
  // Phones round the corners themselves.
  const drawn = size > 128 ? icon.replace('rx="6"', 'rx="0"') : icon;
  await page.setContent(`<style>body{margin:0}svg{display:block;width:100vw}</style>${drawn}`);
  await page.screenshot({
    path: fileURLToPath(new URL(`../public/icon-${size}.png`, import.meta.url)),
    omitBackground: true,
  });
}
await browser.close();
