#!/usr/bin/env node
// A local MCP server for specific, owner-selected API calls. The server never
// discovers or follows a remote specification. Pin routing and documents when the
// owner installs them. Setup borrows perform() for one schema load the owner asks for.
import { createHash } from "node:crypto";
import { readFileSync, realpathSync, writeFileSync } from "node:fs";
import { request as http } from "node:http";
import { request as https } from "node:https";
import { resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { FORM, encodeForm, fileSchema, fileTypes, maskedName } from "./forms.mjs";

// The optional kind lets setup explain a failure in the owner's language.
class ReviewError extends Error {
  constructor(reason, kind) {
    super(reason);
    this.kind = kind;
  }
}
function check(ok, reason, kind) {
  if (!ok) throw new ReviewError(reason, kind);
}
const digest = (s) => createHash("sha256").update(s).digest("hex");
const nameOK = (s) =>
  typeof s === "string" &&
  /^[A-Za-z][A-Za-z0-9_]{0,62}$/.test(s) &&
  !Object.hasOwn(Object.prototype, s);
function address(s) {
  const url = new URL(s);
  check(
    url.protocol === "https:" || (url.protocol === "http:" && url.hostname === "127.0.0.1"),
    "Use HTTPS or local loopback.",
  );
  check(
    !url.username && !url.password && !url.search && !url.hash,
    "Use an address without credentials, queries or fragments.",
  );
  return url;
}
function validate(value, schema) {
  if (schema.anyOf) {
    if (value !== null) validate(value, schema.anyOf[0]);
    return;
  }
  const { type } = schema;
  if (type === "object") {
    check(
      value !== null && typeof value === "object" && !Array.isArray(value),
      "Expected named arguments.",
    );
    for (const key of schema.required) check(Object.hasOwn(value, key), "Missing " + key);
    for (const [key, v] of Object.entries(value)) {
      check(Object.hasOwn(schema.properties, key), "Unexpected field");
      validate(v, schema.properties[key]);
    }
  } else if (type === "array") {
    check(
      Array.isArray(value) &&
        value.length <= schema.maxItems &&
        value.length >= (schema.minItems ?? 0),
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
    // Only the contents of a form file declare a higher limit. See limits().
    check(String(value).length <= Math.max(4096, schema.maxLength ?? 0), "Value too long");
    if (type === "string") {
      const size = [...value].length;
      check(size >= (schema.minLength ?? 0) && size <= (schema.maxLength ?? 4096), "Wrong length.");
    } else if (typeof value === "number")
      check(
        value >= (schema.minimum ?? -Infinity) && value <= (schema.maximum ?? Infinity),
        "Out of range.",
      );
  }
}
// Writes support a closed subset. Never silently drop an assertion, a
// read-only flag or an unsupported composition from a selected write schema.
function limits(value, budget) {
  if (!budget) return {};
  check(--budget.left >= 0, "Too many fields.");
  const bounds = {
    string: ["minLength", "maxLength"],
    array: ["minItems", "maxItems"],
    number: ["minimum", "maximum"],
    integer: ["minimum", "maximum"],
  };
  const keys = Object.hasOwn(bounds, value.type) ? bounds[value.type] : [];
  const allowed = ["type", "title", "description", "example", ...keys];
  if (value.type === "object") allowed.push("properties", "required", "additionalProperties");
  else if (value.type === "array") allowed.push("items");
  else allowed.push("enum");
  check(
    Object.keys(value).every((k) => allowed.includes(k)),
    "Unsupported write schema.",
  );
  const result = {};
  for (const key of keys) {
    if (!Object.hasOwn(value, key)) continue;
    const n = value[key];
    check(
      Number.isFinite(n) &&
        (["minimum", "maximum"].includes(key) || (Number.isSafeInteger(n) && n >= 0)),
      "Invalid limit.",
    );
    result[key] = n;
  }
  if (value.type === "array") result.maxItems = Math.min(result.maxItems ?? 500, 500);
  if (value.type === "string") result.maxLength = Math.min(result.maxLength ?? 4096, 4096);
  check(!(result[keys[0]] > result[keys[1]]), "Incompatible limits.");
  if (Object.hasOwn(value, "enum")) {
    check(
      Array.isArray(value.enum) && value.enum.length && (budget.left -= value.enum.length) >= 0,
      "Invalid choices.",
    );
    for (const v of value.enum) validate(v, { type: value.type, ...result });
    budget.bytes -= Buffer.byteLength(JSON.stringify(value.enum));
    check(budget.bytes >= 0, "Too many choices.");
  }
  return result;
}

function fieldFor(schema, doc, depth = 0, budget, graphql = false) {
  check(depth <= 8, "Too many levels of fields.");
  const value = deref(doc, schema, budget && "schemas");
  // The GraphQL importer uses this exact form to mark a nullable input.
  if (graphql && Object.hasOwn(value ?? {}, "anyOf")) {
    const variants = value.anyOf;
    check(
      Object.keys(value).length === 1 &&
        Array.isArray(variants) &&
        variants.length === 2 &&
        typeof variants[0]?.type === "string" &&
        !Object.hasOwn(variants[0], "anyOf") &&
        variants[1]?.type === "null" &&
        Object.keys(variants[1]).length === 1,
      "Expected a nullable GraphQL input.",
    );
    return { anyOf: [fieldFor(variants[0], doc, depth, budget, graphql), { type: "null" }] };
  }
  const constraints = limits(value, budget);
  if (value?.type === "array")
    return {
      type: "array",
      items: fieldFor(value.items, doc, depth + 1, budget, graphql),
      maxItems: 500,
      ...constraints,
    };
  if (value?.type === "object") {
    const properties =
      value.properties === undefined && budget && value.additionalProperties === false
        ? {}
        : value.properties;
    check(
      properties &&
        !value.additionalProperties &&
        (!budget ||
          (typeof properties === "object" &&
            !Array.isArray(properties) &&
            (Object.keys(properties).length > 0 || value.additionalProperties === false) &&
            (value.additionalProperties === undefined || value.additionalProperties === false) &&
            (value.required === undefined || Array.isArray(value.required)))),
      "Expected named fields.",
    );
    check(
      (value.required ?? []).every((k) => Object.hasOwn(properties, k)),
      "Unknown required field.",
    );
    return shape(
      Object.entries(properties).map(([name, schema]) => ({
        name,
        schema,
        needed: value.required?.includes(name),
      })),
      doc,
      depth + 1,
      budget,
      graphql,
    );
  }
  check(
    ["boolean", "string", "integer", "number"].includes(value?.type),
    "Unsupported field type.",
  );
  const field = { type: value.type, ...constraints };
  if (value.enum) {
    check(Array.isArray(value.enum), "Expected choices");
    field.enum = value.enum;
  }
  return field;
}
function shape(fields, doc = {}, depth = 0, budget, graphql = false) {
  const properties = Object.create(null),
    required = [];
  for (const { name, schema, needed } of fields) {
    check(nameOK(name) && !Object.hasOwn(properties, name), "Unsupported or duplicate field");
    properties[name] = fieldFor(schema, doc, depth, budget, graphql);
    if (needed) required.push(name);
  }
  return { type: "object", properties, required, additionalProperties: false };
}
function deref(doc, p, expected) {
  if (!p?.$ref) return p;
  check(
    /^#\/components\/(parameters|schemas|requestBodies)\/[a-zA-Z0-9_.-]+$/.test(p.$ref),
    "Only local references are supported.",
  );
  const [, , kind, key] = p.$ref.split("/");
  check(
    expected ? kind === expected && Object.keys(p).length === 1 : kind !== "requestBodies",
    "Invalid reference.",
  );
  const resolved = Object.hasOwn(doc.components?.[kind] ?? {}, key) && doc.components[kind][key];
  check(resolved && !resolved.$ref, "Unresolved reference");
  return resolved;
}
// Each form field is a separate input, so the review names it and shows it whole.
// `content` is the same form with only what was reviewed, for the settings file.
function formBody(media, spec, budget) {
  const value = deref(spec, media.schema, "schemas");
  const encoding = media.encoding ?? {};
  check(value?.type === "object", "Expected named form fields.");
  limits(value, budget);
  const { properties, required = [], additionalProperties = false } = value;
  check(
    properties &&
      typeof properties === "object" &&
      !Array.isArray(properties) &&
      Object.keys(properties).length > 0 &&
      additionalProperties === false &&
      Array.isArray(required) &&
      required.every((k) => Object.hasOwn(properties, k)),
    "Expected named form fields.",
  );
  const inputs = Object.create(null);
  const pinned = Object.create(null);
  const types = {};
  const files = new Map();
  for (const [name, raw] of Object.entries(properties)) {
    check(nameOK(name), "Unsupported form field.");
    const field = deref(spec, raw, "schemas");
    const file =
      field?.type === "string" &&
      (field.format === "binary" ||
        (spec.openapi.startsWith("3.1.") && Object.hasOwn(field, "contentMediaType")));
    files.set(name, file);
    if (file) {
      const { format, contentMediaType: declared, ...rest } = field;
      check(format === undefined || format === "binary", "Unsupported file format.");
      limits(rest, budget);
      check(
        Object.keys(rest).every((k) => ["type", "title", "description", "example"].includes(k)),
        "Unsupported file limits.",
      );
      const entry = Object.hasOwn(encoding, name) ? encoding[name] : undefined;
      check(
        entry === undefined || (Object.keys(entry).length === 1 && Object.hasOwn(entry, "contentType")),
        "Unsupported form encoding.",
      );
      const allowed = fileTypes(
        entry?.contentType ?? (declared === "application/octet-stream" ? undefined : declared),
      );
      inputs[name] = fileSchema(allowed);
      pinned[name] = { type: "string", format: "binary" };
      if (allowed) types[name] = { contentType: allowed.join(", ") };
    } else {
      const schema = fieldFor(raw, spec, 1, budget);
      check(
        schema.type !== "object" &&
          (schema.type !== "array" || !["object", "array"].includes(schema.items.type)),
        "Unsupported form field.",
      );
      if (schema.type === "array") {
        schema.minItems = Math.max(schema.minItems ?? 0, 1);
        check(schema.minItems <= schema.maxItems, "Incompatible limits.");
      }
      inputs[name] = pinned[name] = schema;
    }
  }
  check(
    Object.keys(encoding).every((name) => files.get(name)),
    "Unsupported form encoding.",
  );
  const schema = { type: "object", properties: pinned, required, additionalProperties: false };
  return {
    files,
    inputs,
    required,
    content: { [FORM]: { schema, ...(Object.keys(types).length > 0 && { encoding: types }) } },
  };
}
function writeBudget() {
  return { left: 4096, bytes: 256000 };
}
const annotations = {
  readOnlyHint: false,
  destructiveHint: true,
  idempotentHint: false,
  openWorldHint: true,
};

// These wire names always require a single owner decision in Chausar. A
// destructive hint alone cannot prevent automatic use or reclassification.
const deletePrefix = "chausar_api_delete_";

function openApi(config, tools) {
  const { spec, base, allow, deletes } = config;
  const writes = deletes ?? config.writes;
  const origin = address(base);
  check(
    /^3\.[01]\./.test(spec?.openapi) &&
      Array.isArray(writes ?? allow) &&
      (writes ?? allow).length > 0 &&
      (!writes || (!allow && writes.length <= 100)),
    "Choose GET operations, writes or deletions separately.",
  );
  if (deletes) {
    check(
      Object.keys(config).every((k) => ["name", "base", "spec", "deletes"].includes(k)) &&
        deletes.every((entry) => Object.keys(entry).length === 3) &&
        typeof base === "string" &&
        /^\/(?:[\w.~-]+\/)*[\w.~-]*$/.test(origin.pathname) &&
        !/[?#]/.test(base),
      "Use a separate connection and a simple API prefix for deletions.",
    );
    // Two spellings that collapse to the same host tool name must not
    // change meaning when a selection is reordered or narrowed.
    const names = deletes.map(({ operationId }) =>
      operationId.toLowerCase().replace(/_+/g, "_").replace(/_$/, ""),
    );
    check(new Set(names).size === names.length, "Conflicting deletion names.");
  }
  const wanted = new Set(allow);
  const selected = writes ?? Object.keys(spec.paths || {}).map((path) => ({ path, method: "GET" }));
  for (const { path, method, operationId } of selected) {
    const item = Object.hasOwn(spec.paths, path) && spec.paths[path];
    const budget = writes && writeBudget();
    if (writes)
      check(
        typeof path === "string" &&
          (deletes ? method === "DELETE" : ["POST", "PUT", "PATCH"].includes(method)) &&
          !item.$ref,
        "Unsupported write method or path.",
      );
    const op = item[method.toLowerCase()];
    if (writes) check(op && op.operationId === operationId && !op.$ref, "Write selection changed.");
    else if (!op || !wanted.has(op.operationId)) continue;
    const name = deletes ? deletePrefix + op.operationId : op.operationId;
    check(!tools.has(name) && nameOK(op.operationId), "Duplicate or invalid operation name");
    if (deletes)
      check(
        name.length <= 63 &&
          /\/\{\w+\}$/.test(path) &&
          !Object.hasOwn(op, "requestBody") &&
          !Object.hasOwn(item, "requestBody") &&
          !Object.hasOwn(op, "body") &&
          !Object.hasOwn(item, "servers") &&
          !Object.hasOwn(op, "servers") &&
          !Object.hasOwn(op, "callbacks") &&
          !Object.hasOwn(item, "$ref") &&
          !Object.hasOwn(op, "$ref") &&
          [item.parameters, op.parameters].every((ps) => ps === undefined || Array.isArray(ps)),
        "Choose a single resource with required path fields and no body.",
      );
    check(
      /^\/[\w.{}/-]+$/.test(path) &&
        !path.includes("//") &&
        !path.split("/").some((x) => x === "." || x === ".."),
      "Unsupported route",
    );
    const fields = new Map();
    for (const raw of [...(item.parameters || []), ...(op.parameters || [])]) {
      const p = deref(spec, raw, writes && "parameters");
      if (writes)
        check(
          (p.style === undefined || p.style === (p.in === "path" ? "simple" : "form")) &&
            (p.in !== "path" || p.required === true),
          "Unsupported parameter style.",
        );
      check(
        ["path", "query"].includes(p.in) && !p.content && !p.allowReserved,
        "Use simple path and query parameters only.",
      );
      if (deletes)
        check(
          p.in === "path" &&
            !/^(body|key|method|url|headers|authorization|password|secret|token|api_?key|access_?token)$/i.test(p.name) &&
            !fields.has("path:" + p.name) &&
            (p.explode === undefined || typeof p.explode === "boolean"),
          "Use distinct path fields only.",
        );
      fields.set(p.in + ":" + p.name, {
        name: p.name,
        where: p.in,
        schema: p.schema,
        explode: p.explode !== false,
        needed: p.in === "path" || p.required,
      });
    }
    const params = [...fields.values()];
    const inputs = [...params];
    let form;
    if (writes && !deletes) {
      const { content = {} } = deref(spec, op.requestBody, "requestBodies") ?? {};
      const [kind, ...others] = Object.keys(content);
      const media = content[kind];
      check(
        media?.schema &&
          !others.length &&
          (kind === FORM || (kind === "application/json" && !media.encoding)),
        "Expected one typed JSON or form body.",
      );
      if (kind === FORM) form = formBody(media, spec, budget);
      else inputs.push({ name: "body", schema: media.schema, needed: true });
    }
    const inputSchema = shape(inputs, spec, 0, budget);
    if (form) {
      for (const [name, schema] of Object.entries(form.inputs)) {
        check(!Object.hasOwn(inputSchema.properties, name), "Duplicate field.");
        inputSchema.properties[name] = schema;
      }
      inputSchema.required.push(...form.required);
      check(
        !Object.keys(inputSchema.properties).some(maskedName),
        "A field with this name is not shown in the review.",
      );
    }
    for (const param of params) {
      const schema = inputSchema.properties[param.name];
      if (deletes)
        check(["string", "integer"].includes(schema.type), "Use a string or integer identifier.");
      check(
        schema.type !== "object" &&
          (schema.type !== "array" ||
            (param.where === "query" && !["object", "array"].includes(schema.items.type))),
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
      (writes || !op.requestBody) &&
        params.every((p) => p.where !== "path" || segments.includes("{" + p.name + "}")),
      "Unexpected body or path field",
    );
    if (deletes)
      check(
        segments.filter((part) => part.startsWith("{")).length === params.length,
        "Use each identifier once.",
      );
    tools.set(name, {
      write: Boolean(writes),
      deletion: Boolean(deletes),
      params,
      form: form?.content,
      info: {
        name,
        ...(writes && { annotations }),
        description:
          (deletes ? "DESTRUCTIVE · " : writes ? "WRITE · " : "") +
          method + " " + origin.href.replace(/\/$/, "") + path +
          (form ? " · " + FORM : ""),
        inputSchema,
      },
      request(args) {
        const url = new URL(origin);
        const suffix = segments
          .map((part) => {
            if (!part.startsWith("{")) return part;
            const value = String(args[part.slice(1, -1)]);
            check(/^[A-Za-z0-9_~-][A-Za-z0-9._~-]*$/.test(value), "Invalid path value");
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
        if (deletes) check(url.href.length <= 400, "Deletion address too long.");
        if (form) return { url, method, ...encodeForm(form.files, args) };
        return { url, method, body: writes && !deletes ? JSON.stringify(args.body) : undefined };
      },
    });
  }
  check(writes || tools.size === wanted.size, "One or more selected GET operations are missing.");
}
// Reconstruct exactly one mutation from the reviewed signature. A document,
// alias, directive or second field cannot be supplied in settings or arguments.
function mutation(entry) {
  const { name, args, composite } = entry;
  check(
    nameOK(name) &&
      Array.isArray(args) &&
      typeof composite === "boolean" &&
      Object.keys(entry).length === 3,
    "Invalid mutation.",
  );
  const fields = args.map(({ name, declaration, schema }) => {
    let type = declaration;
    let input = schema;
    check(typeof type === "string" && type.length <= 256, "Invalid declaration.");
    for (;;) {
      if (input?.anyOf) {
        check(!type.endsWith("!"), "Non-null input must exclude null.");
        input = input.anyOf[0];
      }
      if (type.endsWith("!")) type = type.slice(0, -1);
      if (input?.type !== "array") break;
      check(type.startsWith("[") && type.endsWith("]"), "Invalid list declaration.");
      type = type.slice(1, -1);
      input = input.items;
    }
    const scalars = {
      String: "string",
      ID: "string",
      Int: "integer",
      Float: "number",
      Boolean: "boolean",
    };
    check(
      /^[A-Za-z_][A-Za-z_0-9]*$/.test(type) &&
        (Object.hasOwn(scalars, type)
          ? input.type === scalars[type]
          : input.type === "object" || (input.type === "string" && input.enum)),
      "Invalid input type.",
    );
    return { name, schema, needed: declaration.endsWith("!") };
  });
  const inputSchema = shape(fields, {}, 0, writeBudget(), true);
  const list = (values) => (values.length ? "(" + values.join(", ") + ")" : "");
  const declarations = list(args.map((a) => "$" + a.name + ": " + a.declaration));
  const values = list(args.map((a) => a.name + ": $" + a.name));
  const query = `mutation ${name}${declarations} { ${name}${values}${composite ? " { __typename }" : ""} }`;
  return { query, inputSchema };
}

function savedRead({ name, query, variables = {}, required = [] }) {
  check(
    typeof query === "string" && new RegExp("^\\s*query\\s+" + name + "\\b").test(query),
    "Expected a named saved query.",
  );
  check(
    Array.isArray(required) && required.every((k) => Object.hasOwn(variables, k)),
    "Unknown required variable.",
  );
  const inputSchema = shape(
    Object.entries(variables).map(([name, type]) => ({
      name,
      schema: typeof type === "string" ? { type } : type,
      needed: required.includes(name),
    })),
    {},
    0,
    undefined,
    true,
  );
  return { query, inputSchema };
}

function graph(config, tools) {
  const url = address(config.endpoint);
  const write = Boolean(config.mutations);
  for (const entry of config.mutations ?? config.queries) {
    const { name } = entry;
    check(nameOK(name) && !tools.has(name), "Invalid or duplicate operation.");
    const { query, inputSchema } = write ? mutation(entry) : savedRead(entry);
    tools.set(name, {
      query,
      write,
      info: {
        name,
        ...(write && { annotations }),
        description:
          (write ? "WRITE · GraphQL mutation " : "Saved query ") + name + " at " + url.href,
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

// A fresh one-shot request avoids redirects and transparent client retries.
// After dispatch even a malformed reply can mean the service made the change.
function sendOnce(url, method, headers, body, signal) {
  const request = url.protocol === "https:" ? https : http;
  return new Promise((resolve, reject) => {
    const req = request(url, { method, headers, signal, agent: false }, (response) => {
      if (response.statusCode >= 200 && response.statusCode < 300) resolve(response);
      else {
        response.destroy();
        reject(Error("Unconfirmed change."));
      }
    });
    req.on("error", reject);
    req.end(body);
  });
}
export async function perform(tool, args, dispatch, limit = 1_000_000) {
  check(Buffer.byteLength(JSON.stringify(args)) <= 256000, "Too many arguments.");
  // Only the host adds this field, after checking the bound approval. It
  // must agree with the actual outgoing URL and is never sent to the API.
  const reviewed = tool.deletion && args._chausarReviewedDelete;
  if (tool.deletion) {
    check(typeof reviewed === "string", "Review this deletion in Chausar.");
    args = { ...args };
    delete args._chausarReviewedDelete;
  }
  validate(args, tool.info.inputSchema);
  const { url, method, body, type = "application/json" } = tool.request(args);
  if (tool.deletion) check(reviewed === url.href, "Deletion address changed.");
  else if (tool.write) check(Buffer.byteLength(body) <= 256000, "Request too large.");
  const headers = { Accept: "application/json" };
  if (body) headers["Content-Type"] = type;
  const key = process.env.CHAUSAR_SERVICE_TOKEN;
  if (key) {
    check(url.protocol === "https:", "Credentials require HTTPS.", "key");
    const header = process.env.CHAUSAR_SERVICE_HEADER;
    if (header) {
      check(
        /^x-[a-z0-9-]{1,60}$/i.test(header) &&
          !/^x-(forwarded|http-method|method-override|original|rewrite)/i.test(header),
        "Choose a custom key header.",
        "key",
      );
      headers[header] = key;
    } else headers.Authorization = "Bearer " + key;
  }
  const signal = AbortSignal.timeout(15000);
  let stream;
  if (tool.write) {
    dispatch();
    stream = await sendOnce(url, method, headers, body, signal);
  } else {
    const response = await fetch(url, { method, headers, body, redirect: "error", signal });
    if (!response.ok) response.body?.cancel().catch(() => {});
    check(
      response.ok,
      "Service returned HTTP " + response.status,
      [401, 403].includes(response.status) ? "refused" : undefined,
    );
    stream = response.body;
  }
  const chunks = [];
  let bytes = 0;
  for await (const block of stream) {
    bytes += block.length;
    check(bytes <= limit, `Response above ${limit / 1e6} MB. Narrow the request.`, "size");
    chunks.push(block);
  }
  const raw = Buffer.concat(chunks);
  if (tool.deletion)
    check(stream.statusCode === 200 || (stream.statusCode === 204 && !raw.length), "Unconfirmed deletion.");
  const emptyDelete = tool.deletion && stream.statusCode === 204;
  let data = emptyDelete
    ? { status: 204 }
    : JSON.parse(
        tool.write ? new TextDecoder("utf-8", { fatal: true }).decode(raw) : raw.toString("utf8"),
      );
  if (tool.query && data?.errors?.length) throw Error("GraphQL rejected the saved query.");
  if (tool.query && tool.write) {
    check(
      data?.errors == null && data?.data && Object.hasOwn(data.data, tool.info.name),
      "Unconfirmed mutation.",
    );
    // Discard extensions, traces and unrelated root fields.
    data = { data: { [tool.info.name]: data.data[tool.info.name] } };
  }
  const text = JSON.stringify(data);
  check(
    !key || !text.includes(JSON.stringify(key).slice(1, -1)),
    "Service returned a credential.",
    "echo",
  );
  return { content: [{ type: "text", text }] };
}
async function serve(tools, settingsCurrent) {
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
      let sent = false;
      try {
        const t = tools.get(msg.params?.name);
        check(t, "Unknown operation");
        if (t.deletion) check(settingsCurrent(), "Review the changed settings.");
        answer.result = await perform(t, msg.params.arguments ?? {}, () => {
          sent = true;
        });
      } catch {
        // Chausar treats MCP isError as sent:false. A protocol failure after
        // dispatch instead leaves the external receipt uncertain.
        if (sent)
          answer.error = {
            code: -32000,
            message: "The change may have happened. Check the service before trying again.",
          };
        else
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
export function compile(config) {
  const tools = new Map();
  check(nameOK(config.name), "Give the connection a short name starting with a letter.");
  const selected = ["allow", "queries", "writes", "mutations", "deletes"].filter((k) => config[k] != null);
  check(
    selected.length === 1 &&
      Array.isArray(config[selected[0]]) &&
      Boolean(config.spec) === ["allow", "writes", "deletes"].includes(selected[0]),
    "Choose one type of operation per connection.",
  );
  if (config.spec) openApi(config, tools);
  else graph(config, tools);
  check(tools.size > 0 && tools.size <= 100, "Choose one to 100 operations.");
  let remaining = 4_000_000;
  for (const { info, write } of tools.values()) {
    if (write) {
      check(info.description.length <= (config.deletes ? 400 : 1000), "Address too long.");
      remaining -= Buffer.byteLength(JSON.stringify(info));
      check(remaining >= 0, "Choose fewer operations.");
    }
  }
  return tools;
}
async function main() {
  const [mode, path, expected, reviewed] = process.argv.slice(2);
  check(
    path && (mode === "install" || mode === "serve"),
    "Run node bridge.mjs install settings.json import.json",
  );
  const raw = readFileSync(path, "utf8");
  if (mode === "serve")
    check(expected === digest(raw), "Settings changed. Review the changes and import them again.");
  const config = JSON.parse(raw);
  const tools = compile(config);
  if (mode === "install") {
    check(expected, "Give a new file for the MCP settings.");
    if (config.writes || config.mutations || config.deletes)
      check(reviewed === digest(raw), "Review changes in setup before importing.");
    const args = [fileURLToPath(import.meta.url), "serve", resolve(path), digest(raw)];
    writeFileSync(
      expected,
      JSON.stringify(
        { mcpServers: { [config.name]: { command: process.execPath, args } } },
        null,
        2,
      ),
      { flag: "wx", mode: 0o600 },
    );
    for (const t of tools.values()) console.log(t.info.name + " · " + t.info.description);
  } else await serve(tools, () => digest(readFileSync(path, "utf8")) === expected);
}
if (
  process.argv[1] &&
  process.argv[1] !== "-" &&
  realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)
)
  main().catch((e) => {
    console.error(e instanceof ReviewError ? e.message : "Check the API settings and file paths.");
    process.exitCode = 1;
  });
