// Read an existing service description and offer only explicit operations.
// All configuration stays on disk. The first network request happens in Chausar.
import { createInterface } from "node:readline";
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { homedir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
const lines = createInterface({ input: process.stdin, output: process.stdout });
const input = lines[Symbol.asyncIterator]();
async function ask(question) {
  process.stdout.write(question + " ");
  const result = await input.next();
  if (result.done) throw Error("Cancelled");
  return result.value.trim();
}
function safe(s) {
  return String(s).replace(/[\x00-\x1f\x7f-\x9f]/g, " ");
}
async function main() {
  console.log(
    "Connect an API to Chausar\nUse a service you trust. Keep passwords and tokens out of this form.",
  );
  const name = await ask("Short name, starting with a letter (no spaces)?");
  if (!/^[A-Za-z][A-Za-z0-9_]{0,62}$/.test(name))
    throw Error("Use letters, digits and underscores only.");
  const mode = await ask(
    "1 for OpenAPI JSON or YAML, 2 for saved GraphQL queries?",
  );
  if (!["1", "2"].includes(mode)) throw Error("Choose 1 or 2.");
  const address = await ask(
    mode === "1"
      ? "Base address including any API prefix?"
      : "GraphQL endpoint address?",
  );
  const url = new URL(address);
  if (
    (url.protocol !== "https:" &&
      !(url.protocol === "http:" && url.hostname === "127.0.0.1")) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  )
    throw Error("Use a clean HTTPS address without credentials.");
  const path = (
    await ask(
      mode === "1"
        ? "Where is the OpenAPI JSON or YAML file?"
        : "Where is the file with your named queries?",
    )
  )
    .replace(/^(['"])(.*)\1$/, "$2")
    .replaceAll("\\ ", " ");
  const raw = readFileSync(path, "utf8");
  const config = { name };
  if (mode === "1") {
    const { openDocument } = await import("./imports.mjs");
    const spec = openDocument(raw);
    const choices = Object.entries(spec.paths ?? {}).filter(
      ([, item]) => item?.get?.operationId,
    );
    if (!choices.length)
      throw Error("No GET operations with names were found.");
    for (const [i, [path, item]] of choices.entries())
      console.log(safe(i + 1 + ". " + item.get.operationId + " · GET " + path));
    const picks = await ask(
      "Which numbers may Chausar use? Separate them with commas.",
    );
    const allow = picks
      .split(",")
      .map((n) => choices[Number(n) - 1]?.[1].get.operationId);
    if (!allow.every(Boolean)) throw Error("Use only the numbers shown.");
    Object.assign(config, { base: address, spec, allow });
  } else {
    const { readQueries } = await import("./imports.mjs");
    const schemaPath = await ask(
      "Schema file (SDL or introspection JSON), or Return for standard variables?",
    );
    const offered = readQueries(
      raw,
      schemaPath ? readFileSync(schemaPath, "utf8") : "",
    );
    offered.forEach((q, i) =>
      console.log(
        safe(
          i + 1 + ". " + q.name + " · " + Object.keys(q.variables).join(", "),
        ),
      ),
    );
    const picks = await ask(
      "Choose the numbers to expose, separated by commas.",
    );
    const queries = [
      ...new Set(picks.split(",").map((n) => offered[Number(n) - 1])),
    ];
    if (!queries.every(Boolean)) throw Error("Use only the numbers shown.");
    Object.assign(config, { endpoint: address, queries });
  }
  const out = mkdtempSync(
    join(process.env.CHAUSAR_API_DIR || homedir(), "chausar-" + name + "-"),
  );
  const settings = join(out, "settings.json"),
    dest = join(out, "import.json");
  writeFileSync(settings, JSON.stringify(config, null, 2), {
    flag: "wx",
    mode: 0o600,
  });
  const bridge = join(dirname(fileURLToPath(import.meta.url)), "bridge.mjs");
  execFileSync(process.execPath, [bridge, "install", settings, dest], {
    stdio: ["ignore", "inherit", "inherit"],
  });
  console.log(
    "\nIn Chausar open Connections → MCP tools → Import MCP settings. Choose a settings file and paste this path.\n" +
      dest +
      "\nReview the chosen server before connecting. Keep this folder and the bridge in place.",
  );
}
main()
  .catch((e) => {
    console.error(
      e instanceof SyntaxError
        ? "The file must be JSON."
        : e.status
          ? "Correct the settings and try again."
          : safe(e.message),
    );
    process.exitCode = 1;
  })
  .finally(() => lines.close());
