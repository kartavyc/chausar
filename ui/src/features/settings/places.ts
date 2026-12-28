/** Server settings that already have a screen outside Settings. Search links there instead of
 * repeating the controls. Chat replies cannot name these. */
import type { Destination } from "./targets";

export type Place = Pick<Destination, "title" | "words" | "owner" | "needs"> & {
  to: string;
  /** The page it opens, shown under the result. */
  on: string;
};

export const places: readonly Place[] = [
  {
    title: "Shared instructions and style",
    to: "/agents",
    on: "Agents",
    words: "personality instructions tone guidance निर्देश व्यक्तित्व",
    owner: true,
    needs: ["agents.list", "agents.guidance", "agents.set_guidance"],
  },
  {
    title: "Defaults for new agents",
    to: "/agents",
    on: "Agents",
    words: "agent defaults plan review notices steer एजेंट डिफ़ॉल्ट समीक्षा",
    owner: true,
    needs: ["agents.list", "agents.defaults"],
  },
  {
    title: "One AI for every agent",
    to: "/agents",
    on: "Agents",
    words: "require provider model for all agents एजेंट मॉडल प्रदाता",
    owner: true,
    needs: ["agents.list", "agents.required_ai", "agents.require_ai"],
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
    words: "memory facts remember यादें याद",
    needs: ["memory.list", "memory.search"],
  },
  {
    title: "Connections",
    to: "/connections",
    on: "Connections",
    words: "vault secrets keys logins Google Gmail Drive apps MCP tool servers ऐप",
    owner: true,
    needs: ["connectors.list", "connections.start", "connections.finish"],
  },
  {
    title: "Websites",
    to: "/websites",
    on: "Websites",
    words: "sites publish hosting वेबसाइट",
    needs: ["sites.list", "sites.get"],
  },
];
