// What the parts of the extension say to each other.
import type { Shape } from "../src/slip.ts";

export type Mode = "off" | "payments" | "changes";

/** Kept in chrome.storage.local, which content scripts can read. Secrets are elsewhere, in IndexedDB. */
export interface Settings {
  mode: Mode;
  paired: boolean;
}

export type Request =
  | { t: "engine" }
  | { t: "key" }
  | { t: "mirror"; url: string }
  | { t: "pending" }
  | { t: "outcome"; id: string; terms?: string | undefined; outcome: string; notes: string[] }
  | { t: "settled"; id: string; settlement: Shape["Settlement"] };

/** Goes through a port, so that closing the page takes the question back. */
export interface Ask {
  id: string;
  text: string;
  mirror?: Shape["Mirror"] | undefined;
}

export type Answer = { seal: string } | { refused: string };

export interface Pending {
  id: string;
  seal: string;
}
