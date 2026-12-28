import type { Connection } from "@/contracts";
import { browserRoute } from "@/features/connections/browser-route";
import { destinations } from "@/features/connections/catalog";
import { t } from "@/i18n";
import type { AppGuide } from "./app-catalog";
import { serviceById, taskSuggestion, type Service } from "./app-services-index";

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

export function serviceMcpGuide(service: Service, current: AppGuide[]): AppGuide | undefined {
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
  return [...mcp.keys()].flatMap((id) => {
    const service = serviceById.get(id);
    const guide = service && serviceMcpGuide(service, current);
    return guide ? [guide] : [];
  });
}
