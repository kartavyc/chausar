import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { execFileSync, spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:http";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import { openDocument, readQueries } from "../imports.mjs";

const schema =
  "type Query { sales(filter: Filter!): [Sale!]! } type Sale { total: Int! } enum Day { MON TUE } input Filter { days: [Day!]! minimum: Int }";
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
  assert.equal(
    readQueries(query, schema)[0].query.includes("query Other"),
    false,
  );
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
  for (const [mode, doc, op, valid, invalid] of [
    ["1", spec, "weekly", { tag: ["red", "a & b"] }, { tag: [1] }],
    [
      "2",
      query,
      "Sales",
      { filter: { days: ["MON", "TUE"] } },
      { filter: { days: ["FRI"] } },
    ],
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
      [valid, invalid]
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
    const [first, second] = out
      .trim()
      .split("\n")
      .map((s) => JSON.parse(s).result);
    assert.equal(first.content[0].text, '{"ok":true}');
    assert.equal(second.isError, true);
  }
  assert.equal(calls.length, 2);
  assert.equal(calls[0][0], "/sales?tag=red&tag=a+%26+b");
  const payload = JSON.parse(calls[1][1]);
  assert.deepEqual(payload.variables.filter.days, ["MON", "TUE"]);
  assert.ok(payload.query.includes("fragment Value"));
  assert.ok(!payload.query.includes("query Other"));
});
