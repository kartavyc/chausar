/** Decode just a web connection. No provider-supplied name, display text, command,
 * image, prompt, sign-in address or private field value crosses this boundary. */
export const maxPluginBytes = 128 * 1024;
export type KeyField = { header: string; bearer: boolean };
export type PluginPlan = { url: string; host: string; login: boolean; fields: KeyField[] };
export type PluginProblem = "format" | "local" | "address" | "access" | "collection" | "size";
type Dict = Record<string, unknown>;

function object(v: unknown): v is Dict {
  return !!v && typeof v === "object" && !Array.isArray(v);
}
function only(v: Dict, allowed: string[]) {
  return Object.keys(v).every((k) => allowed.includes(k));
}

// Never echo a rejected address in errors. URL alone normalises dot segments,
// credentials, escaped characters and shorthand numeric IP addresses.
export function publicAddress(raw: unknown): URL | undefined {
  if (
    typeof raw !== "string" ||
    raw.length > 256 ||
    !/^https:\/\/[A-Za-z0-9.-]+(?:\/[a-z0-9-]+)*\/?$/.test(raw)
  )
    return;
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return;
  }
  const labels = url.hostname.split(".");
  if (
    labels.length < 2 ||
    labels.length > 7 ||
    !/^[a-z]{2,24}$/.test(labels.at(-1) ?? "") ||
    /\.(?:internal|localhost|home|arpa|intranet|local|lan|onion)$/.test(url.hostname) ||
    labels.some((s) => !/^[a-z0-9](?:[a-z0-9-]{0,22}[a-z0-9])?$/.test(s) || s.startsWith("xn--"))
  )
    return;
  // Accept common public routes only. Tenant IDs, invite tokens and other
  // private path segments must not be displayed or stored as configuration.
  if (
    !url.pathname
      .split("/")
      .every(
        (s) =>
          !s ||
          labels.includes(s) ||
          /^(?:v[0-9]{1,2}|api|apis|mcp|protocol|connect|rest|stream|sse|integrations|my|mcp-public|mcp-relay|mcp-oauth-dynamic|ads|ai|gen-ai|docs|portfolio|trading|wpcom|planetscale)$/.test(
            s,
          ),
      )
  )
    return;
  return url;
}

function keyField(f: unknown): KeyField | undefined {
  if (
    !object(f) ||
    !only(f, ["id", "hint", "label", "placeholder", "header", "prefix"]) ||
    typeof f.header !== "string"
  )
    return;
  // No free-form prefixes, cookies, proxying, forwarding or routing headers.
  const bearer = f.prefix === "Bearer ";
  if (f.prefix !== undefined && !bearer && f.prefix !== "") return;
  if (
    bearer
      ? f.header !== "Authorization"
      : !/^(?:x-(?:[a-z0-9]{1,12}-){0,3}(?:key|token)|locationId)$/i.test(f.header)
  )
    return;
  return { header: f.header, bearer };
}

// JSON.parse keeps only the final duplicate. Reject ambiguous manifests rather
// than silently saving a different address than another reader might see.
export function parsePluginJson(raw: string): unknown {
  const parsed: unknown = JSON.parse(raw);
  let n = 0;
  const visit = (value: unknown, depth: number): boolean => {
    if (depth > 12) return false;
    if (object(value)) n += Object.keys(value).length;
    return (
      (!Array.isArray(value) && !object(value)) || Object.values(value).every((v) => visit(v, depth + 1))
    );
  };
  if (!visit(parsed, 0)) return;
  const tokens = raw.match(/"(?:[^"\\]|\\.)*"\s*:?/g);
  if (tokens?.filter((s) => s.endsWith(":")).length !== n) return;
  return parsed;
}

export function pluginPlan(raw: string): PluginPlan | PluginProblem {
  if (raw.length > maxPluginBytes) return "size";
  let doc: unknown;
  try {
    doc = parsePluginJson(raw);
  } catch {
    return "format";
  }
  if (
    !object(doc) ||
    !only(doc, [
      "slug",
      "name",
      "tagline",
      "description",
      "category",
      "creatorName",
      "iconUrl",
      "version",
      "prompts",
      "apps",
      "skills",
      "websiteUrl",
      "privacyPolicyUrl",
      "termsUrl",
    ]) ||
    !Array.isArray(doc.apps)
  )
    return "format";
  if (
    doc.apps.length !== 1 ||
    (doc.skills !== undefined && (!Array.isArray(doc.skills) || doc.skills.length))
  )
    return "collection";
  const app: unknown = doc.apps[0];
  if (!object(app) || !object(app.server)) return "format";
  const server = app.server;
  if (server.transport === "stdio" || "command" in server || "macAutomation" in app) return "local";
  if (
    !only(app, ["description", "iconUrl", "id", "name", "server"]) ||
    server.transport !== "http" ||
    !only(server, ["auth", "name", "transport", "url", "earlierUrls"])
  )
    return "format";
  const address = publicAddress(server.url);
  if (!address) return "address";
  const methods = server.auth === undefined ? [] : server.auth;
  if (!Array.isArray(methods) || methods.length > 2) return "access";
  let login = false;
  const fields: KeyField[] = [];
  for (const m of methods) {
    if (!object(m)) return "access";
    if (m.kind === "link" && !login && only(m, ["kind", "id", "label"])) {
      login = true;
      continue;
    }
    if (
      m.kind !== "key" ||
      fields.length ||
      !only(m, ["id", "kind", "label", "docsLabel", "docsUrl", "fields"]) ||
      !Array.isArray(m.fields) ||
      !m.fields.length ||
      m.fields.length > 3
    )
      return "access";
    for (const element of m.fields) {
      const f = keyField(element);
      if (!f || fields.some((p) => p.header.toLowerCase() === f.header.toLowerCase())) return "access";
      fields.push(f);
    }
  }
  return { url: address.href, host: address.hostname, login, fields };
}
