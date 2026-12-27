export type Destination = { name: string; url: string; keywords?: string; group?: string };
export const memoryServices: Destination[] = [
  { name: "Hindsight", url: "https://api.hindsight.ai/mcp", keywords: "memory notes recall banks" },
  { name: "Mem0", url: "https://mcp.mem0.ai/mcp", keywords: "memory notes search" },
];
// Remote addresses only. Adding one never installs a local program or starts a paid job.
export const destinations: Destination[] = [
  ...memoryServices,
  {
    name: "Sentry",
    url: "https://mcp.sentry.dev/mcp",
    keywords: "crashes issues errors monitoring",
    group: "Developer tools",
  },
  { name: "Neon", url: "https://mcp.neon.tech/mcp", keywords: "postgres database", group: "Developer tools" },
  {
    name: "Webflow",
    url: "https://mcp.webflow.com/mcp",
    keywords: "website web design cms landing page",
    group: "Team apps",
  },
  {
    name: "Svelte Docs",
    url: "https://mcp.svelte.dev/mcp",
    keywords: "sveltekit website design",
    group: "Documentation",
  },
  {
    name: "Microsoft Learn",
    url: "https://learn.microsoft.com/api/mcp",
    group: "Documentation",
    keywords: "azure windows microsoft office",
  },
  { name: "Atria", url: "https://api.tryatria.com/mcp" },
  { name: "Atria Ad Maker", url: "https://api.tryatria.com/mcp/ad-maker" },
  { name: "Higgsfield", url: "https://mcp.higgsfield.ai/mcp" },
  { name: "Monid", url: "https://mcp.monid.ai/v1" },
  { name: "Exa", url: "https://mcp.exa.ai/mcp" },
  { name: "Firecrawl", url: "https://mcp.firecrawl.dev/v2/mcp-oauth" },
  { name: "Notion", url: "https://mcp.notion.com/mcp" },
  { name: "Linear", url: "https://mcp.linear.app/mcp" },
  { name: "GitHub", url: "https://api.githubcopilot.com/mcp/" },
  {
    name: "Composio Connect",
    url: "https://connect.composio.dev/mcp",
    keywords: "google drive gmail calendar microsoft outlook slack hubspot salesforce",
    group: "Connected apps",
  },
  {
    name: "Zapier",
    url: "https://mcp.zapier.com/api/v1/connect",
    keywords: "gmail calendar forms sheets crm mailchimp",
    group: "Connected apps",
  },
  { name: "Executor", url: "https://mcp.executor.sh/mcp", keywords: "tools", group: "Connected apps" },
  {
    name: "OpenAI Docs",
    url: "https://developers.openai.com/mcp",
    keywords: "codex chatgpt",
    group: "Documentation",
  },
  {
    name: "Cloudflare Docs",
    url: "https://docs.mcp.cloudflare.com/mcp",
    keywords: "workers pages",
    group: "Documentation",
  },
  {
    name: "LangChain Docs",
    url: "https://docs.langchain.com/mcp",
    keywords: "langgraph",
    group: "Documentation",
  },
  {
    name: "Atlassian",
    url: "https://mcp.atlassian.com/v2/mcp",
    keywords: "jira confluence",
    group: "Team apps",
  },
  { name: "Figma", url: "https://mcp.figma.com/mcp", keywords: "design", group: "Team apps" },
  { name: "Slack", url: "https://mcp.slack.com/mcp", keywords: "channels", group: "Team apps" },
  { name: "Tavily", url: "https://mcp.tavily.com/mcp/", keywords: "search", group: "Research" },
  {
    name: "Datadog US1",
    url: "https://mcp.datadoghq.com/v1/mcp",
    keywords: "monitoring",
    group: "Developer tools",
  },
  {
    name: "Cloudflare",
    url: "https://mcp.cloudflare.com/mcp",
    keywords: "dns workers",
    group: "Developer tools",
  },
  { name: "Stripe", url: "https://mcp.stripe.com", group: "Team apps", keywords: "payments" },
  { name: "Vercel", url: "https://mcp.vercel.com", keywords: "hosting", group: "Developer tools" },
  { name: "Supabase", url: "https://mcp.supabase.com/mcp", keywords: "database", group: "Developer tools" },
];

export function matchingServers(query: string) {
  const search = query.toLowerCase().trim().split(/\s+/);
  return destinations.filter((d) =>
    search.every((word) => [d.name, d.keywords, d.group].some((s) => s?.toLowerCase().includes(word))),
  );
}

/** A deliberate, local preview. URL credentials and private query strings
 * never go through public search or become a setup recommendation. */
export function directServer(text: string): Destination | null {
  const input = text
    .trim()
    .replace(
      /^(?:please +)?(?:connect|add|link|set up) +(?:(?:my|the) +)?(?:(?:mcp|t3 code)(?: +server)? +)?/i,
      "",
    );
  if (!/^https?:\/\/[^\s?#]+$/i.test(input)) return null;
  try {
    const u = new URL(input);
    if (u.username || u.password || u.hostname.length < 1 || u.href.length > 2048) return null;
    if (u.protocol !== "https:" && !["localhost", "127.0.0.1", "[::1]"].includes(u.hostname)) return null;
    return (
      destinations.find((d) => new URL(d.url).href === u.href) ?? {
        name: /t3 code/i.test(text) ? "T3 Code" : u.hostname,
        url: u.href,
      }
    );
  } catch {
    return null;
  }
}
