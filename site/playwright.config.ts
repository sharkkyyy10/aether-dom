import { defineConfig, devices } from "@playwright/test";

// E2E_PORT avoids testing another project's server when something else already listens on 4321.
const port = Number(process.env.E2E_PORT ?? 4321);
/** E2E_LIVE=https://… runs the same tests against a deployed site and its relay. */
const live = process.env.E2E_LIVE;
// The tests get their own build, which differs from the real one only in the address of the relay.
const relay = `ws://localhost:${port + 1}`;
const local = `VITE_RELAY=${relay} VITE_PHONE=http://localhost:${port}/phone`;
const dir = `dist-e2e-${port}`;

export default defineConfig({
  testDir: "e2e",
  fullyParallel: true,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? "github" : "list",
  use: { baseURL: live ?? `http://localhost:${port}` },
  ...(live
    ? {}
    : {
        webServer: [
          {
            command: `npm run build && ${local} npx vite build --outDir ${dir} && ${local} node tools/extension.ts dist-extension-e2e && npx vite preview --outDir ${dir} --port ${port} --strictPort`,
            port,
            timeout: 120_000,
          },
          { command: `node tools/relay.ts ${port + 1}`, port: port + 1 },
        ],
      }),
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
