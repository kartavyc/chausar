import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { compile } from "../bridge.mjs";
import { changes } from "../write-selection.mjs";

const setup = fileURLToPath(new URL("../setup.mjs", import.meta.url));
const bridge = fileURLToPath(new URL("../bridge.mjs", import.meta.url));
const base = "https://inventory.invalid/v1";
const path = "/stores/{store}/items/{id}";
const entry = { operationId: "remove", method: "DELETE", path };
const name = "chausar_api_delete_remove";
const id = {
  name: "id",
  in: "path",
  required: true,
  schema: { type: "integer", minimum: 1 },
};
const item = {
  parameters: [{ ...id, name: "store", schema: { type: "string" } }],
  delete: {
    operationId: "remove",
    parameters: [id],
    description: "private sample",
  },
};
const spec = { openapi: "3.1.0", paths: { [path]: item } };
const config = { name: "stock", base, spec, deletes: [entry] };

function local(t) {
  const dir = mkdtempSync(join(tmpdir(), "delete-review-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const run = (args, input, extra = {}) =>
    spawnSync(process.execPath, args, {
      encoding: "utf8",
      input,
      timeout: 5000,
      env: {
        PATH: process.env.PATH,
        HOME: dir,
        CHAUSAR_API_DIR: dir,
        ...extra,
      },
    });
  return { dir, run };
}

test("delete setup is separate, bilingual, cancellable and pins only selected routes", (t) => {
  const { dir, run } = local(t);
  const source = join(dir, "source.json");
  const raw = JSON.stringify({
    ...spec,
    paths: {
      ...spec.paths,
      "/other/{id}": { delete: { operationId: "other", parameters: [id] } },
      "/items": { delete: { operationId: "bulk" } },
    },
  });
  writeFileSync(source, raw);
  assert.deepEqual(changes("stock", base, raw, false).options, []);
  const choose = (mode, answer, hi = false) =>
    run(
      [setup, ...(hi ? ["--hi"] : [])],
      ["stock", mode, base, source, "1", answer, ""].join("\n"),
    );
  for (const [mode, answer] of [
    ["4", "remove"],
    ["6", ""],
    ["6", "remove"],
    ["6", "DELETE other"],
  ]) {
    assert.equal(choose(mode, answer).status, 1);
    assert.deepEqual(readdirSync(dir), ["source.json"]);
  }
  const hindi = choose("6", "", true);
  assert.match(hindi.stdout, /हमेशा के लिए/);
  assert.match(hindi.stdout, /DELETE remove/);
  const accepted = choose("6", "DELETE remove");
  assert.equal(accepted.status, 0, accepted.stderr);
  assert.ok(accepted.stdout.includes("DESTRUCTIVE · DELETE " + base + path));
  assert.match(accepted.stdout, /owner must review each request/);
  assert.doesNotMatch(accepted.stdout, /bulk|private sample/);
  const installed = accepted.stdout.split("\n").find((line) => line.endsWith("/import.json"));
  const { args } = JSON.parse(readFileSync(installed, "utf8")).mcpServers.stock;
  const saved = readFileSync(args[2], "utf8");
  assert.deepEqual(JSON.parse(saved).deletes, [entry]);
  assert.doesNotMatch(saved, /private sample|other|bulk|requestBody/);
  assert.equal(run([bridge, "install", args[2], installed + ".new"], "").status, 1);
  writeFileSync(args[2], saved.replace("items", "orders"));
  assert.match(run(args, "").stderr, /Settings changed/);
});

test("unsafe selections never become a delete tool", () => {
  for (const change of [
    { writes: [] },
    { mutations: [] },
    { queries: [] },
    { allow: [] },
    { endpoint: base },
    { base: base + "?token=sample" },
    { base: "http://inventory.invalid" },
    { deletes: [{ ...entry, method: "PATCH" }] },
    { deletes: [entry, entry] },
    { deletes: [{ ...entry, operationId: "other" }] },
  ])
    assert.throws(() => compile({ ...config, ...change }));
  assert.throws(() => compile({ name: "stock", base, spec, writes: [entry] }));
  for (const extra of [
    { requestBody: null },
    { requestBody: { content: { "application/json": {} } } },
    { servers: [{ url: "https://other.invalid" }] },
    { callbacks: {} },
    { parameters: [] },
    { parameters: [id, id] },
    ...[
      { in: "query" },
      { in: "header" },
      { required: false },
      { schema: { type: "boolean" } },
      { schema: { type: "array", items: { type: "string" } } },
      { style: "matrix" },
      { schema: { $ref: "https://other.invalid" } },
    ].map((p) => ({ parameters: [{ ...id, ...p }] })),
  ]) {
    const bad = {
      ...spec,
      paths: { [path]: { ...item, delete: { ...item.delete, ...extra } } },
    };
    assert.throws(() => compile({ ...config, spec: bad }));
  }
  const shadowed = {
    ...spec,
    paths: {
      ...spec.paths,
      "/stores/{store}/items/all": { delete: { operationId: "removeAll" } },
    },
  };
  assert.deepEqual(changes("stock", base, JSON.stringify(shadowed), false, true).options, []);
  const ambiguous = {
    ...spec,
    paths: { ...spec.paths, "/read": { get: { operationId: "remove" } } },
  };
  assert.deepEqual(changes("stock", base, JSON.stringify(ambiguous), false, true).options, []);
});

// Substitute both Node transports before the bridge loads. No socket, DNS,
// service or token is needed to exercise its actual JSON-RPC dispatch path.
const transport = `
import http from "node:http";
import https from "node:https";
import {syncBuiltinESMExports} from "node:module";
import {EventEmitter} from "node:events";
import {Readable} from "node:stream";
http.request = https.request = (url, options, respond) => {
  const req = new EventEmitter();
  req.end = (body) => {
    console.error(JSON.stringify([url.href, options.method, options.agent, options.headers, body]));
    const statusCode = Number(url.pathname.split("/").pop());
    if (statusCode === 500) return req.emit("error", Error("private sample"));
    const response = Readable.from(statusCode === 204 ? [] : [Buffer.from([200, 202].includes(statusCode) ? '{"ok":true}' : 'private sample')]);
    respond(Object.assign(response, {statusCode}));
  };
  return req;
};
syncBuiltinESMExports();
`;

test("only a matching owner-reviewed destination dispatches once, without a body or redirects", (t) => {
  const { run, dir } = local(t);
  const settings = join(dir, "settings.json");
  const raw = JSON.stringify(config);
  writeFileSync(settings, raw);
  const target = (id) => base + "/stores/east/items/" + id;
  const reviewed = (id) => ({
    store: "east",
    id,
    _chausarReviewedDelete: target(id),
  });
  const invalid = [
    { store: "east", id: 204 },
    { ...reviewed(204), id: 205 },
    { ...reviewed(204), body: {} },
    { ...reviewed(204), method: "POST" },
    { ...reviewed(204), key: "custom" },
    { ...reviewed(204), store: ".." },
    { ...reviewed(204), store: "a/b" },
    reviewed(0),
    reviewed("204"),
  ];
  const codes = [204, 200, 201, 202, 307, 421, 500, 503];
  const lines = [
    { method: "tools/list" },
    ...[...invalid, ...codes.map(reviewed)].map((args) => ({
      method: "tools/call",
      params: { name, arguments: args },
    })),
  ].map((msg, id) => JSON.stringify({ id, jsonrpc: "2.0", ...msg }));
  const result = run(
    [
      "--import",
      "data:text/javascript," + encodeURIComponent(transport),
      bridge,
      "serve",
      settings,
      createHash("sha256").update(raw).digest("hex"),
    ],
    lines.join("\n") + "\n",
  );
  assert.equal(result.status, 0, result.stderr);
  assert.doesNotMatch(result.stdout, /private sample/);
  const parse = (out) =>
    out
      .trim()
      .split("\n")
      .map((s) => JSON.parse(s));
  const [list, ...replies] = parse(result.stdout);
  const [tool] = list.result.tools;
  assert.equal(tool.name, name);
  assert.deepEqual(tool.inputSchema.required, ["store", "id"]);
  assert.equal(tool.inputSchema.additionalProperties, false);
  assert.deepEqual(Object.keys(tool.inputSchema.properties), ["store", "id"]);
  assert.equal(tool.annotations.destructiveHint, true);
  assert.equal(tool.annotations.idempotentHint, false);
  assert.equal(replies.length, invalid.length + codes.length);
  for (const denied of replies.splice(0, invalid.length)) assert.equal(denied.result.isError, true);
  assert.equal(replies.shift().result.content[0].text, '{"status":204}');
  assert.equal(replies.shift().result.content[0].text, '{"ok":true}');
  for (const uncertain of replies) assert.equal(uncertain.error.code, -32000);
  assert.deepEqual(
    parse(result.stderr),
    codes.map((code) => [target(code), "DELETE", false, { Accept: "application/json" }, null]),
  );
});
