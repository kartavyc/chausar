// Only the setup process reads the local schema. No resolver or network client
// is involved. Compile each starter through the same gate as a saved query.
import {
  assertValidSchema,
  getNamedType,
  getNullableType,
  isLeafType,
  isNonNullType,
  isRequiredArgument,
} from "graphql";
import { compileQueries, fromSchema, graphSchema } from "./imports.mjs";

// The bridge accepts a narrower set of tool and input names than GraphQL.
function bridgeName(name) {
  return (
    /^[A-Za-z][A-Za-z0-9_]{0,62}$/.test(name) &&
    !Object.hasOwn(Object.prototype, name)
  );
}

function supported(input, depth = 0) {
  if (depth > 8) return false;
  input = input.anyOf?.[0] ?? input;
  if (input.items) return supported(input.items, depth + 1);
  return Object.entries(input.properties ?? {}).every(
    ([name, child]) => bridgeName(name) && supported(child, depth + 2),
  );
}

function selection(type) {
  const result = getNamedType(type);
  if (isLeafType(result)) return "";
  const fields = Object.values(result.getFields?.() ?? {})
    .filter(
      (f) =>
        isLeafType(getNamedType(f.type)) &&
        !f.deprecationReason &&
        !f.args.some(isRequiredArgument),
    )
    .slice(0, 3);
  // Unions and nested results may have no directly readable fields.
  return ` { ${fields.map((f) => f.name).join(" ") || "__typename"} }`;
}

function starter(field, schema) {
  // A schema can reuse a mutation or subscription root as an ordinary
  // result type. Never select fields from either root, even nested.
  const unsupportedRoots = [
    schema.getMutationType(),
    schema.getSubscriptionType(),
  ];
  if (
    unsupportedRoots.includes(schema.getQueryType()) ||
    unsupportedRoots.includes(getNamedType(field.type))
  )
    return { unsupported: "root" };
  if (!bridgeName(field.name)) return { unsupported: "name" };
  const declarations = [],
    values = [],
    omitted = [];
  const budget = { left: 4096 };
  for (const arg of field.args) {
    // A default belongs to the service. Omit an absent variable so its
    // value need never be copied into a query or a settings file.
    const type =
      arg.defaultValue === undefined ? arg.type : getNullableType(arg.type);
    let usable = false;
    try {
      usable = bridgeName(arg.name) && supported(fromSchema(arg.type, 0, budget));
    } catch {
      // Unsupported optional inputs can be left out of the starter.
    }
    if (!usable) {
      if (isRequiredArgument(arg)) return { unsupported: "input" };
      omitted.push(arg.name);
      continue;
    }
    declarations.push(`$${arg.name}: ${type}`);
    values.push(`${arg.name}: $${arg.name}`);
  }
  const list = (parts) => (parts.length ? `(${parts.join(", ")})` : "");
  const query = `query ${field.name}${list(declarations)} { ${field.name}${list(values)}${selection(field.type)} }`;
  return { query, omitted };
}

export function discover(source) {
  const schema = graphSchema(source);
  assertValidSchema(schema);
  const rows = [];
  let remaining = 8_000_000;
  for (const kind of ["query", "mutation", "subscription"]) {
    const root = schema.getRootType(kind);
    if (!root) continue;
    for (const field of Object.values(root.getFields())) {
      const row = {
        kind,
        name: field.name,
        description: field.description,
        result: String(field.type),
        args: field.args.map((arg) => ({
          name: arg.name,
          description: arg.description,
          type: String(arg.type),
          required: isRequiredArgument(arg),
        })),
      };
      if (kind === "query") {
        const draft = starter(field, schema);
        if (draft.query) {
          try {
            [row.tool] = compileQueries(draft.query, schema);
            // A nullable variable lets the argument default apply when omitted.
            // The argument's declared type still rules out an explicit null.
            for (const arg of field.args) {
              const input = row.tool.variables[arg.name];
              if (isNonNullType(arg.type) && input?.anyOf)
                row.tool.variables[arg.name] = input.anyOf[0];
            }
            row.omitted = draft.omitted;
          } catch {
            row.unsupported = "query";
          }
        } else row.unsupported = draft.unsupported;
      } else row.unsupported = kind;
      remaining -= Buffer.byteLength(JSON.stringify(row));
      if (remaining < 0) throw Error("Too many fields to display.");
      rows.push(row);
    }
  }
  return rows;
}

// Documentation is outside text, never terminal control sequences or prompts.
function documentation(value, t) {
  if (typeof value !== "string" || !value.trim()) return "";
  const text = value.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, " ").trim();
  return ` · ${t("Service notes", "सेवा का विवरण")} ${JSON.stringify(text.slice(0, 240))}${text.length > 240 ? "…" : ""}`;
}

export async function chooseQueries(source, ask, t) {
  let rows;
  try {
    rows = discover(source);
  } catch {
    throw Error(
      t(
        "Choose a complete GraphQL schema in SDL or introspection JSON under 8 MB. Check for errors in the export.",
        "8 MB से छोटी पूरी GraphQL स्कीमा SDL या इंट्रोस्पेक्शन JSON में चुनें। एक्सपोर्ट में त्रुटियाँ जाँचें।",
      ),
    );
  }
  const reasons = {
    mutation: t("Changes data", "डेटा बदलता है"),
    subscription: t("Streams updates", "लगातार अपडेट देता है"),
    root: t(
      "Shares a type with mutations or subscriptions",
      "म्यूटेशन या सब्सक्रिप्शन का प्रकार इस्तेमाल होता है",
    ),
    input: t(
      "Requires an input the bridge cannot accept",
      "ऐसा इनपुट चाहिए जिसे ब्रिज स्वीकार नहीं करता",
    ),
    name: t("Incompatible tool name", "टूल का नाम मान्य नहीं है"),
    query: t("Write a named read query instead", "नाम वाली रीड क्वेरी लिखें"),
  };
  const choices = [];
  console.log(
    t(
      "Review these starting queries. Only numbered reads can be selected. To change fields, save the edited query in a file and use option 2.",
      "ये शुरुआती क्वेरी जाँचें। केवल नंबर वाली रीड क्वेरी चुन सकते हैं। फ़ील्ड बदलने के लिए बदली हुई क्वेरी फ़ाइल में सहेजें और विकल्प 2 चुनें।",
    ),
  );
  for (const row of rows) {
    const label = row.tool
      ? choices.push(row.tool) + "."
      : t("Unsupported", "उपलब्ध नहीं");
    console.log(
      `\n${label} ${row.kind} ${row.name} → ${row.result}${documentation(row.description, t)}`,
    );
    for (const arg of row.args) {
      const required = arg.required
        ? t("required", "ज़रूरी")
        : t("optional", "वैकल्पिक");
      console.log(
        `  ${arg.name}: ${arg.type} (${required})${documentation(arg.description, t)}`,
      );
    }
    if (row.unsupported) console.log("  " + reasons[row.unsupported]);
    if (row.omitted?.length)
      console.log(
        "  " + t("Left out", "शामिल नहीं") + " · " + row.omitted.join(", "),
      );
    if (row.tool) console.log(row.tool.query);
  }
  if (!choices.length)
    throw Error(
      t(
        "No supported reads found. Check the schema or use option 2 with a named read query.",
        "कोई समर्थित रीड क्वेरी नहीं मिली। स्कीमा जाँचें या नाम वाली रीड क्वेरी के साथ विकल्प 2 चुनें।",
      ),
    );
  const picks = await ask(
    t(
      "Which reads should be available? Enter up to 100 numbers separated by commas, or press Return to cancel.",
      "कौन सी रीड क्वेरी उपलब्ध करानी हैं? कॉमा से अलग करके 100 तक नंबर लिखें या रद्द करने के लिए एंटर दबाएँ।",
    ),
  );
  if (!picks) throw Error(t("Cancelled", "रद्द किया गया"));
  const selected = [...new Set(picks.split(",").map((n) => n.trim()))];
  if (
    selected.length > 100 ||
    !selected.every((n) => /^[1-9]\d*$/.test(n) && choices[Number(n) - 1])
  )
    throw Error(
      t("Use up to 100 of the numbers shown.", "दिखाए गए नंबरों में से 100 तक चुनें।"),
    );
  return selected.map((n) => choices[Number(n) - 1]);
}
