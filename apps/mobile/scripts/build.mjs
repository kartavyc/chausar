import { mkdirSync, copyFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
const root = fileURLToPath(new URL("../", import.meta.url));
const out = process.argv.includes("--ui")
  ? join(root, "../../ui/dist/phone")
  : join(root, "dist");
mkdirSync(out, { recursive: true });
for (const file of [
  "index.html",
  "app.mjs",
  "session-controller.mjs",
  "phone-lock.mjs",
  "phone.css",
]) {
  copyFileSync(join(root, "src/app", file), join(out, file));
}
copyFileSync(join(root, "../../ui/public/icon.svg"), join(out, "icon.svg"));
writeFileSync(
  join(out, "manifest.webmanifest"),
  JSON.stringify({
    name: "Chausar",
    short_name: "Chausar",
    start_url: "./",
    scope: "./",
    display: "standalone",
    background_color: "#fbfbfa",
    theme_color: "#16181b",
    icons: [{ src: "icon.svg", type: "image/svg+xml", sizes: "any" }],
  }),
);
