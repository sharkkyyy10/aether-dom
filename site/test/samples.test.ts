import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { samples } from "../tools/samples.ts";

test("the playground samples are the current fixture pages (npm run samples)", () => {
  const saved = readFileSync(new URL("../public/samples/index.json", import.meta.url), "utf8");
  expect(saved).toBe(samples());
  expect(JSON.parse(saved)).toHaveLength(30);
});
