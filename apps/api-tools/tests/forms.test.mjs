import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { compile } from "../bridge.mjs";
import { maskedName } from "../forms.mjs";
import { changes } from "../write-selection.mjs";

const setup = fileURLToPath(new URL("../setup.mjs", import.meta.url));
const base = "https://inventory.invalid/v1";
const FORM = "multipart/form-data";
const path = "/items/{id}/photos";
const binary = { type: "string", format: "binary" };
const form = {
  type: "object",
  properties: {
    caption: { type: "string", maxLength: 200 },
    photo: { ...binary, description: "private sample" },
    notes: { $ref: "#/components/schemas/Notes" },
    tags: { type: "array", maxItems: 3, items: { type: "string" } },
    rank: { type: "number" },
    main: { type: "boolean" },
  },
  required: ["caption"],
};
const encoding = { photo: { contentType: "image/png, image/jpeg" } };
const media = { schema: { $ref: "#/components/schemas/Upload" }, encoding };
const spec = {
  openapi: "3.1.0",
  paths: {
    [path]: {
      post: {
        operationId: "attach",
        parameters: [
          { name: "id", in: "path", required: true, schema: { type: "string" } },
          { name: "source", in: "query", schema: { type: "string" } },
        ],
        requestBody: { $ref: "#/components/requestBodies/Upload" },
      },
    },
  },
  components: {
    requestBodies: { Upload: { content: { [FORM]: media } } },
    schemas: { Upload: form, Notes: { type: "string", contentMediaType: "application/octet-stream" } },
  },
};
const png = Buffer.from("89504e470d0a1a0a0000000dff00fe", "hex");
const photo = { filename: "चाय shop.png", media_type: "image/png", base64: png.toString("base64") };
const notes = { filename: "stock.csv", media_type: "text/csv", text: "item,count\nचाय,4\n" };

function withForm(edit) {
  const doc = structuredClone(spec);
  edit(doc.components.schemas.Upload, doc.components.requestBodies.Upload.content, doc);
  return doc;
}
const offered = (doc) => changes("items", base, JSON.stringify(doc), false).options;

function local(t) {
  const dir = mkdtempSync(join(tmpdir(), "form-review-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const env = { HOME: dir, CHAUSAR_API_DIR: dir, PATH: process.env.PATH };
  const source = join(dir, "source.json");
  function choose(address, doc, answer, ...flags) {
    writeFileSync(source, JSON.stringify(doc));
    return spawnSync(process.execPath, [setup, ...flags], {
      input: ["items", "4", address, source, "1", answer, ""].join("\n"),
      encoding: "utf8",
      timeout: 5000,
      env,
    });
  }
  function install(address, doc = spec) {
    const result = choose(address, doc, "attach");
    assert.equal(result.status, 0, result.stderr);
    const dest = result.stdout.split("\n").find((line) => line.endsWith("/import.json"));
    const { args } = JSON.parse(readFileSync(dest, "utf8")).mcpServers.items;
    return { args, log: result.stdout, settings: readFileSync(args[2], "utf8") };
  }
  async function run(args, inputs, extra = {}) {
    const child = spawn(process.execPath, args, { env: { ...env, ...extra }, timeout: 10_000 });
    let output = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    const calls = inputs.map((input, id) => ({
      jsonrpc: "2.0",
      id,
      method: "tools/call",
      params: { name: "attach", arguments: input },
    }));
    child.stdin.end(calls.map((c) => JSON.stringify(c) + "\n").join(""));
    assert.equal((await once(child, "close"))[0], 0);
    const replies = output
      .trim()
      .split("\n")
      .map((s) => JSON.parse(s));
    assert.equal(replies.length, inputs.length);
    return replies;
  }
  return { dir, choose, install, run };
}

async function service(t, respond = (res) => res.end('{"ok":true}')) {
  const calls = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    calls.push({ method: req.method, url: req.url, headers: req.headers, raw: Buffer.concat(chunks) });
    respond(res, calls.length);
  });
  t.after(() => server.close());
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return { calls, address: "http://127.0.0.1:" + server.address().port + "/v1" };
}

// An independent parser reads back what the service received.
async function received({ headers, raw }) {
  const data = await new Response(raw, { headers: { "Content-Type": headers["content-type"] } }).formData();
  const parts = [];
  for (const [name, value] of data)
    parts.push(
      typeof value === "string"
        ? [name, value]
        : [name, value.name, value.type, Buffer.from(await value.arrayBuffer()).toString("hex")],
    );
  return parts;
}

test("form setup shows the exact schema, needs the exact name and saves only what was reviewed", (t) => {
  const { dir, choose, install } = local(t);
  for (const answer of ["", "yes", "Attach"]) {
    assert.equal(choose(base, spec, answer).status, 1);
    assert.deepEqual(readdirSync(dir), ["source.json"]);
  }
  const hindi = choose(base, spec, "", "--hi");
  assert.match(hindi.stdout, /जिस फ़ाइल को आप न पहचानें, उसे अस्वीकार करें/);
  assert.match(hindi.stdout, /JSON या फ़ॉर्म अपलोड/);
  const { log, settings } = install(base);
  assert.ok(log.includes(`WRITE · POST ${base}${path} · ${FORM}`));
  assert.match(log, /never opens a file path or a link/);
  assert.match(log, /"image\/jpeg"/);
  assert.doesNotMatch(log + settings, /private sample/);
  assert.doesNotMatch(settings, /components|\$ref/);
  const saved = JSON.parse(settings);
  assert.deepEqual(saved.writes, [{ operationId: "attach", path, method: "POST" }]);
  assert.deepEqual(saved.spec.paths[path].post.requestBody.content[FORM].encoding, encoding);
  const [tool] = compile(saved).values();
  assert.deepEqual(tool.info.inputSchema.required, ["id", "caption"]);
  assert.deepEqual(tool.info.inputSchema.properties.photo.properties.media_type.enum, [
    "image/png",
    "image/jpeg",
  ]);
  assert.equal(tool.info.inputSchema.properties.notes.properties.media_type.enum, undefined);
  assert.equal(tool.info.annotations.idempotentHint, false);
});

test("forms the review could not show in full are never offered", () => {
  assert.equal(offered(spec).length, 1);
  const field = (name, schema) => withForm((s) => (s.properties[name] = schema));
  for (const doc of [
    field("files", { type: "array", items: binary }),
    field("details", { type: "object", properties: { note: { type: "string" } } }),
    field("link", { type: "string", format: "uri" }),
    field("mode", { type: "string", default: "private" }),
    field("owner", { type: "string", readOnly: true }),
    field("cover", { ...binary, maxLength: 10 }),
    field("cover", { type: "string", contentEncoding: "base64", contentMediaType: "image/png" }),
    field("cover", { type: "string", contentMediaType: "image/*" }),
    field("access_token", { type: "string" }),
    field("userPin", { type: "string" }),
    field("password", binary),
    field("id", { type: "string" }),
    field('x"; filename="y', { type: "string" }),
    withForm((s) => (s.additionalProperties = true)),
    withForm((s) => (s.properties = {})),
    withForm((s) => (s.required = ["absent"])),
    withForm((s) => (s.allOf = [])),
    withForm((s, content) => (content["application/json"] = { schema: { type: "object" } })),
    ...[
      { photo: { contentType: "image/*" } },
      { photo: { contentType: "image/png; name=x" } },
      { photo: { contentType: "image/png", headers: { "X-Mode": {} } } },
      { photo: { contentType: "image/png\r\nX-Mode: y" } },
      { caption: { contentType: "text/plain" } },
      { absent: { contentType: "text/plain" } },
    ].map((value) => withForm((s, content) => (content[FORM].encoding = value))),
    withForm((s, content, doc) => (doc.openapi = "3.0.3")),
  ])
    assert.deepEqual(offered(doc), [], JSON.stringify(doc.components));
  const older = withForm((s, content, doc) => {
    doc.openapi = "3.0.3";
    s.properties.notes = binary;
  });
  assert.equal(offered(older).length, 1);
  for (const name of ["api_key", "refreshToken", "otp", "client_secret", "sessionCookie"])
    assert.ok(maskedName(name), name);
  for (const name of ["secretary", "keyboard", "pinned", "caption"]) assert.ok(!maskedName(name), name);
});

test("a form sends exactly the reviewed values and bytes, once, in schema order", async (t) => {
  const { calls, address } = await service(t);
  const { install, run } = local(t);
  const { args } = install(address);
  const caption = 'Tea\n--fake\nContent-Disposition: form-data; name="main"\n\ntrue';
  const full = {
    rank: 1.5,
    photo,
    main: false,
    tags: ["new", "नमस्ते"],
    notes,
    caption,
    source: "a & b",
    id: "A1",
  };
  const replies = await run(args, [full, { id: "A2", caption: "" }]);
  for (const reply of replies) assert.equal(reply.result.content[0].text, '{"ok":true}');
  assert.equal(calls.length, 2);
  const [first, second] = calls;
  assert.deepEqual([first.method, first.url], ["POST", "/v1/items/A1/photos?source=a+%26+b"]);
  assert.equal(Number(first.headers["content-length"]), first.raw.length);
  assert.deepEqual(await received(first), [
    ["caption", caption],
    ["photo", photo.filename, "image/png", png.toString("hex")],
    ["notes", "stock.csv", "text/csv", Buffer.from(notes.text).toString("hex")],
    ["tags", "new"],
    ["tags", "नमस्ते"],
    ["rank", "1.5"],
    ["main", "false"],
  ]);
  assert.deepEqual(await received(second), [["caption", ""]]);
  assert.notEqual(first.headers["content-type"], second.headers["content-type"]);
});

test("paths, links, hidden content and oversized forms are refused before anything is sent", async (t) => {
  const { calls, address } = await service(t);
  const { dir, install, run } = local(t);
  const { args } = install(address);
  const marker = join(dir, "private.csv");
  writeFileSync(marker, "synthetic-marker");
  const ok = { id: "A1", caption: "Tea" };
  const base64 = (value) => Buffer.from(value).toString("base64");
  const denied = [
    { id: "A1" },
    { ...ok, notes: marker },
    { ...ok, notes: "https://files.invalid/a.csv" },
    { ...ok, notes: { path: marker } },
    { ...ok, notes: { ...notes, url: "https://files.invalid/a.csv" } },
    { ...ok, headers: { Host: "elsewhere.invalid" } },
    { ...ok, body: { caption: "Tea" } },
    { ...ok, photo: { ...photo, media_type: "image/gif" } },
    ...[
      marker,
      "../a.csv",
      "a/b.csv",
      "a\\b.csv",
      "C:a.csv",
      ".env",
      'a".csv',
      "a\r\nX: y",
      "a\u202evsc.exe",
      "a\u200d.csv",
      "a.csv.",
      "",
    ].map((filename) => ({ ...ok, notes: { ...notes, filename } })),
    ...["text", "text/csv; charset=x", "text/csv\r\nX: y", "multipart/mixed"].map((media_type) => ({
      ...ok,
      notes: { ...notes, media_type },
    })),
    { ...ok, notes: { filename: "a.csv", media_type: "text/csv" } },
    { ...ok, notes: { ...notes, text: "" } },
    { ...ok, notes: { ...notes, base64: base64("x") } },
    // Text given first could imitate the lines for the real name and type.
    { ...ok, notes: { text: "a", filename: "a.csv", media_type: "text/csv" } },
    { ...ok, notes: { ...notes, text: "a\u202eb" } },
    { ...ok, notes: { ...notes, text: "a\r\nb" } },
    { ...ok, notes: { ...notes, text: "a\u{e0041}b" } },
    ...["%%%", "iVBORw", photo.base64 + "\n", base64("readable words")].map((value) => ({
      ...ok,
      photo: { ...photo, base64: value },
    })),
    { ...ok, notes: { filename: "a.csv", media_type: "text/csv", base64: photo.base64 } },
    { ...ok, caption: "Tea\u200b" },
    { ...ok, caption: "Tea\u0000" },
    { ...ok, caption: "\ud800" },
    { ...ok, caption: "x".repeat(201) },
    { ...ok, source: "Tea\u2066" },
    { ...ok, tags: [] },
    { ...ok, tags: ["a, b"] },
    { ...ok, tags: ["a", ""] },
    { ...ok, tags: ["a", "b", "c", "d"] },
    { ...ok, rank: 2 ** 60 },
    { ...ok, rank: "1" },
    { ...ok, caption: null },
    { ...ok, notes: { ...notes, text: "x".repeat(100_001) } },
    { ...ok, notes: { ...notes, text: "च".repeat(90_000) } },
  ];
  const replies = await run(args, denied);
  for (const [i, reply] of replies.entries()) {
    assert.equal(reply.result?.isError, true, JSON.stringify(denied[i]).slice(0, 200));
    assert.doesNotMatch(JSON.stringify(reply), /synthetic-marker/);
  }
  const [keyed] = await run(args, [ok], { CHAUSAR_SERVICE_TOKEN: "synthetic-marker" });
  assert.equal(keyed.result.isError, true);
  assert.deepEqual(calls, []);
  const optional = withForm((s) => {
    s.required = [];
    s.properties.tags.maxItems = 500;
  });
  const again = install(address, optional);
  const [nothing, many, most] = await run(again.args, [
    { id: "A1" },
    { id: "A1", tags: Array(101).fill("a") },
    { id: "A1", notes: { ...notes, text: "x".repeat(100_000) } },
  ]);
  assert.equal(nothing.result.isError, true);
  assert.equal(many.result.isError, true);
  assert.equal(most.result.content[0].text, '{"ok":true}');
  assert.equal(calls.length, 1);
});

test("a form is never redirected or retried and an unclear reply leaves the outcome uncertain", async (t) => {
  const { calls, address } = await service(t, (res, n) => {
    if (n === 1) res.writeHead(307, { Location: "/other" }).end();
    else if (n === 2) res.writeHead(503).end("private sample");
    else if (n === 3) res.destroy();
    else res.end("private sample");
  });
  const { install, run } = local(t);
  const { args } = install(address);
  const replies = await run(
    args,
    [1, 2, 3, 4].map((n) => ({ id: "A" + n, caption: "Tea", photo })),
  );
  assert.deepEqual(
    calls.map((c) => c.url),
    [1, 2, 3, 4].map((n) => `/v1/items/A${n}/photos`),
  );
  for (const reply of replies) {
    assert.equal(reply.error.code, -32000);
    assert.match(reply.error.message, /may have happened/);
    assert.doesNotMatch(JSON.stringify(reply), /private sample/);
  }
});
