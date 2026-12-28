import type { McpAdd, McpServer } from "@/contracts";
import { asError } from "@/engine";
import { maxPluginBytes, parsePluginJson, pluginPlan, publicAddress } from "../connections/plugin-file";
import { sameAddress } from "../connections/plugin-folder";

export type RepositoryTool = { host: string; url: string; sse: boolean };

const object = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

function address(value: unknown, sse: boolean): RepositoryTool | undefined {
  const url = publicAddress(value);
  if (url) return { host: url.hostname, url: url.href, sse };
}

// Never use repository-provided labels, credentials or paths to other files.
export function repositoryTools(text: string, path: string): (RepositoryTool | undefined)[] {
  if (text.length > maxPluginBytes) return [undefined];
  try {
    const doc = parsePluginJson(text);
    if (!object(doc)) return [undefined];
    const manifest = path.endsWith("plugin.json");
    const apps: (RepositoryTool | undefined)[] = [];
    if (manifest && "apps" in doc) {
      if (!Array.isArray(doc.apps) || doc.apps.length > 24) apps.push(undefined);
      else {
        for (const app of doc.apps) {
          const plan = pluginPlan(JSON.stringify({ apps: [app] }));
          apps.push(typeof plan === "object" ? address(plan.url, false) : undefined);
        }
      }
    }
    if (manifest && !("mcpServers" in doc)) return apps;
    const servers = "mcpServers" in doc ? doc.mcpServers : doc;
    if (!object(servers) || Object.keys(servers).length > 24) return [...apps, undefined];
    return apps.concat(
      Object.entries(servers)
        .filter(([key]) => key !== "$schema")
        .map(([, server]) => {
          if (
            !object(server) ||
            Object.keys(server).some((k) => !["type", "transport", "url", "headers"].includes(k)) ||
            (server.headers !== undefined &&
              (!object(server.headers) || Object.keys(server.headers).length)) ||
            (server.type !== undefined && server.transport !== undefined && server.type !== server.transport)
          )
            return undefined;
          const mode = server.type ?? server.transport;
          if (
            mode !== undefined &&
            mode !== "sse" &&
            mode !== "http" &&
            mode !== "streamable_http" &&
            mode !== "streamable-http"
          )
            return undefined;
          return address(server.url, mode === "sse");
        }),
    );
  } catch {
    return [undefined];
  }
}

export type ToolResult = { plan: RepositoryTool } & (
  | { kind: "saved"; id: string }
  | { kind: "failed"; error: ReturnType<typeof asError> }
  | { kind: "uncertain" }
  | { kind: "skipped" }
);

export async function saveRepositoryTools(
  plans: RepositoryTool[],
  workspace: string,
  add: (input: McpAdd) => Promise<McpServer>,
  canContinue: () => boolean,
): Promise<ToolResult[]> {
  const results: ToolResult[] = [];
  let stopped = false;
  for (const plan of plans) {
    if (stopped || !canContinue()) {
      results.push({ plan, kind: "skipped" });
      continue;
    }
    try {
      const saved = await add({
        name: plan.host,
        origin: "import:plugin",
        transport: { kind: "http", url: plan.url, headers: {}, ...(plan.sse && { legacy_sse: true }) },
      });
      if (
        !saved.id ||
        saved.workspace_id !== workspace ||
        saved.state !== "added" ||
        saved.origin !== "import:plugin" ||
        saved.transport.kind !== "http" ||
        saved.transport.url !== plan.url ||
        !!saved.transport.legacy_sse !== plan.sse
      ) {
        results.push({ plan, kind: "uncertain" });
        stopped = true;
      } else {
        results.push({ plan, kind: "saved", id: saved.id });
      }
    } catch (e) {
      const error = asError(e);
      if (["conflict", "invalid_input", "not_found", "denied", "auth_required"].includes(error.code)) {
        results.push({ plan, kind: "failed", error });
        stopped = error.code === "denied" || error.code === "auth_required";
      } else {
        results.push({ plan, kind: "uncertain" });
        stopped = true;
      }
    }
  }
  return results;
}

// Multiple files may declare the same destination. Never pick between conflicting modes.
export function groupRepositoryTools(candidates: (RepositoryTool | undefined)[]) {
  const groups: RepositoryTool[][] = [];
  let omitted = 0;
  for (const tool of candidates) {
    if (!tool) {
      omitted++;
      continue;
    }
    const group = groups.find(([first]) => sameAddress(first!.url, tool.url));
    if (group) group.push(tool);
    else groups.push([tool]);
  }
  const plans = groups.flatMap(([first, ...rest]) => {
    if (rest.some((plan) => plan.sse !== first!.sse || plan.url !== first!.url)) {
      omitted += rest.length + 1;
      return [];
    }
    return [first!];
  });
  return { plans, omitted };
}
