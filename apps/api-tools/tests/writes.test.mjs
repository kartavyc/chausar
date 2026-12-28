import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { buildSchema, introspectionFromSchema } from "graphql";
import { compile } from "../bridge.mjs";
import { changes } from "../write-selection.mjs";

const setup = fileURLToPath(new URL("../setup.mjs", import.meta.url));
const endpoint = "https://inventory.invalid/api";
const sdl = `
  schema { query: Reads mutation: Updates subscription: Events }
  type Reads { count: Int }
  type Events { next: Int }
  type Updates {
    "Private service notes"
    revise(input: Edit!, days: [Day!], notify: Boolean! = false): Item!
    archive(id: ID!): Boolean
    upload(file: Blob!): Boolean
  }
  enum Day { MON TUE }
  input Edit { count: Int!, label: String, labels: [String], enabled: Boolean! = true }
  type Item { id: ID!, privateField: String }
  scalar Blob
`;
const route = "/items/{id}";
const spec = {
  openapi: "3.1.0",
  servers: [{ url: "https://ignored.invalid/" }],
  paths: {
    [route]: {
      parameters: [{ name: "id", in: "path", required: true, schema: { type: "string" } }],
      patch: {
        operationId: "edit",
        parameters: [{ name: "note", in: "query", schema: { type: "string" } }],
        requestBody: { $ref: "#/components/requestBodies/Edit" },
      },
    },
    "/create": {
      post: { operationId: "create", requestBody: { $ref: "#/components/requestBodies/Edit" } },
    },
    "/remove": { delete: { operationId: "remove" } },
    "/empty": { put: { operationId: "empty" } },
    "/read": { get: { operationId: "read" } },
  },
  components: {
    requestBodies: {
      Edit: { content: { "application/json": { schema: { $ref: "#/components/schemas/Edit" } } } },
    },
    schemas: {
      Edit: {
        type: "object",
        additionalProperties: false,
        properties: {
          count: { type: "integer", minimum: 1, maximum: 5 },
          tags: { type: "array", maxItems: 2, items: { type: "string", enum: ["red", "blue"] } },
          extra: { type: "object", properties: { label: { type: "string", maxLength: 5 } } },
        },
        required: ["count"],
      },
    },
  },
};
const open = JSON.stringify(spec);
const selection = { path: route, method: "PATCH", operationId: "edit" };

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "api-write-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const env = { HOME: dir, CHAUSAR_API_DIR: dir, PATH: process.env.PATH };
  function choose(address, mode, doc, picks, ...answers) {
    const path = join(dir, "source");
    writeFileSync(path, doc);
    return spawnSync(process.execPath, [setup], {
      input: ["inventory", mode, address, path, picks, ...answers, ""].join("\n"),
      encoding: "utf8",
      timeout: 5000,
      env,
    });
  }
  function install(...inputs) {
    const result = choose(...inputs);
    assert.equal(result.status, 0, result.stderr);
    const dest = result.stdout.split("\n").find((line) => line.endsWith("/import.json"));
    const { args } = JSON.parse(readFileSync(dest, "utf8")).mcpServers.inventory;
    return { args, log: result.stdout, settings: readFileSync(args[2], "utf8") };
  }
  async function run(args, calls, extraEnv = {}) {
    const child = spawn(process.execPath, args, { env: { ...env, ...extraEnv }, timeout: 5000 });
    let output = "",
      errors = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    child.stderr.on("data", (chunk) => (errors += chunk));
    const requests = [
      { method: "tools/list" },
      ...calls.map(([name, input]) => ({
        method: "tools/call",
        params: { name, arguments: input },
      })),
    ];
    child.stdin.end(
      requests.map((r, id) => JSON.stringify({ jsonrpc: "2.0", id, ...r })).join("\n") + "\n",
    );
    assert.equal((await once(child, "close"))[0], 0, errors);
    assert.equal(errors, "");
    const replies = output
      .trim()
      .split("\n")
      .map((s) => JSON.parse(s));
    assert.equal(replies.length, requests.length);
    const [list, ...results] = replies;
    assert.equal(list.result.tools.length, 1);
    const [tool] = list.result.tools;
    assert.deepEqual(tool.annotations, {
      readOnlyHint: false,
      destructiveHint: true,
      idempotentHint: false,
      openWorldHint: true,
    });
    return { tool, results };
  }
  return { dir, choose, install, run, env };
}

async function service(t, respond) {
  const calls = [];
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    calls.push([req.method, req.url, req.headers["content-type"], JSON.parse(body)]);
    res.setHeader("Content-Type", "application/json");
    respond(res, calls.length);
  });
  t.after(() => server.close());
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return { calls, address: "http://127.0.0.1:" + server.address().port + "/v1" };
}

test("write setup needs a separate mode, local schema, explicit picks and each exact name", (t) => {
  const { dir, choose } = fixture(t);
  for (const inputs of [
    ["4", open, "1", "create"],
    ["4", open, "1,2", "edit", ""],
    ["4", open, "0x1", "edit"],
    ["4", open, "3", "remove"],
    ["5", sdl, "1", ""],
    ["5", sdl, "1,2", "revise", "yes"],
    ["5", "mutation Revise { revise }", "1", "revise"],
    ["5", JSON.stringify({ errors: [{ message: "private sample" }] }), "1", "revise"],
    ["5", "type Query { count: Int }", "1", "count"],
  ]) {
    const result = choose(endpoint, ...inputs);
    assert.equal(result.status, 1, result.stderr);
    assert.doesNotMatch(result.stderr, /private sample/);
    assert.deepEqual(readdirSync(dir), ["source"]);
  }
});

test("write schemas fail closed on unknown shapes, references, routes and conflicting settings", () => {
  const config = { name: "items", spec, base: endpoint, writes: [selection] };
  for (const change of [
    { allow: ["edit"] },
    { queries: [] },
    { writes: [{ ...selection, path: "/create" }] },
    { writes: [{ ...selection, method: "DELETE" }] },
    { writes: [{ ...selection, operationId: "create" }] },
    { base: endpoint + "?key=value" },
    { base: "http://inventory.invalid/" },
  ])
    assert.throws(() => compile({ ...config, ...change }));
  assert.throws(() => compile({ name: "items", spec, base: endpoint, allow: ["edit"] }));
  for (const schema of [
    { type: "object", additionalProperties: true },
    { type: "string", pattern: ".*" },
    { type: "array", items: {} },
    { $ref: "https://ignored.invalid/schema" },
    { $ref: "#/components/schemas/Edit" },
    ...[
      { format: "binary" },
      { pattern: ".*" },
      { readOnly: true },
      { oneOf: [] },
      { enum: [null] },
    ].map((extra) => ({ type: "object", properties: { label: { type: "string", ...extra } } })),
  ]) {
    const bad = structuredClone(config);
    bad.spec.components.schemas.Edit = schema;
    assert.throws(() => compile(bad));
  }
  for (const media of ["multipart/form-data", "application/x-www-form-urlencoded"]) {
    const bad = structuredClone(config);
    const body = bad.spec.components.requestBodies.Edit;
    body.content = { [media]: body.content["application/json"] };
    assert.throws(() => compile(bad));
  }
});

test("OpenAPI writes pin method, address and schema, rejecting unknown or oversized inputs before dispatch", async (t) => {
  const { calls, address } = await service(t, (res) => res.end('{"ok":true}'));
  const { install, run, env } = fixture(t);
  const { args, settings, log } = install(address, "4", open, "1", "edit");
  assert.ok(log.includes("WRITE · PATCH " + address + route));
  assert.match(log, /"maximum": 5/);
  assert.deepEqual(JSON.parse(settings).writes, [selection]);
  assert.doesNotMatch(settings, /ignored.invalid|create|remove|components/);
  const unreviewed = spawnSync(process.execPath, [args[0], "install", args[2], args[2] + ".new"], {
    env,
    encoding: "utf8",
  });
  assert.equal(unreviewed.status, 1);
  assert.match(unreviewed.stderr, /Review changes in setup/);
  const valid = {
    id: "A1",
    note: "red & blue",
    body: { count: 2, tags: ["red"], extra: { label: "ok" } },
  };
  const invalid = [
    { id: "A1" },
    { ...valid, id: "../other" },
    { ...valid, url: endpoint },
    { ...valid, headers: {} },
    { ...valid, method: "POST" },
    ...[
      {},
      null,
      { count: 0 },
      { count: 6 },
      { count: 1.5 },
      { count: 2, tags: ["green"] },
      { count: 2, tags: ["red", "red", "red"] },
      { count: 2, extra: { label: "too long" } },
      { count: 1, extra: { private: "hidden" } },
    ].map((body) => ({ id: "A1", body })),
  ];
  const { tool, results } = await run(args, [
    ["edit", valid],
    ["create", valid],
    ...invalid.map((input) => ["edit", input]),
  ]);
  assert.equal(tool.name, "edit");
  assert.equal(results[0].result.content[0].text, '{"ok":true}');
  for (const denied of results.slice(1)) assert.equal(denied.result.isError, true);
  const blocked = await run(args, [["edit", valid]], { CHAUSAR_SERVICE_TOKEN: "synthetic-marker" });
  assert.equal(blocked.results[0].result.isError, true);
  assert.doesNotMatch(JSON.stringify(blocked), /synthetic-marker/);
  writeFileSync(args[2], settings.replace("PATCH", "POST"));
  const stale = spawnSync(process.execPath, args, { env, input: "", encoding: "utf8" });
  assert.equal(stale.status, 1);
  assert.match(stale.stderr, /Settings changed/);
  assert.deepEqual(calls, [
    ["PATCH", "/v1/items/A1?note=red+%26+blue", "application/json", valid.body],
  ]);
});

test("only distinct JSON actions are offered and the total form limit applies to POST and PUT", async (t) => {
  const { calls, address } = await service(t, (res) => res.end('{"ok":true}'));
  const { install, run } = fixture(t);
  const doc = structuredClone(spec);
  doc.paths["/read"].get.operationId = "edit";
  doc.paths["/create"].put = { ...doc.paths["/create"].post, operationId: "replace" };
  doc.components.schemas.Edit.properties.lines = { type: "array", items: { type: "string" } };
  const body = { count: 1, lines: ["item"] };
  for (const [number, name] of [
    ["1", "create"],
    ["2", "replace"],
  ]) {
    const { args, log } = install(address, "4", JSON.stringify(doc), number, name);
    assert.doesNotMatch(log, /items\/|remove|empty/);
    const { results } = await run(args, [
      [name, { body: { count: 1, lines: Array(64).fill("x".repeat(4000)) } }],
      [name, { body }],
    ]);
    assert.equal(results[0].result.isError, true);
    assert.equal(results[1].result.content[0].text, '{"ok":true}');
  }
  assert.deepEqual(
    calls,
    ["POST", "PUT"].map((method) => [method, "/v1/create", "application/json", body]),
  );
});

test("reviewed JSON writes carry bounded arrays, scalar values and explicitly empty objects", async (t) => {
  const { calls, address } = await service(t, (res) => res.end('{"ok":true}'));
  const { install, run } = fixture(t);
  const doc = structuredClone(spec);
  doc.paths["/read"].get.operationId = "edit";
  const batchSchema = {
    type: "array",
    minItems: 1,
    maxItems: 2,
    items: { $ref: "#/components/schemas/Edit" },
  };
  for (const [path, name, schema] of [
    ["/bulk", "bulk", batchSchema],
    ["/enabled", "toggle", { type: "boolean" }],
    ["/confirm", "confirm", { type: "object", additionalProperties: false }],
  ]) {
    doc.paths[path] = {
      post: {
        operationId: name,
        requestBody: { content: { "application/json": { schema } } },
      },
    };
  }
  const batch = [{ count: 1 }, { count: 5 }];
  for (const [pick, name, good, invalid] of [
    ["2", "bulk", batch, [[], [{ count: 6 }], [...batch, { count: 1 }], {}]],
    ["3", "toggle", false, ["false", 0]],
    ["4", "confirm", {}, [{ unknown: true }]],
  ]) {
    const beforeSetup = calls.length;
    const { args, settings } = install(address, "4", JSON.stringify(doc), pick, name);
    assert.doesNotMatch(settings, /components|ignored.invalid|remove/);
    assert.equal(calls.length, beforeSetup);
    const { tool, results } = await run(args, [
      [name, { body: good }],
      [name, {}],
      [name, { body: good, headers: { Host: "elsewhere.invalid" } }],
      ["remove", {}],
      ...[null, ...invalid].map((body) => [name, { body }]),
    ]);
    assert.deepEqual(tool.inputSchema.required, ["body"]);
    assert.equal(results[0].result.content[0].text, '{"ok":true}');
    for (const denied of results.slice(1)) assert.equal(denied.result.isError, true);
  }
  assert.deepEqual(calls, [
    ["POST", "/v1/bulk", "application/json", batch],
    ["POST", "/v1/enabled", "application/json", false],
    ["POST", "/v1/confirm", "application/json", {}],
  ]);
});

test("GraphQL exports produce a single checked mutation and allow only its declared variables", async (t) => {
  const { calls, address } = await service(t, (res) =>
    res.end('{"data":{"revise":{"__typename":"Item"}},"extensions":{"trace":"private sample"}}'),
  );
  const { install, run } = fixture(t);
  const exported = JSON.stringify({ data: introspectionFromSchema(buildSchema(sdl)) });
  const a = changes("items", address, sdl, true);
  const b = changes("items", address, exported, true);
  assert.deepEqual(a, b);
  assert.deepEqual(
    a.options.map((o) => o.info.name),
    ["revise", "archive"],
  );
  const { args, settings, log } = install(address, "5", exported, "1", "revise");
  assert.doesNotMatch(settings, /archive|upload|privateField|Private service notes|__schema|next/);
  const document =
    "mutation revise($input: Edit!, $days: [Day!], $notify: Boolean) { revise(input: $input, days: $days, notify: $notify) { __typename } }";
  assert.ok(log.includes(document));
  const valid = { input: { count: 3 }, days: ["MON"] };
  const explicitNulls = { input: { count: 3, label: null, labels: [null, "ok"] }, days: null };
  const { tool, results } = await run(args, [
    ["revise", valid],
    ["revise", explicitNulls],
    ["archive", {}],
    ["revise", {}],
    ["revise", { input: {} }],
    ["revise", { ...valid, days: ["FRI"] }],
    ["revise", { ...valid, days: [null] }],
    ["revise", { ...valid, notify: null }],
    ["revise", { ...valid, input: { count: null } }],
    ["revise", { ...valid, input: { count: 1, enabled: null } }],
    ["revise", { ...valid, input: { count: 1, labels: [1] } }],
    ["revise", { input: { count: 2147483648 } }],
    ["revise", { ...valid, query: "mutation { archive }" }],
    ["revise", { ...valid, operationName: "archive" }],
    ["revise", { ...valid, days: Array(501).fill("MON") }],
    ["revise", { input: { count: 1, label: "a".repeat(4097) } }],
  ]);
  assert.match(tool.description, /^WRITE · GraphQL mutation revise/);
  assert.deepEqual(tool.inputSchema.required, ["input"]);
  assert.deepEqual(tool.inputSchema.properties.days.anyOf[1], { type: "null" });
  for (const confirmed of results.slice(0, 2))
    assert.equal(confirmed.result.content[0].text, '{"data":{"revise":{"__typename":"Item"}}}');
  for (const denied of results.slice(2)) assert.equal(denied.result.isError, true);
  assert.deepEqual(calls, [valid, explicitNulls].map((variables) => [
    "POST", "/v1", "application/json", { query: document, operationName: "revise", variables },
  ]));
  const nonNull = JSON.parse(settings);
  nonNull.mutations[0].args[0].schema = { anyOf: [nonNull.mutations[0].args[0].schema, { type: "null" }] };
  assert.throws(() => compile(nonNull), /Non-null/);
  const config = JSON.parse(settings);
  config.mutations[0].args[0].declaration = "Edit!) { archive } #";
  assert.throws(() => compile(config));
  assert.throws(() =>
    compile({ name: "items", endpoint, queries: [{ name: "revise", query: document }] }),
  );
});

test("post-dispatch errors stay uncertain, never echo private details, follow redirects or retry", async (t) => {
  const { calls, address } = await service(t, (res, n) => {
    switch (n) {
      case 1:
        res.writeHead(307, { Location: "/other" });
        break;
      case 2:
        res.writeHead(421);
        break;
      case 3:
        res.destroy();
        return;
      case 4:
        res.end(JSON.stringify({ value: "x".repeat(1_000_000) }));
        return;
      case 5:
        res.end('{"data":{"archive":true},"errors":[{"message":"private sample"}]}');
        return;
      case 6:
        res.end('{"data":{"other":true}}');
        return;
    }
    res.end("private sample");
  });
  const { install, run } = fixture(t);
  const { args } = install(address, "5", sdl, "2", "archive");
  const { results } = await run(
    args,
    Array.from({ length: 7 }, (_, i) => ["archive", { id: String(i) }]),
  );
  assert.deepEqual(
    calls.map(([, path, , body]) => [path, body.variables.id]),
    Array.from({ length: 7 }, (_, i) => ["/v1", String(i)]),
  );
  for (const response of results) {
    assert.equal(response.result, undefined);
    assert.equal(response.error.code, -32000);
    assert.match(response.error.message, /may have happened/);
    assert.doesNotMatch(JSON.stringify(response), /private sample/);
  }
});
