// What the extension keeps about the paired phone and about past approvals.
import type { Push } from "../src/channel.ts";

/** The approval page. */
export const PAGE = import.meta.env.VITE_PHONE as string;

export interface Phone {
  secret: string;
  /** Public key whose signature counts. */
  key: string;
  name: string;
  /** What the phone calls this browser. */
  self: string;
  push?: Push | undefined;
}

/** One line of the ledger, in the order that crates/aether-cli/src/seal.rs writes it. */
export interface Receipt {
  n: number;
  time: number;
  seal: string;
  outcome: string;
  seal_sha256: string;
  terms_sha256: string;
  changes?: string[];
  prev: string;
}
