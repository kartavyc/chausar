import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";
import { uiNotices } from "../scripts/ui-licences.mjs";

// In development the page is served by Vite and everything else by a running engine.
const engine = process.env.CHAUSAR_URL ?? "http://127.0.0.1:4680";

export default defineConfig({
  plugins: [
    react(),
    tailwindcss(),
    {
      name: "chausar-ui-notices",
      apply: "build",
      generateBundle() {
        this.emitFile({
          type: "asset",
          fileName: "assets/third-party-notices.txt",
          source: uiNotices().text,
        });
      },
    },
  ],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  server: {
    port: Number(process.env.PORT ?? 5180),
    strictPort: true,
    // Several people work in this folder: one half-written area should not cover everyone's app.
    // The error is in this terminal and in the browser's console.
    hmr: { overlay: false },
    proxy: Object.fromEntries(
      ["/rpc", "/api", "/files", "/health", "/pair"].map((p) => [
        p,
        { target: engine, ws: p === "/rpc", bypass: p === "/pair" ? undefined : spa },
      ]),
    ),
  },
  build: { target: "es2023", sourcemap: true, chunkSizeWarningLimit: 900 },
  test: { include: ["tests/unit/**/*.test.{ts,tsx}"], environment: "node" },
});

/** `/files` is both a screen and the engine's download route: pages come from us, bytes from the engine. */
function spa(req: { headers: { accept?: string } }) {
  return req.headers.accept?.includes("text/html") ? "/index.html" : undefined;
}
