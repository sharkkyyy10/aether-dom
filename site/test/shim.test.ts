import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { expect, test } from "vitest";

const read = (path: string) => readFileSync(new URL(`../public/${path}`, import.meta.url), "utf8");
const source = read("aether-shim.js");
const contract = JSON.parse(read("samples/northkiln/.well-known/agent-contract.json"));

interface Tool {
  name: string;
  description: string;
  inputSchema: unknown;
  execute: (input: Record<string, unknown>) => unknown;
}

/** Runs the shim in a page that has no forms and only the API given. */
async function load(where: "navigator" | "document" | "global", versions = "3") {
  const registered = new Map<string, Tool>();
  const api = {
    registerTool(tool: Tool, options?: { signal?: AbortSignal }) {
      if (registered.has(tool.name)) throw new Error(`${tool.name} is taken`);
      registered.set(tool.name, tool);
      options?.signal?.addEventListener("abort", () => registered.delete(tool.name));
    },
  };
  const document = {
    readyState: "complete",
    forms: [],
    currentScript: { dataset: { versions } },
    ...(where === "document" && { modelContext: api }),
  };
  const navigator = where === "navigator" ? { modelContext: api } : {};
  const globals = where === "global" ? { toolManager: api } : {};
  const fetch = async () => ({ json: async () => contract });
  new Function("globalThis", "document", "navigator", "fetch", source)(globals, document, navigator, fetch);
  const settle = () => new Promise((ok) => setTimeout(ok, 5));
  await settle();
  return { api, registered, settle };
}

const search = (calls: unknown[]): Tool => ({
  name: "search",
  description: "Search products.",
  inputSchema: {},
  execute: (input) => {
    calls.push(input);
    return "found";
  },
});

test("the shim stays under 2 kB", () => {
  expect(gzipSync(source, { level: 9 }).length).toBeLessThanOrEqual(2048);
});

test("an old name calls the new tool with translated parameters, on every version of the API", async () => {
  for (const where of ["navigator", "document", "global"] as const) {
    const { api, registered, settle } = await load(where);
    const calls: unknown[] = [];
    api.registerTool(search(calls));
    await settle();
    const alias = registered.get("search_v1");
    expect(alias?.description).toMatch(/^Deprecated: use search\. /);
    expect(alias?.inputSchema).toEqual(contract.history[2].tools.search_v1.inputSchema);
    expect(alias?.execute({ q: "mug" })).toBe("found");
    expect(calls).toEqual([{ query: "mug" }]);
    expect([...registered.keys()].sort()).toEqual(["search", "search_v1"]);
  }
});

test("removed tools stay removed, and old aliases run out", async () => {
  const { api, registered, settle } = await load("navigator", "1");
  api.registerTool(search([]));
  await settle();
  expect([...registered.keys()]).toEqual(["search"]);
  expect(registered.has("legacy_cart")).toBe(false);
});

test("an alias goes away and comes back with its tool", async () => {
  const { api, registered, settle } = await load("navigator");
  const life = new AbortController();
  api.registerTool(search([]), { signal: life.signal });
  await settle();
  expect(registered.size).toBe(2);
  life.abort();
  expect(registered.size).toBe(0);
  api.registerTool(search([]));
  await settle();
  expect(registered.has("search_v1")).toBe(true);
});

test("without the API the shim does nothing", () => {
  const fetch = () => {
    throw new Error("no request expected");
  };
  new Function("globalThis", "document", "navigator", "fetch", source)({}, {}, {}, fetch);
});
