import { t } from "@/i18n";

const registered = new Set([
  "service-google-docs",
  "service-google-drive",
  "service-google-slides",
  "service-meta-ads",
]);
export const needsRegisteredApp = (id: string) => registered.has(id);

// Only show requirements we know. Availability and the signed-in account's
// actual permissions still have to be checked with the service.
export function serviceNeeds(id: string) {
  const plan = plans.get(id);
  if (plan) return t("Requires {plan}.", { plan });
  switch (id) {
    case "service-google-docs":
    case "service-google-drive":
    case "service-google-slides":
      return t(
        "Google’s preview requires your own OAuth app with access to this service. After adding, choose Manage connection and use an app you registered.",
      );
    case "service-meta-ads":
      return t(
        "You need an approved Meta app that accepts Chausar’s local sign-in callback. After adding, enter its details in Manage connection.",
      );
    case "service-customer-io":
      return t("An admin must enable MCP. This address is for accounts outside the EU.");
    case "service-customer-io-eu":
      return t("Use this address only for an EU account. Ask your admin to enable MCP.");
    case "service-paper-cloud":
      return t(
        "Sign in to Paper Cloud in your browser. For a file open in Paper Desktop, choose Paper instead.",
      );
    case "service-datadog-eu":
    case "service-sonarqube-cloud":
      return t("Use this address only for an EU account.");
    case "service-launchdarkly":
      return t("This address does not support EU or Federal accounts.");
    case "service-adobe-analytics":
      return t("Ask an Adobe admin for read-only or full MCP access.");
    case "service-fellow":
    case "service-incident-io":
    case "service-pylon":
      return t("Ask an admin to enable MCP for your workspace.");
    case "service-clickhouse-cloud":
      return t("Enable the remote MCP server for each service you want to use.");
    case "service-monday-com":
      return t("An admin may need to install the monday MCP app first.");
    case "service-grafana-cloud":
      return t("You need the Cloud MCP User role.");
    case "service-klaviyo":
      return t("Sign in as an owner, admin or manager.");
    case "service-lmcp":
      return t("Install LMCP first and review what Cloud Data Forwarding shares before switching it on.");
    case "service-littlebird":
      return t("Requires {plan} or higher.", { plan: "Littlebird Power" });
    case "service-riverside":
      return t("Requires {plan} or higher.", { plan: "Riverside Grow" });
    case "service-kit":
    case "service-magnific":
    case "service-trypost":
      return t("You need an active paid plan for MCP access.");
    case "service-dataforseo":
      return t("Requests use your account balance.");
    case "service-robinhood":
      return t("Trading requires a separate Agentic account. Review trading permissions before signing in.");
    case "service-public":
    case "service-coinbase":
      return t("Tools may place orders. Review trading permissions before signing in.");
    case "service-godaddy":
      return t("Public domain searches only. This does not connect a private account.");
    case "service-highlevel":
      return t("Use a private integration token and the location ID from the same sub-account.");
    case "service-openpanel":
      return t("Use an MCP token from a read or root client. Choose read for limited access.");
    case "service-posthog":
      return t("Use a personal API key from your project settings.");
    case "service-revenuecat":
      return t("Use a secret project API key. A read-only key is enough to view data.");
    case "service-tessie":
      return t("A developer access token can give tools control of your vehicles.");
    case "service-airtable":
      return t("Needs an Airtable API key.");
    case "service-apple-apps":
      return t(
        "Works on Mac only. Uses the community mcp-icloud server and needs macOS Automation permission for Mail, Calendar, Contacts, Reminders, Notes, Messages and Safari. Review writes before approving.",
      );
    case "service-brave-search":
      return t("Needs a Brave Search API key.");
    case "service-hevy":
      return t("Uses the community hevy-mcp server and requires a Hevy Pro API key.");
    case "service-hubspot":
      return t(
        "Use a HubSpot service key or private app access token with only the CRM scopes you want agents to use.",
      );
    case "service-obsidian":
      return t("Keep Obsidian open with the Local REST API plugin enabled and enter its API key.");
    case "service-paper":
      return t(
        "Install Paper Desktop and open a file before checking tools. Enter the full path to .paper/bin/paper and use mcp as the argument.",
      );
    case "service-resend":
      return t("Needs a Resend API key. Tools can send email, so review each write before approving.");
  }
}

const plans = new Map([
  ["service-dealroom", "Dealroom Premium"],
  ["service-hex", "Hex Team / Enterprise"],
  ["service-kensho", "S&P Global / Kensho"],
  ["service-raindrop-io", "Raindrop.io Pro"],
  ["service-refero", "Refero Pro"],
  ["service-withings", "Withings+"],
]);

export function unsupportedReason(id: string) {
  switch (id) {
    case "service-excalidraw":
      return t("This integration needs an interactive drawing view that chat cannot display.");
    case "service-heyreach":
      return t("Chausar has no confirmed sign-in address for HeyReach.");
  }
}
