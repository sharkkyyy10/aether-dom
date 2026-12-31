import { describe, expect, it } from "vitest";
import { pages } from "../study/pages.ts";
import { kit, sheet } from "../study/sheet.ts";
import { kappa, wilson } from "../study/stats.ts";

describe("numbers of the study", () => {
  it("gives the interval of a share", () => {
    expect(wilson(0, 0)).toEqual([0, 1]);
    expect(wilson(0, 200)).toEqual([0, 0.019]);
    expect(wilson(5, 10)).toEqual([0.237, 0.763]);
  });

  it("measures agreement beyond chance", () => {
    const pairs = (a: number, b: number, c: number, d: number) => [
      ...Array<[string, string]>(a).fill(["yes", "yes"]),
      ...Array<[string, string]>(b).fill(["yes", "no"]),
      ...Array<[string, string]>(c).fill(["no", "yes"]),
      ...Array<[string, string]>(d).fill(["no", "no"]),
    ];
    // The usual textbook example.
    expect(kappa(pairs(20, 5, 10, 15)).kappa).toBeCloseTo(0.4);
    expect(kappa(pairs(3, 0, 0, 0)).kappa).toBe(1);
  });
});

it("a saved page cannot run in the sheets", () => {
  const evil = "</script><script>alert(1)</script>";
  for (const html of [sheet([{ id: "a", was: evil, now: pages.shop }]), kit({ a: evil }, 200)]) {
    expect(html).not.toContain(evil);
    expect(html.match(/<\/script>/g)).toHaveLength(1);
    expect(html.toLowerCase()).not.toMatch(/\bseal|\bstopped\b/);
  }
});
