import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { buildSchema, introspectionFromSchema, parse, validate } from "graphql";
import { discover } from "../discovery.mjs";

const source = `
  schema { query: Reports mutation: Changes subscription: Updates }
  scalar Upload
  enum Day { MON TUE }
  input Filter { days: [Day!]! }
  type Entry { id: ID!, amount: Int, expensive(code: Int!): Int, other: Entry }
  union Result = Entry
  type Reports {
    "Sales by day"
    sales("Days to show" filter: Filter!, limit: Int! = 5, extra: Upload): [Entry!]!
    other: Result
    count(tags: [[String!]!]): Int
    needsUpload(file: Upload!): Int
    constructor: Int
  }
  type Changes { "Remove an entry" erase(id: ID!): Boolean }
  type Updates { "Live changes" changed(days: [Day!]): Entry }
`;
const schema = buildSchema(source);
const data = introspectionFromSchema(schema);

test("SDL and exported introspection generate the same validated, isolated reads", () => {
  for (const input of [
    source,
    JSON.stringify(data),
    JSON.stringify({ data }),
  ]) {
    const rows = discover(input);
    assert.deepEqual(
      rows.map((r) => r.name),
      [
        "sales",
        "other",
        "count",
        "needsUpload",
        "constructor",
        "erase",
        "changed",
      ],
    );
    const [sales, other, count, upload, invalid, mutation, subscription] = rows;
    assert.equal(sales.description, "Sales by day");
    assert.equal(sales.args[0].description, "Days to show");
    assert.equal(sales.args[1].required, false);
    assert.equal(sales.args[1].type, "Int!");
    assert.deepEqual(sales.omitted, ["extra"]);
    assert.deepEqual(sales.tool.required, ["filter"]);
    assert.deepEqual(sales.tool.variables.limit, { type: "integer" });
    assert.deepEqual(sales.tool.variables.filter.properties.days.items.enum, [
      "MON",
      "TUE",
    ]);
    assert.match(sales.tool.query, /\$limit: Int\)/);
    assert.match(sales.tool.query, /\bid\s+amount\b/);
    assert.doesNotMatch(
      sales.tool.query,
      /extra|expensive|other|erase|changed/,
    );
    assert.match(other.tool.query, /__typename/);
    assert.equal(count.args[0].type, "[[String!]!]");
    assert.deepEqual(count.tool.variables.tags.anyOf[1], { type: "null" });
    assert.equal(upload.unsupported, "input");
    assert.equal(invalid.unsupported, "name");
    assert.equal(mutation.unsupported, "mutation");
    assert.equal(subscription.unsupported, "subscription");
    assert.equal(subscription.args[0].type, "[Day!]");
    for (const row of rows) {
      if (row.unsupported) {
        assert.equal(row.tool, undefined);
        continue;
      }
      const doc = parse(row.tool.query);
      assert.deepEqual(validate(schema, doc), []);
      assert.equal(doc.definitions.length, 1);
      assert.equal(doc.definitions[0].operation, "query");
    }
  }
});

test("invalid or partial schemas fail closed and recursive inputs stay bounded", () => {
  for (const bad of [
    "",
    "{",
    "type Query { field: Absent }",
    JSON.stringify({ data, errors: [{}] }),
    " ".repeat(8_000_001),
  ])
    assert.throws(() => discover(bad));
  const rows = discover(`
    input Tree { left: Tree right: Tree }
    input Hidden { _unsupported: String }
    type Query { one(t: Tree!): Int two(x: Hidden!): Int three: String }
  `);
  assert.deepEqual(
    rows.map((r) => r.unsupported),
    ["input", "input", undefined],
  );
});

test("a query cannot expose fields from a write or subscription root", () => {
  for (const doc of [
    "schema { query: Shared mutation: Shared } type Shared { clear: Boolean }",
    "type Query { indirect: Mutation } type Mutation { clear: Boolean }",
    "type Query { indirect: [Subscription!]! } type Subscription { stream: Int }",
  ]) {
    const rows = discover(doc);
    assert.ok(rows.every((row) => !row.tool));
    assert.equal(rows[0].unsupported, "root");
  }
});

const setup = fileURLToPath(new URL("../setup.mjs", import.meta.url));
const endpoint = "https://reports.invalid/graphql";
function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "schema-import-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const env = { CHAUSAR_API_DIR: dir, HOME: dir, PATH: process.env.PATH };
  // A fetch, including one during discovery, fails the test before any request.
  const guard =
    "--import=data:text/javascript,globalThis.fetch%3D()%3D%3Eprocess.exit(91)";
  function run(args, input) {
    return spawnSync(process.execPath, [guard, ...args], {
      input,
      encoding: "utf8",
      env,
      timeout: 5000,
    });
  }
  function explore(doc, picks, address = endpoint, language = []) {
    const path = join(dir, "export");
    writeFileSync(path, doc);
    return run(
      [setup, ...language],
      ["reports", "3", address, path, picks, ""].join("\n"),
    );
  }
  return { dir, explore, run };
}

test("the guided importer previews service text and pins only the chosen read", (t) => {
  const { explore, run } = fixture(t);
  const doc = JSON.stringify({ data }).replace(
    "Sales by day",
    "Sales\\u001b[2J\\nby day",
  );
  const result = explore(doc, "1, 1");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Sales \[2J by day/);
  assert.ok(!result.stdout.includes("\x1b"));
  assert.match(result.stdout, /filter: Filter! \(required\).*Days to show/);
  assert.match(result.stdout, /Unsupported mutation erase.*Remove an entry/);
  assert.match(result.stdout, /Unsupported subscription changed.*Live changes/);
  assert.match(result.stdout, /Left out · extra/);
  const dest = result.stdout
    .split("\n")
    .find((s) => s.endsWith("/import.json"));
  const { args } = JSON.parse(readFileSync(dest, "utf8")).mcpServers.reports;
  const settings = readFileSync(args[2], "utf8");
  assert.equal(JSON.parse(settings).endpoint, endpoint);
  assert.doesNotMatch(settings, /Sales|changed|erase|other|Upload|__schema/);
  const requests = [
    { method: "tools/list" },
    ...["erase", "changed", "other", "sales"].map((name) => ({
      method: "tools/call",
      params: {
        name,
        arguments: { filter: { days: ["MON"] }, query: "mutation { erase }" },
      },
    })),
  ];
  const input =
    requests.map((r, id) => JSON.stringify({ id, ...r })).join("\n") + "\n";
  const bridge = run(args, input);
  assert.equal(bridge.status, 0, bridge.stderr);
  const [list, ...denials] = bridge.stdout
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line).result);
  assert.deepEqual(
    list.tools.map((tool) => tool.name),
    ["sales"],
  );
  assert.equal(denials.length, 4);
  for (const denied of denials) assert.equal(denied.isError, true);
  writeFileSync(
    args[2],
    settings.replace("reports.invalid", "changed.invalid"),
  );
  const stale = run(args, input);
  assert.equal(stale.status, 1);
  assert.match(stale.stderr, /Settings changed/);
  assert.equal(stale.stdout, "");
});

test("no settings after cancellation, invalid selection, unsafe endpoint or failed export", (t) => {
  const { dir, explore } = fixture(t);
  for (const [doc, picks, address] of [
    [source, ""],
    [source, "1,4"],
    [source, "0x1"],
    [
      "type Query { " +
        Array.from({ length: 101 }, (_, i) => `field${i}: Int`).join(" ") +
        " }",
      Array.from({ length: 101 }, (_, i) => i + 1).join(","),
    ],
    [source, "1", "http://reports.invalid/graphql"],
    [source, "1", "https://reports.invalid/graphql?private=sample"],
    [JSON.stringify({ data, errors: [{ message: "private sample" }] }), "1"],
    [
      "scalar Blob type Query { read(b: Blob!): Int } type Mutation { write: Int }",
      "1",
    ],
  ]) {
    const result = explore(doc, picks, address);
    assert.equal(result.status, 1, result.stderr);
    assert.doesNotMatch(result.stderr, /private/);
    assert.deepEqual(readdirSync(dir), ["export"]);
  }
  const hindi = explore(source, "", endpoint, ["--hi"]);
  assert.equal(hindi.status, 1);
  assert.match(hindi.stdout, /उपलब्ध नहीं mutation erase/);
  assert.match(hindi.stdout, /filter: Filter! \(ज़रूरी\)/);
  assert.match(hindi.stderr, /रद्द किया गया/);
  assert.deepEqual(readdirSync(dir), ["export"]);
});
