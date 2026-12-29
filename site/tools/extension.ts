// Builds the browser extension: node tools/extension.ts [OUT_DIR]
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import { phonePage, relay } from "./addresses.ts";

const here = fileURLToPath(new URL("../extension", import.meta.url));
const site = fileURLToPath(new URL("..", import.meta.url));

export async function buildExtension(out: string, env = { relay, phonePage }) {
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  for (const name of ["content", "background", "panel"]) {
    await build({
      configFile: false,
      root: site,
      publicDir: false,
      logLevel: "warn",
      define: {
        "import.meta.env.VITE_RELAY": JSON.stringify(env.relay),
        "import.meta.env.VITE_PHONE": JSON.stringify(env.phonePage),
      },
      plugins: [
        {
          name: "engine-without-address",
          // The engine gets its bytes from the background, so its own way to find them would only confuse the bundler.
          transform: (code, id) =>
            id.endsWith("/wasm/aether.js")
              ? code.replace(/new URL\([^)]*import\.meta\.url\)/, "undefined")
              : undefined,
        },
      ],
      build: {
        outDir: out,
        emptyOutDir: false,
        target: "es2022",
        modulePreload: false,
        lib: { entry: `${here}/${name}.ts`, formats: ["iife"], name: "aether", fileName: () => `${name}.js` },
      },
    });
  }
  for (const file of ["page.js", "panel.html", "panel.css"]) await cp(`${here}/${file}`, `${out}/${file}`);
  for (const size of [16, 48, 128]) await cp(`${site}/public/icon-${size}.png`, `${out}/icon-${size}.png`);
  await cp(`${site}/public/wasm/aether_bg.wasm`, `${out}/aether_bg.wasm`);
  await cp(`${site}/../LICENSE`, `${out}/LICENSE`);
  const { version } = JSON.parse(await readFile(`${site}/package.json`, "utf8"));
  const manifest = JSON.parse(await readFile(`${here}/manifest.json`, "utf8"));
  await writeFile(`${out}/manifest.json`, `${JSON.stringify({ ...manifest, version }, null, 2)}\n`);
}

if (process.argv[1] === fileURLToPath(import.meta.url))
  await buildExtension(process.argv[2] ?? `${site}/dist-extension`);
