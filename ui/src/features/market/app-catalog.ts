import type { McpServer } from "@/contracts";
import { browserRoute } from "@/features/connections/browser-route";
import { destinations } from "@/features/connections/catalog";
import { publicAddress, type PluginPlan } from "@/features/connections/plugin-file";
import { t } from "@/i18n";

// Examples are ours, never supplied by a directory, an account title or tool metadata.
// A task suggests where to look. Only a workspace check can supply actual tools.
export type AppGuide = {
  id: string;
  name: string;
  url: string;
  login: boolean;
  task: string;
  example: string;
  keywords?: string;
  web?: PluginPlan;
};

export function guides(): AppGuide[] {
  const tasks: [string, string, string[]][] = [
    [
      t("Compare prices"),
      t(
        "Compare two offers in a table. Include the source links, dates and fees. Ask me which offers first.",
      ),
      ["Parallel", "Exa", "Tavily"],
    ],
    [
      t("Read web pages"),
      t(
        "Check a claim against the original web pages. Ask for the claim and links, then flag missing evidence.",
      ),
      ["Firecrawl", "Monid"],
    ],
    [
      t("Find notes"),
      t("Find the last decision on a project and show the notes behind it. Ask which project first."),
      ["Hindsight", "Mem0", "Notion"],
    ],
    [
      t("Track project issues"),
      t("Find unresolved issues in a project and group them by owner. Ask which project to review."),
      ["Linear", "Atlassian"],
    ],
    [
      t("Review payments"),
      t(
        "Find unpaid invoices for a date range I choose. Show totals by currency and leave the invoices unchanged.",
      ),
      ["Stripe"],
    ],
    [
      t("Review a design"),
      t("Ask for a page or design to review. List three changes that could make it easier to use."),
      ["Figma", "Webflow"],
    ],
    [
      t("Plan a video ad"),
      t(
        "Help me plan a short product video. Check what is possible before generating anything or using credits.",
      ),
      ["Atria", "Atria Ad Maker", "Higgsfield"],
    ],
    [
      t("Look up documentation"),
      t("Find the official instructions for a feature I name. Cite the source and mention version limits."),
      ["Microsoft Learn", "OpenAI Docs", "Svelte Docs", "Cloudflare Docs", "LangChain Docs"],
    ],
    [
      t("Investigate errors"),
      t("Ask for a service and time range, then summarise recurring errors without changing settings."),
      ["Sentry", "Datadog US1"],
    ],
    [
      t("Explore a database"),
      t("Ask which project to inspect, then explain its table structure without reading customer records."),
      ["Neon", "Supabase"],
    ],
    [
      t("Check website hosting"),
      t("Ask for the site name, then check its deployment status without making changes."),
      ["Vercel", "Cloudflare"],
    ],
  ];
  // A candidate address, with no promise of free access or a successful login.
  const parallel = {
    name: "Parallel",
    url: "https://mcp.parallel.ai/mcp",
    keywords: "web search research prices pdf fact check",
  };
  return tasks.flatMap(([task, example, apps]) =>
    apps.flatMap((name) => {
      const dest = name === parallel.name ? parallel : destinations.find((d) => d.name === name);
      if (!dest) return [];
      const route = browserRoute(dest);
      // Never send a user to a different host (for example a broker) on the
      // strength of a familiar name. Brokered routes have their own setup.
      if (route?.via || (route && route.dest.url !== dest.url)) return [];
      return [
        {
          id: name.toLowerCase().replaceAll(" ", "-"),
          name,
          task,
          example,
          url: dest.url,
          login: !!route?.authorize,
          keywords: dest.keywords,
        },
      ];
    }),
  );
}

export function matchesApp(guide: AppGuide, query: string) {
  // Category-wide task ideas aren't evidence of a service capability.
  const hay = [guide.name, guide.task, guide.web ? "" : guide.example, guide.url, guide.keywords]
    .join(" ")
    .toLowerCase();
  return query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .every((word) => hay.includes(word));
}

export type WebAccount = McpServer & { transport: Extract<McpServer["transport"], { kind: "http" }> };
export type LocalAccount = McpServer & { transport: Extract<McpServer["transport"], { kind: "stdio" }> };

export function localAccounts(servers: McpServer[], workspace: string) {
  return servers.filter(
    (s): s is LocalAccount =>
      s.workspace_id === workspace && s.state !== "removed" && s.transport.kind === "stdio",
  );
}

export function webAccounts(servers: McpServer[], workspace: string) {
  return servers.filter((s): s is WebAccount => {
    if (s.workspace_id !== workspace || s.state === "removed" || s.transport.kind !== "http") return false;
    // Manual settings may contain private parameters. Leave those accounts in
    // Connections rather than exposing their full addresses in search results.
    try {
      const u = new URL(s.transport.url);
      return (
        (u.protocol === "https:" || u.protocol === "http:") &&
        !u.username &&
        !u.password &&
        !u.search &&
        !u.hash
      );
    } catch {
      return false;
    }
  });
}

export function searchAllowed(term: string) {
  return (
    new TextEncoder().encode(term).length <= 120 &&
    /^[\p{L}\p{N}][\p{L}\p{M}\p{N} .-]*$/u.test(term) &&
    !/(?:\b(?:sk-|xox[baprs]-|Bearer\b)|[a-z0-9-]{32})/i.test(term)
  );
}

// An unknown listing contributes only its public address. Never adopt its
// instructions, authorisation links, branding or a browser route by name.
export function publicGuides(entries: { url: string }[], local: AppGuide[]) {
  const seen = new Set(local.map((d) => d.url.replace(/\/+$/, "")));
  return entries.flatMap(({ url }) => {
    const address = publicAddress(url);
    const key = address?.href.replace(/\/+$/, "");
    if (!key || !address || seen.has(key)) return [];
    seen.add(key);
    return [{ url: address.href, name: address.hostname }];
  });
}
