// A separate setup path for changes. Never infer permission from an operation
// name, service notes, or a read selection. No credentials or network here.
import {
  assertValidSchema,
  getNamedType,
  getNullableType,
  isLeafType,
  parse,
  validate,
} from "graphql";
import { isDeepStrictEqual } from "node:util";
import { graphSchema, fromSchema, openDocument } from "./imports.mjs";
import { compile } from "./bridge.mjs";

function* openWrites(spec) {
  const seen = new Set();
  const ambiguous = new Set();
  for (const item of Object.values(spec.paths)) {
    for (const method of ["get", "post", "put", "patch", "delete", "head", "options", "trace"]) {
      const id = item?.[method]?.operationId;
      if (seen.has(id)) ambiguous.add(id);
      seen.add(id);
    }
  }
  for (const [path, item] of Object.entries(spec.paths)) {
    for (const method of ["POST", "PUT", "PATCH"]) {
      const operationId = item?.[method.toLowerCase()]?.operationId;
      if (operationId && !ambiguous.has(operationId)) yield { operationId, path, method };
    }
  }
}

// Keep only the reviewed route, resolved input schemas and serialization
// choices. Service examples and unrelated operations stay in the source file.
function operation(tool) {
  const { info, params } = tool;
  const inputs = info.inputSchema.properties;
  return {
    operationId: info.name,
    parameters: params.map(({ name, where, needed, explode }) => ({
      name,
      in: where,
      required: Boolean(needed),
      explode,
      schema: inputs[name],
    })),
    requestBody: { required: true, content: { "application/json": { schema: inputs.body } } },
  };
}

// Build only a single root field. Do not copy descriptions, defaults, the
// entire schema or a free-form document into the mutation connection.
function mutation(field) {
  const budget = { left: 4096 };
  const args = field.args.map((arg) => {
    const type = arg.defaultValue === undefined ? arg.type : getNullableType(arg.type);
    return {
      name: arg.name,
      declaration: String(type),
      schema: fromSchema(arg.type, 0, budget, true),
    };
  });
  return { name: field.name, args, composite: !isLeafType(getNamedType(field.type)) };
}

export function changes(name, address, source, graph) {
  const schema = graph ? graphSchema(source) : null;
  if (graph) assertValidSchema(schema);
  const spec = graph ? null : openDocument(source);
  const base = graph ? { name, endpoint: address } : { name, base: address, spec };
  const key = graph ? "mutations" : "writes";
  const root = schema?.getMutationType();
  if (graph && (!root || root === schema.getQueryType() || root === schema.getSubscriptionType()))
    throw Error("Expected a distinct mutation root.");
  const candidates = graph ? Object.values(root.getFields()) : openWrites(spec);
  const options = [];
  let remaining = 8_000_000;
  for (const candidate of candidates) {
    let choice;
    try {
      const entry = graph ? mutation(candidate) : candidate;
      const [tool] = compile({ ...base, [key]: [entry] }).values();
      if (graph && validate(schema, parse(tool.query)).length) continue;
      choice = {
        entry,
        info: tool.info,
        query: tool.query,
        operation: graph ? undefined : operation(tool),
      };
    } catch {
      // Unsupported descriptions must never acquire a selection number.
      continue;
    }
    remaining -= Buffer.byteLength(JSON.stringify(choice));
    if (remaining < 0) throw Error("Too many operations.");
    options.push(choice);
  }
  return { base, key, options };
}

export async function chooseChanges(name, address, source, graph, ask, t) {
  let menu;
  try {
    menu = changes(name, address, source, graph);
  } catch {
    throw Error(t("Check the local description and its size.", "स्थानीय विवरण और उसका आकार जाँचें।"));
  }
  const { base, key, options } = menu;
  if (!options.length) throw Error(t("No supported changes found.", "कोई समर्थित बदलाव नहीं मिला।"));
  console.log(
    t(
      "These operations change service data. Keep Send review in Chausar. Only supported changes are listed.",
      "ये कार्रवाइयाँ सेवा का डेटा बदलती हैं। Chausar में भेजने की अनुमति की समीक्षा चालू रखें। केवल समर्थित बदलाव दिखाए गए हैं।",
    ),
  );
  for (const [i, { info }] of options.entries())
    console.log(`${i + 1}. ${info.name} · ${info.description}`);
  const picks = await ask(
    t(
      "Choose up to 100 changes by number, separated by commas. Return cancels.",
      "कॉमा से अलग करके 100 तक बदलावों के नंबर लिखें। रद्द करने के लिए एंटर दबाएँ।",
    ),
  );
  const numbers = [...new Set(picks.split(",").map((s) => s.trim()))];
  if (numbers.length > 100 || numbers.some((n) => !/^[1-9]\d*$/.test(n) || !options[Number(n) - 1]))
    throw Error(t("Cancelled. Use only the numbers shown.", "रद्द किया गया। केवल दिखाए गए नंबर चुनें।"));
  const selected = [];
  const paths = Object.create(null);
  for (const n of numbers) {
    const { entry, info, query, operation } = options[Number(n) - 1];
    if (operation) (paths[entry.path] ??= {})[entry.method.toLowerCase()] = operation;
    console.log("\n" + info.description);
    if (query) console.log(query);
    console.log(
      JSON.stringify(info.inputSchema, null, 2).replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, (ch) =>
        ch === "\n" ? ch : "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0"),
      ),
    );
    const confirmation = await ask(
      t(
        `Type ${info.name} to make this change available for review. Return cancels.`,
        `यह बदलाव समीक्षा के लिए उपलब्ध कराने के लिए ${info.name} लिखें। रद्द करने के लिए एंटर दबाएँ।`,
      ),
    );
    if (confirmation !== info.name) throw Error(t("Cancelled", "रद्द किया गया"));
    selected.push(entry);
  }
  const config = { ...base, [key]: selected };
  if (!graph) config.spec = { openapi: base.spec.openapi, paths };
  const installed = compile(config);
  for (const n of numbers) {
    const { info, query } = options[Number(n) - 1];
    const tool = installed.get(info.name);
    if (!isDeepStrictEqual(tool.info, info) || tool.query !== query)
      throw Error(t("Review the changed description again.", "बदला हुआ विवरण फिर से जाँचें।"));
  }
  return config;
}
