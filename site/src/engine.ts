// Loads the WebAssembly engine from public/wasm, where scripts/wasm.sh puts it.

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

export interface Region {
  id: string;
  kind: string;
  at: string;
  functions: string[];
}

export interface Page {
  view(budget: number): string;
  expand(id: string, budget: number): string | undefined;
  regions(): string;
  free(): void;
}

export interface Engine {
  Page: new (html: string, url: string) => Page;
  estimate_tokens(text: string): number;
  /** Throws a sentence when a version number is wrong. */
  compare_pages(before: string, beforeVersion: string, after: string, afterVersion: string): string;
}

export async function loadEngine(): Promise<Engine> {
  const path = "/wasm/aether.js";
  const module = await import(/* @vite-ignore */ path);
  await module.default();
  return module as Engine;
}
