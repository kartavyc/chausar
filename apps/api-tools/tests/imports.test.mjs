import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:http";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import { openDocument, readQueries } from "../imports.mjs";

const schema =
  "type Query { sales(filter: Filter!): [Sale!]! } type Sale { total: Int! } enum Day { MON TUE } input Filter { days: [Day!]! minimum: Int labels: [String] }";
const query =
  "fragment Value on Sale { total } query Sales($filter: Filter!){sales(filter:$filter){ ...Value }} query Other { sales(filter:{days:[MON]}) {total} }";
const spec = `openapi: 3.1.0
paths:
  /sales:
    get:
      operationId: weekly
      parameters:
        - in: query
          name: tag
          schema:
            type: array
            items: { type: string }
`;
test("local-only descriptions reject aliases, incompatible operations and invalid input types", () => {
  assert.throws(() =>
    openDocument("openapi: 3.0.1\npaths: &all {}\nother: *all"),
  );
  assert.throws(() => readQueries("mutation Remove { clear }"));
  assert.throws(() => readQueries("query Test { unknown }", schema));
  assert.throws(() => readQueries("query Two { total } query Two { total }"));
  const [q] = readQueries(
    "query Point($keys:[ID!]!, $max:Int=3) { sales(keys:$keys,max:$max) }",
  );
  assert.deepEqual(q.required, ["keys"]);
  assert.equal(q.variables.keys.items.type, "string");
  assert.deepEqual(q.variables.max.anyOf, [{ type: "integer" }, { type: "null" }]);
  assert.throws(() => readQueries(" ".repeat(8_000_001)), /under 8 MB/);
  const deepList = "[".repeat(9) + "ID" + "]".repeat(9);
  assert.throws(() => readQueries(`query Point($keys:${deepList}){total}`), /nested/);
  assert.equal(
    readQueries(query, schema)[0].query.includes("query Other"),
    false,
  );
});

test("saved queries reject an oversized optional schema before creating settings", (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "chausar-schema-limit-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const source = join(tmp, "saved.graphql");
  const schemaFile = join(tmp, "schema.graphql");
  writeFileSync(source, query);
  writeFileSync(schemaFile, schema + " ".repeat(8_000_000));
  const result = spawnSync(process.execPath, [fileURLToPath(new URL("../setup.mjs", import.meta.url))], {
    env: { CHAUSAR_API_DIR: tmp, PATH: process.env.PATH },
    encoding: "utf8",
    input: ["reports", "2", "https://reports.invalid/graphql", source, schemaFile, "1", ""].join("\n"),
    timeout: 5000,
  });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /under 8 MB/);
  assert.deepEqual(readdirSync(tmp), ["saved.graphql", "schema.graphql"]);
});

test("guided import and the installed tools forward only chosen fields and valid queries", async (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "chausar-schema-"));
  const calls = [];
  const http = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    calls.push([req.url, body]);
    res.end('{"ok":true}');
  });
  t.after(() => {
    http.close();
    rmSync(tmp, { recursive: true, force: true });
  });
  http.listen(0, "127.0.0.1");
  await once(http, "listening");
  const base = "http://127.0.0.1:" + http.address().port;
  const schemaFile = join(tmp, "schema.graphql");
  writeFileSync(schemaFile, schema);
  const filter = { days: ["MON", "TUE"], minimum: null, labels: [null, "sample"] };
  for (const [mode, doc, op, valid, invalid] of [
    ["1", spec, "weekly", { tag: ["red", "a & b"] }, [{ tag: [1] }]],
    [
      "2",
      query,
      "Sales",
      { filter },
      [{ filter: { days: ["FRI"] } }, { filter: { days: [null] } }, { filter: null }],
    ],
    ["3", schema, "sales", { filter }, [{ filter: { days: ["MON"], labels: [false] } }]],
  ]) {
    const input = join(tmp, "description" + mode);
    writeFileSync(input, doc);
    const clean = { CHAUSAR_API_DIR: tmp, PATH: process.env.PATH };
    const log = execFileSync(
      process.execPath,
      [fileURLToPath(new URL("../setup.mjs", import.meta.url))],
      {
        env: clean,
        encoding: "utf8",
        input: [
          "reports",
          mode,
          base,
          input,
          ...(mode === "2" ? [schemaFile] : []),
          "1",
          "",
        ].join("\n"),
      },
    );
    const dest = log.split("\n").find((s) => s.endsWith("/import.json"));
    const entry = JSON.parse(readFileSync(dest, "utf8")).mcpServers.reports;
    const child = spawn(entry.command, entry.args, { env: clean });
    let out = "";
    child.stdout.on("data", (b) => (out += b));
    child.stdin.end(
      [valid, ...invalid]
        .map((args, i) =>
          JSON.stringify({
            jsonrpc: "2.0",
            id: i,
            method: "tools/call",
            params: { name: op, arguments: args },
          }),
        )
        .join("\n") + "\n",
    );
    assert.equal((await once(child, "close"))[0], 0);
    const [first, ...denied] = out
      .trim()
      .split("\n")
      .map((s) => JSON.parse(s).result);
    assert.equal(first.content[0].text, '{"ok":true}');
    assert.equal(denied.length, invalid.length);
    for (const response of denied) assert.equal(response.isError, true);
  }
  assert.equal(calls.length, 3);
  assert.equal(calls[0][0], "/sales?tag=red&tag=a+%26+b");
  const payload = JSON.parse(calls[1][1]);
  assert.deepEqual(payload.variables.filter, filter);
  assert.ok(payload.query.includes("fragment Value"));
  assert.ok(!payload.query.includes("query Other"));
  const guided = JSON.parse(calls[2][1]);
  assert.equal(guided.operationName, "sales");
  assert.deepEqual(guided.variables.filter, filter);
});
