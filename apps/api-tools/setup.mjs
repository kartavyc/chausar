// Read an existing service description and offer only explicit operations.
// All configuration stays on disk. Setup contacts a service only to load a GraphQL
// schema, in modes 7 and 8, after the owner confirms the address.
import { createHash } from "node:crypto";
import { createInterface } from "node:readline";
import { closeSync, constants, fstatSync, mkdtempSync, openSync, readSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
const hindi =
  process.argv.includes("--hi") ||
  /^hi([_.-]|$)/i.test(
    process.env.LC_ALL || process.env.LC_MESSAGES || process.env.LANG || "",
  );
const t = (en, hi) => (hindi ? hi : en);
const lines = createInterface({ input: process.stdin, output: process.stdout });
const input = lines[Symbol.asyncIterator]();
async function ask(question) {
  process.stdout.write(question + " ");
  const result = await input.next();
  if (result.done) throw Error(t("Cancelled", "रद्द किया गया"));
  return result.value.trim();
}
function safe(s) {
  return String(s).replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, " ");
}
function localSchema(path) {
  try {
    const fd = openSync(path, constants.O_RDONLY | constants.O_NONBLOCK);
    try {
      const file = fstatSync(fd);
      if (file.isFile() && file.size <= 8_000_000) {
        // Detect growth during the read without allocating beyond the limit.
        const contents = Buffer.alloc(file.size + 1);
        let offset = 0;
        while (offset < contents.length) {
          const bytes = readSync(fd, contents, offset, contents.length - offset, null);
          if (bytes === 0) return contents.toString("utf8", 0, offset);
          offset += bytes;
        }
      }
    } finally {
      closeSync(fd);
    }
  } catch {
    // Keep private file paths out of errors.
  }
  throw Error(
    t(
      "Check that the local file is readable and under 8 MB.",
      "देखें कि स्थानीय फ़ाइल पढ़ी जा सकती है और 8 MB से छोटी है।",
    ),
  );
}
async function describe(mode, open) {
  const path = (
    await ask(
      open
        ? t(
            "Where is the OpenAPI JSON or YAML file?",
            "OpenAPI JSON या YAML फ़ाइल का पथ लिखें।",
          )
        : mode !== "2"
          ? t(
              "Local schema file (SDL or introspection JSON)? Setup will not contact the service.",
              "स्थानीय स्कीमा फ़ाइल (SDL या इंट्रोस्पेक्शन JSON) का पथ लिखें। सेटअप सेवा से संपर्क नहीं करेगा।",
            )
          : "Where is the file with your named queries?",
    )
  )
    .replace(/^(['"])(.*)\1$/, "$2")
    .replaceAll("\\ ", " ");
  return localSchema(path);
}
async function main() {
  console.log(
    t(
      "Connect an API to Chausar\nUse a service you trust. Keep passwords and tokens out of this form.",
      "Chausar से API जोड़ें\nकेवल भरोसेमंद सेवा चुनें। यहाँ पासवर्ड या टोकन न लिखें।",
    ),
  );
  const name = await ask(
    t(
      "Short name, starting with a letter (no spaces)?",
      "छोटा नाम लिखें। अंग्रेज़ी अक्षर से शुरू करें और खाली जगह न छोड़ें।",
    ),
  );
  if (!/^[A-Za-z][A-Za-z0-9_]{0,62}$/.test(name))
    throw Error(
      t(
        "Use letters, digits and underscores only.",
        "केवल अंग्रेज़ी अक्षर, अंक और अंडरस्कोर लिखें।",
      ),
    );
  const mode = await ask(
    t(
      "Reads only · 1 OpenAPI, 2 saved GraphQL queries, 3 local GraphQL schema.\nChanges requiring review · 4 OpenAPI writes (JSON or form uploads), 5 local GraphQL mutations, 6 OpenAPI DELETE (may permanently delete data).\nLoad the GraphQL schema from the service · 7 choose reads, 8 choose mutations requiring review. Choose a number.",
      "केवल पढ़ने के लिए · 1 OpenAPI, 2 सहेजी हुई GraphQL क्वेरी, 3 स्थानीय GraphQL स्कीमा।\nसमीक्षा वाले बदलावों के लिए · 4 OpenAPI (JSON या फ़ॉर्म अपलोड), 5 स्थानीय GraphQL म्यूटेशन, 6 OpenAPI DELETE (डेटा हमेशा के लिए हट सकता है)।\nसेवा से GraphQL स्कीमा लोड करें · 7 रीड क्वेरी चुनें, 8 समीक्षा वाले म्यूटेशन चुनें। नंबर चुनें।",
    ),
  );
  if (!["1", "2", "3", "4", "5", "6", "7", "8"].includes(mode))
    throw Error(t("Choose 1 to 8.", "1 से 8 तक चुनें।"));
  const open = mode === "1" || mode === "4" || mode === "6";
  const address = await ask(
    open
      ? t(
          "Base address including any API prefix?",
          "API प्रीफ़िक्स सहित मूल पता लिखें।",
        )
      : t("GraphQL endpoint address?", "GraphQL सेवा का पता लिखें।"),
  );
  const url = URL.canParse(address) && new URL(address);
  if (
    !url ||
    (url.protocol !== "https:" &&
      !(url.protocol === "http:" && url.hostname === "127.0.0.1")) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  )
    throw Error(
      t(
        "Use a clean HTTPS address without credentials.",
        "बिना लॉगिन जानकारी वाला HTTPS पता लिखें।",
      ),
    );
  const raw =
    mode === "7" || mode === "8"
      ? await (await import("./introspect.mjs")).confirmSchema(url.href, ask, t)
      : await describe(mode, open);
  const config = { name };
  if (["4", "5", "6", "8"].includes(mode)) {
    const { chooseChanges } = await import("./write-selection.mjs");
    Object.assign(
      config,
      await chooseChanges(name, url.href, raw, !open, ask, t, mode === "6"),
    );
  } else if (mode === "1") {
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
  } else if (mode === "3" || mode === "7") {
    const { chooseQueries } = await import("./discovery.mjs");
    Object.assign(config, {
      endpoint: address,
      queries: await chooseQueries(raw, ask, t),
    });
  } else {
    const { readQueries } = await import("./imports.mjs");
    const schemaPath = await ask(
      "Schema file (SDL or introspection JSON), or Return for standard variables?",
    );
    const offered = readQueries(
      raw,
      schemaPath ? localSchema(schemaPath) : "",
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
  const content = JSON.stringify(config, null, 2);
  writeFileSync(settings, content, {
    flag: "wx",
    mode: 0o600,
  });
  const bridge = join(dirname(fileURLToPath(import.meta.url)), "bridge.mjs");
  const args = [bridge, "install", settings, dest];
  if (config.writes || config.mutations || config.deletes)
    args.push(createHash("sha256").update(content).digest("hex"));
  execFileSync(process.execPath, args, {
    stdio: ["ignore", "inherit", "inherit"],
  });
  console.log(
    t(
      "\nIn Chausar open Connections → MCP tools → Import MCP settings. Choose a settings file and paste this path.\n",
      "\nChausar में कनेक्शन → MCP टूल → MCP सेटिंग आयात करें खोलें। सेटिंग फ़ाइल चुनें और यह पथ पेस्ट करें।\n",
    ) +
      dest +
      t(
        "\nReview the chosen server before connecting. Keep this folder and the bridge in place.",
        "\nजोड़ने से पहले चुना हुआ सर्वर जाँचें। इस फ़ोल्डर और ब्रिज को यहीं रखें।",
      ),
  );
}
main()
  .catch((e) => {
    console.error(
      e instanceof SyntaxError
        ? "The file must be JSON."
        : e.status
          ? t(
              "Correct the settings and try again.",
              "सेटिंग ठीक करके फिर कोशिश करें।",
            )
          : safe(e.message),
    );
    process.exitCode = 1;
  })
  .finally(() => lines.close());
