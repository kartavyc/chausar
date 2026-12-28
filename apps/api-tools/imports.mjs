// Only the owner-facing importer loads third-party parsers. The local server runs
// from reviewed JSON and does not fetch a description or introspect an account.
import { parse as yaml } from "yaml";
import {
  Kind,
  parse,
  print,
  separateOperations,
  buildSchema,
  buildClientSchema,
  validate,
  typeFromAST,
  isInputObjectType,
  isEnumType,
  isListType,
  isNonNullType,
} from "graphql";

export function openDocument(source) {
  if (Buffer.byteLength(source) > 8_000_000)
    throw Error("Choose a description under 8 MB.");
  const spec = yaml(source, {
    maxAliasCount: 0,
    prettyErrors: false,
    uniqueKeys: true,
  });
  if (!/^3\.[01]\./.test(spec?.openapi) || !spec.paths)
    throw Error("Choose an OpenAPI 3.0 or 3.1 description.");
  return spec;
}

export function graphSchema(source) {
  if (!source) return null;
  if (Buffer.byteLength(source) > 8_000_000)
    throw Error("Choose a description under 8 MB.");
  if (source.trimStart().startsWith("{")) {
    const json = JSON.parse(source);
    if (
      json.errors != null &&
      (!Array.isArray(json.errors) || json.errors.length)
    )
      throw Error("The service returned an incomplete schema.");
    return buildClientSchema(json.data ?? json);
  }
  return buildSchema(source, { maxTokens: 100_000 });
}
const primitives = {
  Int: "integer",
  Float: "number",
  String: "string",
  ID: "string",
  Boolean: "boolean",
};
function scalar(name, write = false) {
  if (!Object.hasOwn(primitives, name))
    throw Error(
      "Provide the GraphQL schema for this query. Custom scalars must be converted to a supported input type.",
    );
  if (write && name === "Int")
    return { type: "integer", minimum: -2147483648, maximum: 2147483647 };
  return { type: primitives[name] };
}
function nullable(schema, nonNull) {
  return nonNull ? schema : { anyOf: [schema, { type: "null" }] };
}
function inputLimit(depth, budget) {
  if (--budget.left < 0) throw Error("Too many input fields.");
  if (depth > 7)
    throw Error("This query has recursive or deeply nested inputs.");
}
function fromNode(node, depth, budget) {
  inputLimit(depth, budget);
  const nonNull = node.kind === Kind.NON_NULL_TYPE;
  if (nonNull) node = node.type;
  const schema = node.kind === Kind.LIST_TYPE
    ? { type: "array", items: fromNode(node.type, depth + 1, budget) }
    : scalar(node.name.value);
  return nullable(schema, nonNull);
}
// A small recursive schema can expand into a very large tool definition.
export function fromSchema(type, depth = 0, budget = { left: 4096 }, write = false) {
  inputLimit(depth, budget);
  const nonNull = isNonNullType(type);
  return nullable(schemaFor(nonNull ? type.ofType : type, depth, budget, write), nonNull);
}
function schemaFor(type, depth, budget, write) {
  if (isListType(type))
    return {
      type: "array",
      items: fromSchema(type.ofType, depth + 1, budget, write),
    };
  if (isEnumType(type)) {
    budget.left -= type.getValues().length;
    if (budget.left < 0) throw Error("Too many choices.");
    return { type: "string", enum: type.getValues().map((v) => v.name) };
  }
  if (isInputObjectType(type)) {
    if (type.isOneOf) throw Error("Unsupported exclusive input.");
    const properties = Object.create(null),
      required = [];
    for (const field of Object.values(type.getFields())) {
      if (isNonNullType(field.type) && field.defaultValue === undefined)
        required.push(field.name);
      properties[field.name] = fromSchema(field.type, depth + 1, budget, write);
    }
    return { type: "object", properties, required };
  }
  return scalar(type.name, write);
}

export function readQueries(source, schemaSource = "") {
  return compileQueries(source, graphSchema(schemaSource));
}

export function compileQueries(source, schema) {
  if (Buffer.byteLength(source) > 8_000_000)
    throw Error("Choose a description under 8 MB.");
  const doc = parse(source, { maxTokens: 20000 });
  const names = new Set();
  for (const node of doc.definitions) {
    if (node.kind === Kind.FRAGMENT_DEFINITION) continue;
    const name = node.name?.value;
    if (
      node.kind !== Kind.OPERATION_DEFINITION ||
      node.operation !== "query" ||
      !name ||
      names.has(name)
    )
      throw Error("Use named read queries, each with a different name.");
    names.add(name);
  }
  if (!names.size) throw Error("No queries found.");
  if (schema && validate(schema, doc).length)
    throw Error("One or more queries do not match the supplied schema.");
  const documents = separateOperations(doc);
  return [...names].map((name) => {
    const parts = documents[name].definitions;
    const operation = parts.find((p) => p.kind === Kind.OPERATION_DEFINITION);
    const query = print({
      ...documents[name],
      definitions: [operation, ...parts.filter((p) => p !== operation)],
    });
    const variables = Object.create(null),
      required = [];
    const budget = { left: 4096 };
    for (const declaration of operation.variableDefinitions ?? []) {
      const key = declaration.variable.name.value;
      if (Object.hasOwn(variables, key))
        throw Error("Each variable needs a different name.");
      variables[key] = schema
        ? fromSchema(typeFromAST(schema, declaration.type), 0, budget)
        : fromNode(declaration.type, 0, budget);
      if (
        declaration.type.kind === Kind.NON_NULL_TYPE &&
        !declaration.defaultValue
      )
        required.push(key);
    }
    return { name, query, variables, required };
  });
}
