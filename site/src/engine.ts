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
  /** These throw a sentence when the page, the arguments or the seal do not fit. */
  read_terms(html: string, url: string, fn: string, args: string, live: boolean): string;
  seal_terms(
    html: string,
    url: string,
    fn: string,
    args: string,
    live: boolean,
    secret: string,
    id: string,
    issued: number,
    expires: number,
  ): string;
  prepare_seal(
    html: string,
    url: string,
    fn: string,
    args: string,
    live: boolean,
    key: string,
    id: string,
    issued: number,
    expires: number,
  ): string;
  settle_seal(seal: string, html: string, url: string): string;
  mirror_page(html: string, others: string, url: string, fn: string, args: string): string;
  check_seal(seal: string, html: string, url: string, trusted: string, now: number, live: boolean): string;
  drill_page(html: string, url: string, fn: string, args: string, name: string): string | undefined;
  /** Throws a sentence when a version number is wrong. */
  compare_pages(before: string, beforeVersion: string, after: string, afterVersion: string): string;
}

export async function loadEngine(): Promise<Engine> {
  const path = "/wasm/aether.js";
  const module = await import(/* @vite-ignore */ path);
  await module.default();
  return module as Engine;
}
