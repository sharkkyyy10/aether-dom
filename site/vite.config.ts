import { defineConfig } from "vitest/config";
import { relay } from "./tools/addresses.ts";

// Used by src/channel.ts and by the content policies of both pages.
process.env.VITE_RELAY = relay;

// `frame-ancestors` only works as a real header: inside a <meta> policy browsers ignore it and log an error.
const FRAME_HEADERS = { "Content-Security-Policy": "frame-ancestors 'none'", "X-Frame-Options": "DENY" };

export default defineConfig({
  define: { __MOONSHOT__: JSON.stringify(process.env.MOONSHOT !== "0") },
  build: {
    target: "es2022",
    assetsInlineLimit: 0,
    sourcemap: false,
    rollupOptions: { input: ["index.html", "phone.html"] },
  },
  preview: { headers: FRAME_HEADERS },
  test: { include: ["test/**/*.test.ts"] },
});
