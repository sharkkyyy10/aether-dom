// Writes public/samples/index.json from fixtures/pages: npm run samples
import { readdirSync, readFileSync, writeFileSync } from "node:fs";

const pages = new URL("../../fixtures/pages/", import.meta.url);

export function samples(): string {
  const list = readdirSync(pages)
    .filter((f) => f.endsWith(".html"))
    .sort()
    .map((f) => {
      const html = readFileSync(new URL(f, pages), "utf8");
      return { page: f.replace(/\.html$/, ""), html };
    });
  return `${JSON.stringify(list)}\n`;
}

if (import.meta.main) writeFileSync(new URL("../public/samples/index.json", import.meta.url), samples());
