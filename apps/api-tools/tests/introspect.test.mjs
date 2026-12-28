import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { buildSchema, graphqlSync, parse } from "graphql";
import { confirmSchema, loadSchema } from "../introspect.mjs";

const setup = fileURLToPath(new URL("../setup.mjs", import.meta.url));
const schema = buildSchema(`
  directive @oneOf on INPUT_OBJECT
  input Filter { shop: ID!, days: [Int!] }
  input Pick @oneOf { id: ID, code: String }
  type Item { id: ID!, count: Int }
  type Query { "Private service notes" stock(filter: Filter!): [Item!]!, find(by: Pick!): Item }
  type Mutation { revise(id: ID!, count: Int!): Item, erase(id: ID!): Boolean }
`);
const answer = (query, using = schema) => JSON.stringify(graphqlSync({ schema: using, source: query }));
const isSchemaRequest = (source) => {
  const [operation] = parse(source).definitions;
  assert.equal(operation.operation, "query");
  const fields = operation.selectionSet.selections.map((s) => s.name.value);
  return fields.length === 1 && fields[0] === "__schema";
};

async function service(t, respond) {
  const calls = [];
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    const payload = body ? JSON.parse(body) : {};
    calls.push({ method: req.method, url: req.url, headers: req.headers, ...payload });
    respond(res, payload);
  });
  t.after(() => {
    server.closeAllConnections();
    server.close();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return { calls, address: `http://127.0.0.1:${server.address().port}/graphql` };
}

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "schema-load-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  async function run(args, lines, extra = {}) {
    const child = spawn(process.execPath, args, {
      env: { HOME: dir, CHAUSAR_API_DIR: dir, PATH: process.env.PATH, ...extra },
      timeout: 8000,
    });
    let stdout = "",
      stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    child.stdin.on("error", () => {});
    child.stdin.end([...lines, ""].join("\n"));
    const [status] = await once(child, "close");
    return { status, stdout, stderr };
  }
  const choose = (mode, address, answers, extra, flags = []) =>
    run([setup, ...flags], ["stock", mode, address, ...answers], extra);
  return { dir, run, choose };
}

test("a schema is loaded once confirmed, and only the reviewed read is installed", async (t) => {
  const { calls, address } = await service(t, (res, { query }) =>
    res.end(isSchemaRequest(query) ? answer(query) : '{"data":{"stock":[{"id":"7","count":2}]}}'),
  );
  const { run, choose } = fixture(t);
  const result = await choose("7", address, ["LOAD", "1"]);
  assert.equal(result.status, 0, result.stderr);
  assert.ok(result.stdout.includes(`Setup will ask ${address} to describe its schema`));
  assert.match(result.stdout, /No key will be sent/);
  assert.match(result.stdout, /1\. query stock.*Private service notes/);
  assert.match(result.stdout, /Unsupported query find/);
  assert.match(result.stdout, /Unsupported mutation revise/);
  // This service can describe exclusive inputs, so setup asked a second time.
  assert.equal(calls.length, 2);
  for (const call of calls) {
    assert.equal(call.method, "POST");
    assert.equal(call.url, "/graphql");
    assert.equal(call.headers.authorization, undefined);
    assert.deepEqual(call.variables, {});
    assert.ok(isSchemaRequest(call.query));
  }
  const dest = result.stdout.split("\n").find((line) => line.endsWith("/import.json"));
  const { args } = JSON.parse(readFileSync(dest, "utf8")).mcpServers.stock;
  const settings = readFileSync(args[2], "utf8");
  assert.equal(JSON.parse(settings).endpoint, address);
  assert.doesNotMatch(settings, /Private service notes|revise|erase|__schema/);
  const input = { filter: { shop: "a", days: [1] } };
  const messages = [
    { id: 1, method: "tools/list" },
    { id: 2, method: "tools/call", params: { name: "erase", arguments: { id: "7" } } },
    { id: 3, method: "tools/call", params: { name: "stock", arguments: input } },
  ];
  const served = await run(
    args,
    messages.map((m) => JSON.stringify(m)),
  );
  const [list, denied, stock] = served.stdout
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line).result);
  assert.deepEqual(
    list.tools.map((tool) => tool.name),
    ["stock"],
  );
  assert.equal(denied.isError, true);
  assert.match(stock.content[0].text, /"count":2/);
  // The installed server sends the pinned read and never asks for the schema.
  assert.equal(calls.length, 3);
  assert.equal(calls[2].operationName, "stock");
  assert.deepEqual(calls[2].variables, input);
});

test("loaded mutations still need each exact name and setup never runs them", async (t) => {
  const { calls, address } = await service(t, (res, { query }) => res.end(answer(query)));
  const { dir, choose } = fixture(t);
  for (const answers of [
    ["LOAD", ""],
    ["LOAD", "1", ""],
    ["LOAD", "1,2", "revise", "yes"],
  ]) {
    const result = await choose("8", address, answers);
    assert.equal(result.status, 1, result.stdout);
    assert.deepEqual(readdirSync(dir), []);
  }
  const result = await choose("8", address, ["LOAD", "1", "revise"]);
  assert.equal(result.status, 0, result.stderr);
  const dest = result.stdout.split("\n").find((line) => line.endsWith("/import.json"));
  const { args } = JSON.parse(readFileSync(dest, "utf8")).mcpServers.stock;
  const saved = JSON.parse(readFileSync(args[2], "utf8"));
  assert.deepEqual(
    saved.mutations.map((m) => m.name),
    ["revise"],
  );
  assert.equal(saved.queries, undefined);
  assert.equal(calls.length, 8);
  assert.ok(calls.every((call) => isSchemaRequest(call.query)));
});

test("nothing is requested without confirmation or for an unsafe address", async (t) => {
  const { calls, address } = await service(t, (res) => res.end("{}"));
  const { dir, choose } = fixture(t);
  for (const [where, confirmation, extra] of [
    [address, ""],
    [address, "yes"],
    [address, "load"],
    [address.replace("127.0.0.1", "localhost"), "LOAD"],
    [address + "?key=private", "LOAD"],
    // A key never goes over plain HTTP, even to this computer.
    [address, "LOAD", { CHAUSAR_SERVICE_TOKEN: "sample-key" }],
  ]) {
    const result = await choose("7", where, [confirmation, "1"], extra);
    assert.equal(result.status, 1, where + confirmation);
    assert.doesNotMatch(result.stdout + result.stderr, /sample-key/);
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(readdirSync(dir), []);
});

test("refusals, redirects, partial and oversized replies save nothing or repeat service text", async (t) => {
  let reply;
  const { calls, address } = await service(t, (res, body) => reply(res, body));
  const { dir, choose } = fixture(t);
  const incomplete = /did not return a complete schema/;
  for (const [respond, message] of [
    [(res) => res.writeHead(401).end("private note"), /refused access/],
    [(res) => res.writeHead(400).end('{"errors":[{"message":"private note"}]}'), incomplete],
    [(res) => res.writeHead(307, { Location: "/other" }).end(), incomplete],
    [(res) => res.end("<html>private note</html>"), incomplete],
    [(res) => res.end('{"data":null}'), incomplete],
    [
      (res, { query }) =>
        res.end(JSON.stringify({ ...JSON.parse(answer(query)), errors: [{ message: "private note" }] })),
      incomplete,
    ],
    [(res) => res.end(`{"data":"${"a".repeat(8_000_001)}"}`), /over 8 MB/],
  ]) {
    reply = respond;
    calls.length = 0;
    const result = await choose("7", address, ["LOAD", "1"]);
    assert.equal(result.status, 1);
    assert.match(result.stderr, message);
    assert.doesNotMatch(result.stdout + result.stderr, /private note/);
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, "/graphql");
    assert.deepEqual(readdirSync(dir), []);
  }
  const hindi = await choose("7", address, ["LOAD"], {}, ["--hi"]);
  assert.match(hindi.stdout, /कोई कुंजी नहीं भेजी जाएगी/);
  assert.match(hindi.stderr, /8 MB से बड़ी/);
});

test("the key follows the bridge rules and is withheld from messages", async (t) => {
  const saved = { ...process.env };
  t.after(() => {
    process.env = saved;
  });
  const requests = [];
  let reply = (query) => new Response(answer(query));
  t.mock.method(globalThis, "fetch", async (url, init) => {
    requests.push([String(url), init]);
    return reply(JSON.parse(init.body).query, init);
  });
  const log = [];
  t.mock.method(console, "log", (line) => log.push(line));
  const endpoint = "https://stock.invalid/graphql";
  const load = () =>
    confirmSchema(
      endpoint,
      async () => "LOAD",
      (en) => en,
    );
  process.env.CHAUSAR_SERVICE_TOKEN = "sample-key";
  await load();
  assert.match(log.join("\n"), /key in CHAUSAR_SERVICE_TOKEN will be sent/);
  for (const [url, init] of requests) {
    assert.equal(url, endpoint);
    assert.equal(init.redirect, "error");
    assert.ok(init.signal instanceof AbortSignal);
    assert.equal(init.headers.Authorization, "Bearer sample-key");
  }
  process.env.CHAUSAR_SERVICE_HEADER = "X-Sample-Key";
  await load();
  assert.equal(requests.at(-1)[1].headers["X-Sample-Key"], "sample-key");
  assert.equal(requests.at(-1)[1].headers.Authorization, undefined);
  const sent = requests.length;
  process.env.CHAUSAR_SERVICE_HEADER = "Cookie";
  await assert.rejects(load, /CHAUSAR_SERVICE_HEADER/);
  assert.equal(requests.length, sent);
  delete process.env.CHAUSAR_SERVICE_HEADER;
  reply = () => new Response('{"data":{"note":"sample-key"}}');
  await assert.rejects(load, /sent your key back/);
  reply = () => {
    throw new DOMException("sample-key", "TimeoutError");
  };
  await assert.rejects(load, /took too long/);
  assert.doesNotMatch(log.join("\n"), /sample-key/);
});

test("an older service that cannot describe exclusive inputs is asked once", async (t) => {
  const queries = [];
  t.mock.method(globalThis, "fetch", async (_, init) => {
    const { query } = JSON.parse(init.body);
    queries.push(query);
    const reply = JSON.parse(answer(query));
    const meta = reply.data.__schema.types.find((type) => type.name === "__Type");
    meta.fields = meta.fields.filter((field) => field.name !== "isOneOf");
    return new Response(JSON.stringify(reply));
  });
  await loadSchema("https://stock.invalid/graphql");
  assert.equal(queries.length, 1);
  assert.doesNotMatch(queries[0], /isOneOf/);
});
