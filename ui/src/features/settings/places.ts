/** Settings managed on another screen. Chat replies cannot name these. */
import type { OpName } from "@/engine";
import type { SettingsPage } from "./settings-navigation";
import type { Destination } from "./targets";

export type Place = Pick<Destination, "title" | "words" | "aliases" | "owner" | "needs"> & {
  to: string;
  /** The page it opens, shown under the result. */
  on: string;
  /** Only the main entry for each screen belongs in the navigation. */
  group?: SettingsPage["group"];
  /** The shell checks these for the whole feature, even on read-only screens. */
  routeNeeds?: readonly OpName[];
};

export const connectionOps = ["connectors.list", "connections.start", "connections.finish"] as const;
const agents = {
  to: "/agents",
  on: "Agents",
  owner: true,
  routeNeeds: ["agents.create"],
} as const;

export const places: readonly Place[] = [
  {
    ...agents,
    title: "Agents",
    group: "ai",
    words: "assistants team add new एजेंट सहायक",
    aliases: ["एजेंट"],
    needs: ["agents.list", "agents.create"],
  },
  {
    ...agents,
    title: "Import or export agents",
    words: "agent file profile openbot zip soul.md agents.md आयात निर्यात फ़ाइल प्रोफ़ाइल",
    aliases: ["import agents", "agent import", "एजेंट आयात"],
    needs: ["agents.list", "agents.import", "agents.export"],
  },
  {
    ...agents,
    title: "Shared instructions and style",
    words: "workspace personality instructions tone guidance कार्यक्षेत्र निर्देश व्यक्तित्व",
    needs: ["agents.list", "agents.guidance", "agents.set_guidance"],
  },
  {
    ...agents,
    title: "Defaults for new agents",
    words: "agent defaults plan review notices steer एजेंट डिफ़ॉल्ट समीक्षा",
    needs: ["agents.list", "agents.defaults", "agents.set_defaults"],
  },
  {
    ...agents,
    title: "One AI for every agent",
    words: "require provider model for all agents एजेंट मॉडल प्रदाता",
    needs: ["agents.list", "agents.required_ai", "agents.require_ai", "providers.list"],
  },
  {
    title: "Permissions",
    to: "/permissions",
    on: "Permissions",
    words: "approvals approval mode autonomy rules limits allow ask deny अनुमतियाँ मंज़ूरी नियम",
    needs: ["permissions.list", "permissions.remove"],
  },
  {
    title: "What your agents know",
    to: "/agents/known",
    on: "Agents",
    group: "ai",
    words: "facts remember यादें याद",
    aliases: ["memory", "memories", "मेमोरी", "याददाश्त"],
    needs: ["agents.list", "memory.list", "memory.search"],
    routeNeeds: agents.routeNeeds,
  },
  {
    title: "Connections",
    to: "/connections",
    on: "Connections",
    group: "business",
    words: "vault secrets keys logins Google Gmail Drive apps MCP tool servers ऐप तिजोरी वॉल्ट पासवर्ड",
    owner: true,
    needs: connectionOps,
  },
  {
    title: "Websites",
    to: "/websites",
    on: "Websites",
    group: "business",
    words: "publish hosting वेबसाइट",
    aliases: ["sites", "site", "साइट", "साइटें"],
    needs: ["sites.list", "sites.get"],
    routeNeeds: ["sites.build", "sites.handover"],
  },
];
