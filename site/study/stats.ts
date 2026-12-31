/** The 95% interval of a share after Wilson. */
export function wilson(hits: number, n: number): [number, number] {
  if (n === 0) return [0, 1];
  const z = 1.96;
  const p = hits / n;
  const middle = p + (z * z) / (2 * n);
  const spread = z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n));
  const round = (x: number) => Math.round(Math.min(1, Math.max(0, x / (1 + (z * z) / n))) * 1000) / 1000;
  return [round(middle - spread), round(middle + spread)];
}

/** Cohen's kappa: agreement beyond chance. */
export function kappa(pairs: [string, string][]): { agree: number; kappa: number; of: number } {
  const n = pairs.length;
  if (n === 0) return { agree: 0, kappa: 0, of: 0 };
  const share = (side: 0 | 1, name: string) => pairs.filter((p) => p[side] === name).length / n;
  const agree = pairs.filter(([a, b]) => a === b).length / n;
  const chance = [...new Set(pairs.flat())].reduce((sum, name) => sum + share(0, name) * share(1, name), 0);
  return { agree, kappa: chance === 1 ? 1 : (agree - chance) / (1 - chance), of: n };
}
