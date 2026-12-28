/** Stable names for preferences. A reply can identify rows, never supply a location or action. */
import type { OpName } from "@/engine";

export type Destination = {
  id: string;
  title: string;
  section:
    "this-device" | "workspace" | "privacy" | "ai" | "usage" | "servers" | "browser" | "devices" | "data";
  words: string;
  owner?: boolean;
  needs?: readonly OpName[];
  /** Only the desktop app has this control. */
  desktop?: boolean;
};

export const destinations = [
  { id: "appearance", title: "Appearance", section: "this-device", words: "theme system light dark mode रंग" },
  {
    id: "accent",
    title: "Accent colour",
    section: "this-device",
    words: "accent color palette theme buttons रंग",
  },
  { id: "text-size", title: "Text size", section: "this-device", words: "font scale large zoom अक्षर" },
  { id: "font", title: "Font", section: "this-device", words: "typeface typography Geist system फ़ॉन्ट" },
  {
    id: "motion",
    title: "Reduce motion",
    section: "this-device",
    words: "animation transition movement still accessibility एनिमेशन हलचल",
  },
  {
    id: "startup-animation",
    title: "Startup animation",
    section: "this-device",
    words: "opening launch splash motion still fast शुरुआत एनिमेशन हलचल",
  },
  {
    id: "tool-names",
    title: "Show exact tool names",
    section: "this-device",
    words: "agent steps trace activity mcp calls debugging टूल नाम चरण",
  },
  {
    id: "media-access",
    title: "Microphone and screen",
    section: "this-device",
    words: "mic input audio dictate voice record permission capture screenshot sound माइक आवाज़ अनुमति स्क्रीन",
  },
  {
    id: "incoming-agent-calls",
    title: "Allow incoming agent calls",
    section: "workspace",
    words: "agent ring answer audio voice calls एजेंट कॉल आवाज़ बातचीत",
    owner: true,
    needs: ["voice.incoming_call_setting", "voice.configure_incoming_calls"],
  },
  { id: "language", title: "Language", section: "this-device", words: "English Hindi हिन्दी अँग्रेज़ी" },
  {
    id: "browser-language",
    title: "Chausar browser language",
    section: "browser",
    words: "Chrome Chromium English Hindi हिन्दी अँग्रेज़ी ब्राउज़र भाषा",
    owner: true,
    needs: ["browser.profiles", "settings.get", "settings.set"],
  },
  {
    id: "send-key",
    title: "Enter sends the message",
    section: "this-device",
    words: "send key enter newline keyboard shortcut composer chat भेजें",
  },
  {
    id: "chat-order",
    title: "Sort chats",
    section: "this-device",
    words: "chat conversation order recent unread pinned चैट क्रम अपठित",
  },
  {
    id: "chat-colour",
    title: "Your chat colour",
    section: "workspace",
    words: "chat color message bubble appearance चैट संदेश रंग",
    needs: ["people.chat_colours", "people.set_chat_colour"],
  },
  {
    id: "show-agent-steps",
    title: "Show agent steps",
    section: "this-device",
    words: "agent activity thinking progress tool calls एजेंट चरण टूल",
  },
  {
    id: "compact-message-actions",
    title: "Compact message actions",
    section: "this-device",
    words: "message buttons toolbar menu copy reply संदेश कॉपी जवाब मेनू",
  },
  {
    id: "chat-link-target",
    title: "Open external chat links in",
    section: "this-device",
    words: "link browser default private tab destination लिंक ब्राउज़र निजी",
  },
  {
    id: "notices",
    title: "Notices",
    section: "this-device",
    words: "notifications previews mute alerts pause सूचनाएँ",
  },
  {
    id: "access",
    title: "Your access",
    section: "this-device",
    words: "account role member workspace owner team sign out अनुमति",
    needs: ["people.me"],
  },
  {
    id: "briefing",
    title: "Daily briefing",
    section: "this-device",
    words: "morning evening quiet hours report सुबह शाम",
    needs: ["briefings.settings", "briefings.settings_save"],
  },
  {
    id: "chat-previews",
    title: "Show chat excerpts",
    section: "privacy",
    words: "chat message previews hide recent list झलक",
  },
  {
    id: "photo-previews",
    title: "Show attached pictures automatically",
    section: "privacy",
    words: "photo image attachments chat preview hide तस्वीर",
  },
  {
    id: "usage-counts",
    title: "Anonymous usage counts",
    section: "privacy",
    words: "analytics consent statistics visits telemetry export anonymous गिनती उपयोग",
    owner: true,
  },
  {
    id: "timezone",
    title: "Time zone",
    section: "workspace",
    words: "timezone clock local time zone समय",
    owner: true,
    needs: ["workspaces.update"],
  },
  {
    id: "currency",
    title: "Currency",
    section: "workspace",
    words: "money rupee dollar prices INR USD रुपये",
    owner: true,
    needs: ["workspaces.update"],
  },
  {
    id: "learning",
    title: "Learning from work",
    section: "workspace",
    words: "agents learn skills memory teach suggestions सीखना",
    owner: true,
    needs: ["skills.set_learning"],
  },
  {
    id: "ai-accounts",
    title: "Whose account and limits apply?",
    section: "ai",
    words: "subscription plan AI account sign in provider pricing key खाता",
    owner: true,
    needs: ["providers.list", "providers.connect"],
  },
  {
    id: "default-ai",
    title: "What agents use",
    section: "ai",
    words: "model default provider switch backups fallback AI मॉडल",
    owner: true,
    needs: ["providers.list", "providers.connect", "providers.choices", "providers.set_default"],
  },
  {
    id: "agent-limit",
    title: "Agents on this server",
    section: "servers",
    words: "server agent count maximum cap limit एजेंट सर्वर सीमा संख्या",
    owner: true,
    needs: ["servers.list", "agents.server_limit", "agents.set_server_limit"],
  },
  {
    id: "experiments",
    title: "Background reviews",
    section: "servers",
    words:
      "background reviews chat summaries daily spending cap learning notice primary agent समीक्षा चैट सारांश खर्च",
    owner: true,
    needs: ["servers.list", "agents.background_reviews", "agents.set_background_reviews"],
  },
  {
    id: "usage-period",
    title: "Reporting period",
    section: "usage",
    words: "AI usage costs spend tokens dates खर्च",
    owner: true,
    needs: ["usage.summary"],
  },
  {
    id: "app-updates",
    title: "App updates",
    section: "this-device",
    words: "update upgrade version install download अपडेट संस्करण",
    desktop: true,
  },
  {
    id: "workspace-name",
    title: "Workspace name",
    section: "workspace",
    words: "general rename कार्यक्षेत्र नाम",
    owner: true,
    needs: ["workspaces.update"],
  },
  {
    id: "business-details",
    title: "Your business",
    section: "workspace",
    words: "general legal address invoice GSTIN state कारोबार पता",
    owner: true,
    needs: ["workspaces.update"],
  },
  {
    id: "trusted-chat-sites",
    title: "Trusted chat sites",
    section: "privacy",
    words: "links domains websites remove trust लिंक भरोसा",
  },
  {
    id: "approval-review",
    title: "Automatic approval review",
    section: "ai",
    words: "approval reviewer file writes safety मंज़ूरी",
    owner: true,
    needs: ["providers.list", "settings.get", "settings.set"],
  },
  {
    id: "chat-summaries",
    title: "Automatic summaries",
    section: "ai",
    words: "context compaction compact chat summary timing सार",
    needs: [
      "providers.list",
      "providers.connect",
      "conversations.context_policy",
      "conversations.set_context_policy",
    ],
  },
  {
    id: "paired-devices",
    title: "Paired with this Chausar",
    section: "devices",
    words: "members people invite access add pair phone computer role सदस्य लोग फ़ोन",
    owner: true,
    needs: ["devices.list"],
  },
  {
    id: "access-history",
    title: "Access history",
    section: "devices",
    words: "audit log changes joined removed ऑडिट बदलाव",
    owner: true,
    needs: ["devices.list", "devices.history"],
  },
  {
    id: "custom-roles",
    title: "Custom roles",
    section: "devices",
    words: "roles permissions agent access members भूमिका अनुमति",
    owner: true,
    needs: ["devices.list", "devices.custom_roles", "devices.save_custom_role", "devices.apply_custom_role"],
  },
  {
    id: "team-setup",
    title: "A team of two",
    section: "devices",
    words: "two people shared personal workspace members दो लोग टीम",
    owner: true,
    needs: [
      "devices.list",
      "devices.team_create",
      "devices.teams",
      "devices.pairings",
      "conversations.team_chat",
      "conversations.get",
      "conversations.create",
      "devices.pair_start",
      "devices.pair_cancel",
    ],
  },
  {
    id: "company-directories",
    title: "Company directories",
    section: "devices",
    words: "SCIM directory company sign in members डायरेक्टरी",
    owner: true,
    needs: ["devices.list", "devices.directories"],
  },
  {
    id: "server-storage",
    title: "Server storage",
    section: "servers",
    words: "disk space files terminals processes डिस्क जगह",
    owner: true,
    needs: ["servers.list", "system.resources"],
  },
  {
    id: "export-workspace",
    title: "Take one workspace with you",
    section: "data",
    words: "transfer export move download file निर्यात",
    needs: ["system.backup", "transfer.export", "transfer.plan"],
  },
  {
    id: "import-workspace",
    title: "Bring in a workspace",
    section: "data",
    words: "transfer import move upload file आयात",
    needs: ["system.backup", "transfer.export", "transfer.inspect", "transfer.import"],
  },
] as const satisfies readonly Destination[];
export type SettingName = (typeof destinations)[number]["id"];

export function setting(id: string) {
  return destinations.find((d) => d.id === id);
}

export function requestedSettings(source: string) {
  if (!source || source.length > 96) return;
  const lines = source.split("\n");
  if (lines.length > 3 || new Set(lines).size !== lines.length) return;
  const result: SettingName[] = [];
  for (const id of lines) {
    const d = setting(id);
    if (!d) return;
    result.push(d.id);
  }
  return result;
}

export function settingPath(id: SettingName) {
  const d = setting(id)!;
  return "/settings/" + d.section + "?show=" + d.id;
}
