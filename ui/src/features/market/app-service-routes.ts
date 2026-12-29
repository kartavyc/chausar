import { taskFor } from "./app-tasks";
import type { Connection } from "@/contracts";
import { browserRoute } from "@/features/connections/browser-route";
import { destinations } from "@/features/connections/catalog";
import { publicAddress, type PluginPlan } from "@/features/connections/plugin-file";
import { t } from "@/i18n";
import type { AppGuide, LocalAccount } from "./app-catalog";
import { endpoints } from "./app-service-endpoints";
import {
  localPrograms,
  matchesProgramTransport,
  packageBase,
  type LocalProgramPlan,
} from "./app-service-programs";
import {
  categoryNames,
  serviceByName,
  serviceById,
  taskSuggestion,
  type Service,
} from "./app-services-index";

export type { LocalProgramPlan } from "./app-service-programs";

export type DirectRoute = { connector: string; region?: "feishu" | "lark" };

// Connector manifest IDs are stable. The two bot regions share one manifest.
const direct = new Map<string, DirectRoute>([
  ["service-gmail", { connector: "gmail" }],
  ["service-google-calendar", { connector: "gcal" }],
  ["service-google-sheets", { connector: "sheets" }],
  ["service-elevenlabs", { connector: "elevenlabs" }],
  ["service-fal", { connector: "fal" }],
  ["service-feishu", { connector: "lark", region: "feishu" }],
  ["service-lark", { connector: "lark", region: "lark" }],
]);

export const directService = (service: Service) => direct.get(service.id);

export function directServiceAccounts(route: DirectRoute, workspace: string, accounts: Connection[]) {
  return accounts.filter((account) => {
    const config = account.config as { region?: unknown } | null;
    return (
      account.workspace_id === workspace &&
      account.connector === route.connector &&
      account.state !== "removed" &&
      (!route.region || config?.region === route.region)
    );
  });
}

// Each name and address pair was checked against the existing Chausar preset
// and the included service's reference manifest. Search text grants no route.
const mcp = new Map<string, readonly [name: string, url: string]>([
  ["service-composio", ["Composio Connect", "https://connect.composio.dev/mcp"]],
  ["service-datadog", ["Datadog US1", "https://mcp.datadoghq.com/v1/mcp"]],
  ["service-svelte", ["Svelte Docs", "https://mcp.svelte.dev/mcp"]],
  ["service-zapier", ["Zapier", "https://mcp.zapier.com/api/v1/connect"]],
]);

export function serviceMcp(service: Service) {
  const preset = mcp.get(service.id);
  if (!preset) return;
  const dest = destinations.find((d) => d.name === preset[0] && d.url === preset[1]);
  const route = dest && browserRoute(dest);
  if (route && !route.via) return route;
}

// The offline pins describe web transports, never trusted browser destinations.
// Sign-in goes through MCP discovery and the existing sign-in site review.
const web = new Map<string, PluginPlan>();
for (const [name, url, access, ...headers] of endpoints) {
  const service = serviceByName.get(name);
  const address = publicAddress(url);
  if (!service || !address || address.href !== url) continue;
  if ((access === "key" || access === "either") !== !!headers.length) continue;
  web.set(service.id, {
    url,
    host: address.hostname,
    login: access === "browser" || access === "either",
    fields: headers.map((header) => ({ header, bearer: header === "Authorization" })),
  });
}

export const serviceWeb = (service: Service) =>
  serviceById.get(service.id) === service ? web.get(service.id) : undefined;

export function serviceMcpGuide(service: Service, current: AppGuide[]): AppGuide | undefined {
  const plan = serviceWeb(service);
  if (plan) {
    const task = taskFor(service.name);
    return {
      id: service.id,
      name: service.name,
      url: plan.url,
      login: plan.login,
      task: t(categoryNames[service.category]),
      example: task ? t(task.example) : taskSuggestion(service.category),
      keywords: task?.words,
      web: plan,
    };
  }
  const route = serviceMcp(service);
  if (!route) return;
  const related = current.find((g) => g.url === route.dest.url);
  return {
    id: service.id,
    name: service.name,
    url: route.dest.url,
    login: !!route.authorize,
    task: service.id === "service-datadog" ? t("Datadog US1") : (related?.task ?? t("Tools for chat")),
    example: related?.example ?? taskSuggestion(service.category),
    keywords: route.dest.keywords,
  };
}

export function serviceMcpGuides(current: AppGuide[]) {
  return [...mcp.keys(), ...web.keys()].flatMap((id) => {
    const service = serviceById.get(id);
    const guide = service && serviceMcpGuide(service, current);
    return guide ? [guide] : [];
  });
}

const programs = new Map<string, LocalProgramPlan>();
for (const [name, command, args, env, fields, flags] of localPrograms) {
  const service = serviceByName.get(name);
  if (!service) continue;
  const pathSuffix = command.startsWith("~/") ? command.slice(1) : undefined;
  programs.set(service.id, {
    id: service.id,
    name: service.name,
    command,
    args,
    env,
    fields,
    packageName: command === "npx" && args[1] ? packageBase(args[1]) : undefined,
    pathSuffix,
    macOnly: !!flags?.macOnly,
  });
}

export const serviceProgram = (service: Service) =>
  serviceById.get(service.id) === service ? programs.get(service.id) : undefined;

export function matchesProgram(program: LocalProgramPlan, account: LocalAccount) {
  // Origin groups custom paths for review. It is never authority to start a program.
  if (account.origin?.startsWith("import:service-")) return account.origin === programOrigin(program);
  return matchesProgramTransport(program, account.transport);
}

export function programOrigin(program: LocalProgramPlan) {
  return "import:" + program.id;
}
