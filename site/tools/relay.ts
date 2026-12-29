// Runs the relay on this machine: node tools/relay.ts [PORT]
import { fileURLToPath } from "node:url";
import { convertV4MiniflareOptions, Miniflare } from "miniflare";

export const localRelay = (port = 0) =>
  new Miniflare(
    convertV4MiniflareOptions({
      modules: [{ type: "ESModule", path: fileURLToPath(new URL("../../relay/index.js", import.meta.url)) }],
      modulesRoot: fileURLToPath(new URL("../../relay", import.meta.url)),
      compatibilityDate: "2026-11-01",
      durableObjects: { BOX: { className: "Box", useSQLite: true } },
      host: "127.0.0.1",
      port,
    }),
  );

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const relay = localRelay(Number(process.argv[2] ?? 8787));
  console.log(String(await relay.ready));
}
