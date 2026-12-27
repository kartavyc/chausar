import { destinations, type Destination } from "./catalog";

export const githubDeviceUrl = "https://github.com/login/device";
export function githubMcp(url: string) {
  return url === "https://api.githubcopilot.com/mcp/" || url === "https://api.githubcopilot.com/mcp";
}

// Only trusted presets may start sign-in from the list. Never use a search result's name alone.
const authorization: Record<string, string> = {
  GitHub: githubDeviceUrl,
  Hindsight: "https://api.hindsight.ai/oauth/authorize",
  Mem0: "https://mcp.mem0.ai/authorize",
  Neon: "https://mcp.neon.tech/api/authorize",
  Webflow: "https://mcp.webflow.com/oauth/authorize",
  Sentry: "https://mcp.sentry.dev/oauth/authorize",
  Atlassian: "https://auth.atlassian.com/authorize",
  Cloudflare: "https://mcp.cloudflare.com/authorize",
  Figma: "https://www.figma.com/oauth/mcp",
  "Composio Connect": "https://connect.composio.dev/oauth/authorize",
  Zapier: "https://mcp.zapier.com/oauth/authorize",
  Supabase: "https://api.supabase.com/v1/oauth/authorize",
  Vercel: "https://vercel.com/oauth/authorize",
  Monid: "https://clerk.app.monid.ai/oauth/authorize",
  Higgsfield: "https://higgsfield.ai/_clerk/oauth/authorize",
  Linear: "https://mcp.linear.app/authorize",
  Notion: "https://mcp.notion.com/authorize",
  Tavily: "https://mcp.tavily.com/authorize",
  Firecrawl: "https://www.firecrawl.dev/api/oauth/authorize",
  "Atria Ad Maker": "https://auth.tryatria.com/oauth/authorize",
  Atria: "https://auth.tryatria.com/oauth/authorize",
  Stripe: "https://access.stripe.com/mcp/oauth2/authorize",
  Executor: "https://executor.sh/api/auth/oauth2/authorize",
  "Datadog US1": "https://app.datadoghq.com/oauth2/v1/authorize",
};
const publicTools = new Set([
  "Exa",
  "Microsoft Learn",
  "OpenAI Docs",
  "LangChain Docs",
  "Cloudflare Docs",
  "Svelte Docs",
]);
export type Route = { dest: Destination; authorize: string | null; via?: string };

export function browserRoute(d: Destination): Route | null {
  const dest = destinations.find((x) => x.url === d.url && x.name === d.name);
  if (!dest) return null;
  if (publicTools.has(dest.name)) return { dest, authorize: null };
  if (dest.name === "Slack") return forConnector(dest.name.toLowerCase());
  const authorize = authorization[dest.name];
  return authorize ? { dest, authorize } : null;
}

// These built-in tools and their chat alternatives use different accounts and permissions.
const integrations: Record<string, string> = {
  notion: "Notion",
  firecrawl: "Firecrawl",
  monid: "Monid",
  higgsfield: "Higgsfield",
  stripe: "Stripe",
  exa: "Exa",
};
const managed: Record<string, string> = {
  gmail: "Gmail",
  gcal: "Google Calendar",
  sheets: "Google Sheets",
  outlook: "Outlook",
  outlook_calendar: "Outlook",
  github: "GitHub",
  slack: "Slack",
  whatsapp: "WhatsApp Business",
  facebook_page: "Facebook",
  instagram: "Instagram",
  discord: "Discord",
};

export function forConnector(id: string): Route | null {
  const via = managed[id];
  const dest = destinations.find((d) => d.name === (via ? "Composio Connect" : integrations[id]));
  const route = dest && browserRoute(dest);
  return route ? { ...route, via } : null;
}

// For services that only issue a key, do not pretend opening a settings page connects the account.
export const accountPages: Record<string, string> = {
  telegram: "https://t.me/BotFather",
  elevenlabs: "https://elevenlabs.io/app/settings/api-keys",
  fal: "https://fal.ai/dashboard/keys",
  openai: "https://platform.openai.com/api-keys",
  gemini: "https://aistudio.google.com/apikey",
  razorpay: "https://dashboard.razorpay.com/",
  replicate: "https://replicate.com/account/api-tokens",
};

// These also support simpler chat connections. Show their key pages only on the direct form.
export const directKeyPages: Record<string, string> = {
  exa: "https://dashboard.exa.ai/",
  monid: "https://app.monid.ai/access/api-keys",
  higgsfield: "https://console.higgsfield.ai/",
};

export function checkedLogin(value: unknown, expected: string): string | null {
  if (typeof value !== "string") return null;
  try {
    const url = new URL(value);
    if (url.username || url.password || url.hash || url.origin + url.pathname !== expected) return null;
    return url.href;
  } catch {
    return null;
  }
}
