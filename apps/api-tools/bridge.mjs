#!/usr/bin/env node
// A local MCP server for specific, owner-selected API calls. Never discover or
// follow a remote specification. Pin routing and documents when the owner installs them.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

function check(ok, reason) {
  if (!ok) throw new Error(reason);
}
const digest = (s) => createHash("sha256").update(s).digest("hex");
const nameOK = (s) =>
  typeof s === "string" &&
  /^[A-Za-z][A-Za-z0-9_]{0,62}$/.test(s) &&
  !Object.hasOwn(Object.prototype, s);
function address(s) {
  const url = new URL(s);
  check(
    url.protocol === "https:" ||
      (url.protocol === "http:" && url.hostname === "127.0.0.1"),
    "Use HTTPS or local loopback.",
  );
  check(
    !url.username && !url.password && !url.search && !url.hash,
    "Use an address without credentials, queries or fragments.",
  );
  return url;
}
function validate(value, schema) {
  const { type } = schema;
  if (type === "object") {
    check(
      value !== null && typeof value === "object" && !Array.isArray(value),
      "Expected named arguments.",
    );
    for (const key of schema.required)
      check(Object.hasOwn(value, key), "Missing " + key);
    for (const [key, v] of Object.entries(value)) {
      check(Object.hasOwn(schema.properties, key), "Unexpected field");
      validate(v, schema.properties[key]);
    }
  } else if (type === "array") {
    check(
      Array.isArray(value) && value.length <= 500,
      "Expected up to 500 values.",
    );
    for (const v of value) validate(v, schema.items);
  } else {
    check(
      type === "integer"
        ? Number.isSafeInteger(value)
        : type === "number"
          ? Number.isFinite(value)
          : typeof value === type,
      "Wrong type.",
    );
    check(!schema.enum || schema.enum.includes(value), "Invalid choice.");
    check(String(value).length <= 4096, "Value too long");
  }
}
function fieldFor(schema, doc, depth = 0) {
  check(depth <= 8, "Too many levels of fields.");
  const value = deref(doc, schema);
  if (value?.type === "array")
    return {
      type: "array",
      items: fieldFor(value.items, doc, depth + 1),
      maxItems: 500,
    };
  if (value?.type === "object") {
    check(
      value.properties && !value.additionalProperties,
      "Expected named fields.",
    );
    check(
      (value.required ?? []).every((k) => Object.hasOwn(value.properties, k)),
      "Unknown required field.",
    );
    return shape(
      Object.entries(value.properties).map(([name, schema]) => ({
        name,
        schema,
        needed: value.required?.includes(name),
      })),
      doc,
      depth + 1,
    );
  }
  check(
    ["boolean", "string", "integer", "number"].includes(value?.type),
    "Unsupported field type.",
  );
  const field = { type: value.type };
  if (value.enum) {
    check(Array.isArray(value.enum), "Expected choices");
    field.enum = value.enum;
  }
  return field;
}
function shape(fields, doc = {}, depth = 0) {
  const properties = Object.create(null),
    required = [];
  for (const { name, schema, needed } of fields) {
    check(
      nameOK(name) && !Object.hasOwn(properties, name),
      "Unsupported or duplicate field",
    );
    properties[name] = fieldFor(schema, doc, depth);
    if (needed) required.push(name);
  }
  return { type: "object", properties, required, additionalProperties: false };
}
function deref(doc, p) {
  if (!p?.$ref) return p;
  check(
    /^#\/components\/(parameters|schemas)\/[a-zA-Z0-9_.-]+$/.test(p.$ref),
    "Only local references are supported.",
  );
  const [, , kind, key] = p.$ref.split("/");
  const resolved =
    Object.hasOwn(doc.components?.[kind] ?? {}, key) &&
    doc.components[kind][key];
  check(resolved && !resolved.$ref, "Unresolved reference");
  return resolved;
}
function openApi(config, tools) {
  const { spec, base, allow } = config;
  const origin = address(base);
  check(
    /^3\.[01]\./.test(spec?.openapi) && Array.isArray(allow) && allow.length,
    "Supply OpenAPI 3.0 or 3.1 JSON and a list of GET operation IDs.",
  );
  const wanted = new Set(allow);
  for (const [path, item] of Object.entries(spec.paths || {})) {
    const op = item.get;
    if (!op || !wanted.has(op.operationId)) continue;
    const name = op.operationId;
    check(
      !tools.has(name) && nameOK(name),
      "Duplicate or invalid operation name",
    );
    check(
      /^\/[\w.{}\/-]+$/.test(path) &&
        !path.includes("//") &&
        !path.split("/").some((x) => x === "." || x === ".."),
      "Unsupported route",
    );
    const fields = new Map();
    for (const raw of [...(item.parameters || []), ...(op.parameters || [])]) {
      const p = deref(spec, raw);
      check(
        ["path", "query"].includes(p.in) && !p.content && !p.allowReserved,
        "Use simple path and query parameters only.",
      );
      fields.set(p.in + ":" + p.name, {
        name: p.name,
        where: p.in,
        schema: deref(spec, p.schema),
        explode: p.explode !== false,
        needed: p.in === "path" || p.required,
      });
    }
    const params = [...fields.values()];
    const inputSchema = shape(params, spec);
    for (const param of params) {
      const schema = inputSchema.properties[param.name];
      check(
        schema.type !== "object" &&
          (schema.type !== "array" ||
            (param.where === "query" &&
              !["object", "array"].includes(schema.items.type))),
        "Unsupported query or path type.",
      );
    }
    const segments = path.slice(1).split("/");
    for (const part of segments)
      if (/[{}]/.test(part))
        check(
          /^\{\w+\}$/.test(part) && fields.has("path:" + part.slice(1, -1)),
          "Invalid route parameter",
        );
    check(
      !op.requestBody &&
        params.every(
          (p) => p.where !== "path" || segments.includes("{" + p.name + "}"),
        ),
      "Unexpected body or path field",
    );
    tools.set(name, {
      info: {
        name,
        description: "GET " + origin.href.replace(/\/$/, "") + path,
        inputSchema,
      },
      request(args) {
        const url = new URL(origin);
        const suffix = segments
          .map((part) => {
            if (!part.startsWith("{")) return part;
            const value = String(args[part.slice(1, -1)]);
            check(
              /^[A-Za-z0-9_~-][A-Za-z0-9._~-]*$/.test(value),
              "Invalid path value",
            );
            return value;
          })
          .join("/");
        url.pathname = url.pathname.replace(/\/$/, "") + "/" + suffix;
        for (const p of params)
          if (p.where === "query" && Object.hasOwn(args, p.name)) {
            const value = args[p.name];
            if (Array.isArray(value) && p.explode)
              for (const v of value) url.searchParams.append(p.name, String(v));
            else url.searchParams.set(p.name, String(value));
          }
        return { url, method: "GET" };
      },
    });
  }
  check(
    tools.size === wanted.size,
    "One or more selected GET operations are missing.",
  );
}
function graph(config, tools) {
  const url = address(config.endpoint);
  for (const { name, query, variables = {}, required = [] } of config.queries ||
    []) {
    check(
      nameOK(name) &&
        !tools.has(name) &&
        typeof query === "string" &&
        new RegExp("^\\s*query\\s+" + name + "\\b").test(query),
      "Expected a named saved query.",
    );
    check(
      Array.isArray(required) &&
        required.every((k) => Object.hasOwn(variables, k)),
      "Unknown required variable.",
    );
    const inputSchema = shape(
      Object.entries(variables).map(([name, type]) => ({
        name,
        schema: typeof type === "string" ? { type } : type,
        needed: required.includes(name),
      })),
    );
    tools.set(name, {
      info: {
        name,
        description: "Saved query " + name + " at " + url.href,
        inputSchema,
      },
      request(variables) {
        return {
          url,
          method: "POST",
          body: JSON.stringify({ query, operationName: name, variables }),
        };
      },
    });
  }
}
async function perform(tool, args) {
  check(
    Buffer.byteLength(JSON.stringify(args)) <= 256000,
    "Too many arguments.",
  );
  validate(args, tool.info.inputSchema);
  const { url, method, body } = tool.request(args);
  const headers = { Accept: "application/json" };
  if (body) headers["Content-Type"] = "application/json";
  const key = process.env.CHAUSAR_SERVICE_TOKEN;
  if (key) {
    check(url.protocol === "https:", "Credentials require HTTPS.");
    const header = process.env.CHAUSAR_SERVICE_HEADER;
    if (header) {
      check(
        /^x-[a-z0-9-]{1,60}$/i.test(header) &&
          !/^x-(forwarded|http-method|original|rewrite)/i.test(header),
        "Choose a custom key header.",
      );
      headers[header] = key;
    } else headers.Authorization = "Bearer " + key;
  }
  const response = await fetch(url, {
    method,
    headers,
    body,
    redirect: "error",
    signal: AbortSignal.timeout(15000),
  });
  check(response.ok, "Service returned HTTP " + response.status);
  const chunks = [];
  let bytes = 0;
  for await (const block of response.body) {
    bytes += block.length;
    check(bytes <= 1_000_000, "Response above 1 MB. Narrow the request.");
    chunks.push(block);
  }
  const data = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  if (body && data?.errors?.length)
    throw Error("GraphQL rejected the saved query.");
  const text = JSON.stringify(data);
  check(!key || !text.includes(key), "Service returned a credential.");
  return { content: [{ type: "text", text }] };
}
async function serve(tools) {
  const input = createInterface({ input: process.stdin, crlfDelay: Infinity });
  for await (const line of input) {
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      continue;
    }
    if (!msg || msg.id == null) continue;
    const answer = { jsonrpc: "2.0", id: msg.id };
    if (msg.method === "initialize") {
      answer.result = {
        protocolVersion: msg.params?.protocolVersion || "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "Chausar API tools", version: "1.0.0" },
      };
    } else if (msg.method === "ping") answer.result = {};
    else if (msg.method === "tools/list")
      answer.result = { tools: [...tools.values()].map((t) => t.info) };
    else if (msg.method === "tools/call") {
      try {
        const t = tools.get(msg.params?.name);
        check(t, "Unknown operation");
        answer.result = await perform(t, msg.params.arguments ?? {});
      } catch {
        answer.result = {
          isError: true,
          content: [
            {
              type: "text",
              text: "The operation failed. Check the selected tool, arguments and account.",
            },
          ],
        };
      }
    } else answer.error = { code: -32601, message: "Unknown method" };
    process.stdout.write(JSON.stringify(answer) + "\n");
  }
}
async function main() {
  const [mode, path, expected] = process.argv.slice(2);
  check(
    path && (mode === "install" || mode === "serve"),
    "Run node bridge.mjs install settings.json import.json",
  );
  const raw = readFileSync(path, "utf8");
  if (mode === "serve")
    check(
      expected === digest(raw),
      "Settings changed. Review the changes and import them again.",
    );
  const config = JSON.parse(raw);
  const tools = new Map();
  check(
    nameOK(config.name),
    "Give the connection a short name starting with a letter.",
  );
  check(
    Boolean(config.spec) !== Boolean(config.queries),
    "Set up one service per connection.",
  );
  if (config.spec) openApi(config, tools);
  else graph(config, tools);
  check(tools.size > 0 && tools.size <= 100, "Choose one to 100 operations.");
  if (mode === "install") {
    check(expected, "Give a new file for the MCP settings.");
    const args = [
      fileURLToPath(import.meta.url),
      "serve",
      resolve(path),
      digest(raw),
    ];
    writeFileSync(
      expected,
      JSON.stringify(
        { mcpServers: { [config.name]: { command: process.execPath, args } } },
        null,
        2,
      ),
      { flag: "wx", mode: 0o600 },
    );
    for (const t of tools.values())
      console.log(t.info.name + " · " + t.info.description);
  } else await serve(tools);
}
main().catch((e) => {
  console.error(
    e instanceof SyntaxError ? "Invalid JSON in API settings." : e.message,
  );
  process.exitCode = 1;
});
