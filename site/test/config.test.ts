import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";

const root = new URL("../../", import.meta.url);

test("every smoke path exists in the public folder", () => {
  const config = readFileSync(new URL("project.config", root), "utf8");
  const paths = config.match(/^SMOKE_PATHS="(.*)"$/m)?.[1]?.split(" ") ?? [];
  expect(paths.length).toBeGreaterThan(0);
  for (const path of paths) expect(existsSync(new URL(`site/public${path}`, root)), path).toBe(true);
});
