// The approval slip: the terms of an action in words, and what differs from the last time.

export interface Terms {
  page: string;
  fn: string;
  effect: string;
  button: string;
  method: string;
  to: string;
  sends: { name: string; value?: string; held?: "secret" | "rotating"; says?: string; hidden?: boolean }[];
  facts: { kind: string; label?: string; value: string }[];
}

export interface Shape {
  Seal: { id: string; issued: number; expires: number; terms: Terms; key: string; sig: string };
  Mirror: { comparable: boolean; gaps: { what: string; yours: string; others: string }[] };
  Settlement: { outcome: "confirmed" | "different" | "failed" | "unknown"; notes: string[] };
}

/** Makes characters visible that would reorder or hide text. */
export const plain = (s: string) =>
  s.replace(
    /(?!\ufe0f)[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/gu,
    (c) => `[U+${c.codePointAt(0)?.toString(16).toUpperCase().padStart(4, "0")}]`,
  );

export function rows(terms: Terms): [string, string][] {
  const facts = terms.facts.map((f): [string, string] => [
    f.label || ({ title: "About", prose: "Also says" }[f.kind] ?? "Says"),
    f.value,
  ]);
  const sends = terms.sends.map((s): [string, string] => [
    s.hidden ? `${s.name} (hidden)` : s.name,
    s.held === "rotating"
      ? "form token, may change"
      : s.held === "secret"
        ? "secret, not recorded"
        : [s.value || "empty", s.says && s.says !== s.value ? `(${s.says})` : ""].join(" ").trim(),
  ]);
  return [["Button", terms.button], ["Goes to", terms.to || "decided by a script"], ...facts, ...sends].map(
    ([k = "", v = ""]) => [plain(k), plain(v)],
  );
}

/** The amount to show in large type: a total when the page states one. */
export function headline(terms: Terms): string | undefined {
  const money = terms.facts.filter((f) => f.kind === "money");
  const total = money.filter((f) => /\b(total|to pay|amount due|montant)\b/i.test(f.label ?? ""));
  const pick = total.length > 0 ? total.at(-1) : money.length === 1 ? money[0] : undefined;
  return pick && plain(pick.value);
}

/** The site, for people: the host without "www". */
export const site = (page: string) => new URL(page).host.replace(/^www\./, "");

/** What stayed the same at a site so far. `null` marks a value that differs from order to order. */
export type Habit = Record<string, string | null>;

export interface Since {
  first: boolean;
  changes: { what: string; was?: string; now: string }[];
}

export const habitKey = (terms: Terms) => `${new URL(terms.page).origin} ${terms.fn}`;

/** The parts of an order that decide who gets the money. Amounts and dates are expected to change. */
function lasting(terms: Terms): Record<string, string> {
  const out: Record<string, string> = { destination: terms.to };
  for (const s of terms.sends) if (s.hidden && !s.held) out[`hidden ${s.name}`] = s.value ?? "";
  for (const f of terms.facts) if (f.kind === "party") out[f.label || "party"] = f.value;
  return out;
}

export function since(habit: Habit | undefined, terms: Terms): Since {
  if (!habit) return { first: true, changes: [] };
  const changes: Since["changes"] = [];
  for (const [what, now] of Object.entries(lasting(terms))) {
    const was = habit[what];
    if (was === undefined) changes.push({ what, now });
    else if (was !== null && was !== now) changes.push({ what, was, now });
  }
  return { first: false, changes };
}

export function learn(habit: Habit | undefined, terms: Terms): Habit {
  const now = lasting(terms);
  const out: Habit = { ...habit };
  for (const [what, value] of Object.entries(now)) {
    out[what] = habit && what in habit && habit[what] !== value ? null : value;
  }
  return out;
}
