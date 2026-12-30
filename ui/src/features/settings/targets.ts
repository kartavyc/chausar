/** Stable names for preferences. A reply can identify rows, never supply a location or action. */
import type { OpName } from "@/engine";

export type Availability =
  | "online"
  | "active-workspace"
  | "app-updates"
  | "window-backdrop"
  | "activity-strip"
  | "keep-awake"
  | "local-engines"
  | "desktop-page-launchers"
  | "screen-shortcut"
  | "team-integration-policy"
  | "shared-workspace-naming"
  | "script-access"
  | "client-request-limit";

export type Destination = {
  id: string;
  title: string;
  section:
    | "this-device"
    | "workspace"
    | "privacy"
    | "ai"
    | "usage"
    | "servers"
    | "browser"
    | "devices"
    | "data"
    | "client-keys"
    | "shortcuts"
    | "team-integration-policy";
  words: string;
  /** Prefer these common names over a mention on another page. */
  aliases?: readonly string[];
  owner?: boolean;
  needs?: readonly OpName[];
  /** Only the desktop app has this control. */
  desktop?: boolean;
  /** Only windows inside the Chausar desktop app have this control. */
  desktopApp?: boolean;
  /** Only the desktop app connected to its own host engine has this control. */
  desktopHost?: boolean;
  /** Only macOS has this control. */
  mac?: boolean;
  /** Only desktop builds with screen selection have this control. */
  screenPicker?: boolean;
  /** Control also depends on live engine or desktop shell availability. */
  available?: Availability;
};

export const exportWorkspaceOps = ["system.backup", "transfer.export", "transfer.plan"] as const;
export const importWorkspaceOps = ["system.backup", "transfer.inspect", "transfer.import"] as const;
export const instanceTransferOps = [
  "system.backup",
  "transfer.instance_export",
  "transfer.instance_preview",
  "transfer.instance_apply",
] as const satisfies readonly OpName[];

export const destinations = [
  {
    id: "appearance",
    title: "Appearance",
    section: "this-device",
    words: "theme system light dark mode look रंग थीम डार्क मोड हल्का गहरा रूप",
  },
  {
    id: "window-backdrop",
    title: "Window background",
    section: "this-device",
    words: "transparent translucent blur vibrancy backdrop solid contrast पारदर्शी धुंधली पृष्ठभूमि",
    desktop: true,
    mac: true,
    available: "window-backdrop",
  },
  {
    id: "accent",
    title: "Accent colour",
    section: "this-device",
    words: "accent color palette theme colours buttons रंग थीम",
  },
  {
    id: "logo-colour",
    title: "Logo colour",
    section: "this-device",
    words: "logo color brand mark लोगो का रंग",
  },
  {
    id: "bubble-style",
    title: "Bubble style",
    section: "this-device",
    words: "chat message bubbles filled outline plain text बबल संदेश शैली",
  },
  {
    id: "chat-background",
    title: "Chat background",
    section: "this-device",
    words: "chat wallpaper color colour theme background चैट पृष्ठभूमि रंग",
  },
  {
    id: "activity-strip",
    title: "Show activity above other windows",
    section: "this-device",
    words:
      "activity strip floating overlay notch menu bar approvals status trackpad haptic feedback tap गतिविधि पट्टी ऊपर ट्रैकपैड थाप",
    owner: true,
    desktop: true,
    desktopHost: true,
    mac: true,
    available: "activity-strip",
  },
  {
    id: "text-size",
    title: "Text size",
    section: "this-device",
    words: "font scale large zoom अक्षर आकार लिखावट बड़ा",
  },
  { id: "font", title: "Font", section: "this-device", words: "typeface typography Geist system फ़ॉन्ट फॉन्ट" },
  {
    id: "chat-spacing",
    title: "Chat line spacing",
    section: "this-device",
    words: "chat spacing line height gap compact roomy चैट में पंक्तियों का अंतर लाइन दूरी जगह",
  },
  {
    id: "code-font",
    title: "Code font",
    section: "this-device",
    words: "monospace Geist Mono typeface कोड का फ़ॉन्ट फॉन्ट मोनो",
  },
  {
    id: "menu-animation",
    title: "Animate menus and dialogs",
    section: "this-device",
    words: "menu dialog animation motion popup transition मेन्यू और डायलॉग का एनिमेशन मेनू हलचल",
  },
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
  {
    id: "language",
    title: "Language",
    section: "this-device",
    words: "app interface english hindi bhasha भाषा हिन्दी हिंदी अंग्रेजी अंग्रेज़ी अँग्रेज़ी",
  },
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
    available: "active-workspace",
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
    words:
      "agents learn skills memory teach suggestions review timing archive replies quiet period सीखना समीक्षा",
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
    id: "script-access",
    title: "Local scripts by default on this server",
    section: "servers",
    words: "agent client key access script defaults on off एजेंट स्क्रिप्ट पहुँच डिफ़ॉल्ट चालू बंद",
    aliases: ["local scripts", "script access", "स्थानीय स्क्रिप्ट", "स्क्रिप्ट की पहुँच"],
    owner: true,
    needs: ["servers.list", "agents.script_access", "agents.set_script_access"],
    available: "script-access",
  },
  {
    id: "chat-delivery",
    title: "Messages while an agent is working",
    section: "servers",
    words: "steer join queue delivery send now wait while busy corrections संदेश कतार इंतज़ार",
    owner: true,
    needs: ["servers.list", "messages.delivery_default", "messages.set_delivery_default"],
  },
  {
    id: "server-guidance",
    title: "Instructions for every agent on this server",
    section: "servers",
    words:
      "server shared instructions default personality reply style tone all agents सर्वर निर्देश शैली व्यक्तित्व डिफ़ॉल्ट डिफॉल्ट जवाब देने की",
    owner: true,
    needs: ["servers.list", "agents.server_guidance", "agents.set_server_guidance"],
  },
  {
    id: "experiments",
    title: "Background reviews",
    section: "servers",
    words:
      "background reviews labs experiments experimental प्रायोगिक प्रयोगात्मक proactive chat summaries daily spending cap reserve plan capacity learning notice primary agent समीक्षा प्रयोग चैट सारांश खर्च",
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
    words: "desktop update upgrade version install download डेस्कटॉप अपडेट संस्करण",
    desktop: true,
    available: "app-updates",
  },
  {
    id: "local-engines",
    title: "Extra local servers",
    section: "this-device",
    words: "local server add business restart database recovery लोकल सर्वर व्यवसाय डेटाबेस",
    aliases: ["local servers", "लोकल सर्वर"],
    owner: true,
    desktop: true,
    desktopHost: true,
    available: "local-engines",
  },
  {
    id: "desktop-page-launchers",
    title: "Desktop page launchers",
    section: "this-device",
    words: "desktop page launcher shortcut install app window revoke डेस्कटॉप पेज लॉन्चर शॉर्टकट",
    desktop: true,
    desktopHost: true,
    available: "desktop-page-launchers",
  },
  {
    id: "keep-awake",
    title: "Keep this Mac awake",
    section: "this-device",
    words: "power sleep idle battery plugged mac awake caffeinate नींद बैटरी बिजली जागता",
    owner: true,
    desktop: true,
    mac: true,
    available: "keep-awake",
  },
  {
    id: "device-connection",
    title: "Connection on this device",
    section: "this-device",
    words: "connection status online offline check latency install app कनेक्शन जांच",
  },
  {
    id: "private-network",
    title: "Private addresses only",
    section: "this-device",
    words: "network private ip lan local https addresses security निजी पता नेटवर्क",
    desktopApp: true,
  },
  {
    id: "screen-shortcut",
    title: "Ask about screen from any app",
    section: "shortcuts",
    words: "point and ask screen capture screenshot global shortcut hotkey स्क्रीन शॉर्टकट",
    desktop: true,
    screenPicker: true,
    available: "screen-shortcut",
  },
  {
    id: "shared-workspace-naming",
    title: "Shared workspace naming",
    section: "workspace",
    words: "team rename handoff naming control offer grant साझा कार्यक्षेत्र नाम",
    needs: ["team_names.status"],
    available: "shared-workspace-naming",
  },
  {
    id: "team-personal-integrations",
    title: "Allow personal integrations",
    section: "team-integration-policy",
    words: "team personal integrations tool servers mcp plugins custom api policy टीम निजी एकीकरण नीति",
    owner: true,
    needs: ["devices.team_integration_policy", "devices.set_team_integration_policy"],
    available: "team-integration-policy",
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
    id: "past-erasures",
    title: "Past candidate erasures",
    section: "privacy",
    words: "erasure cleanup departing client archived desk privacy delete विलोपन सफाई",
    owner: true,
    needs: ["playbooks.list_departing_client_erasures", "playbooks.finish_departing_client_erasure"],
  },
  {
    id: "diagnostics",
    title: "Diagnostics",
    section: "privacy",
    words: "health database check failed jobs support report troubleshooting निदान जांच स्वास्थ्य",
    owner: true,
    needs: ["system.health"],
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
    words:
      "members users people staff invite access add pair phone computer role सदस्य लोग फ़ोन उपयोगकर्ता यूज़र कर्मचारी",
    owner: true,
    needs: ["devices.list"],
  },
  {
    id: "access-history",
    title: "Access history",
    section: "devices",
    words: "audit log changes joined removed ऑडिट बदलाव",
    aliases: ["audit", "ऑडिट"],
    owner: true,
    needs: ["devices.list", "devices.history"],
  },
  {
    id: "custom-roles",
    title: "Custom roles",
    section: "devices",
    words: "roles permissions agent access members भूमिका भूमिकाएँ भूमिकाएं अनुमति",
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
    id: "managed-server",
    title: "Managed server",
    section: "servers",
    words: "managed hosting billing provider storage plans order प्रबंधित सर्वर बिलिंग",
    owner: true,
    needs: [
      "servers.list",
      "billing.connection",
      "billing.snapshot",
      "billing.server_review",
      "billing.server_order",
    ],
    available: "online",
  },
  {
    id: "server-storage",
    title: "Server storage",
    section: "servers",
    words: "disk space files terminals processes डिस्क जगह",
    aliases: ["storage", "स्टोरेज", "भंडारण"],
    owner: true,
    needs: ["servers.list", "system.resources"],
    available: "online",
  },
  {
    id: "client-request-limit",
    title: "Requests an hour per agent",
    section: "client-keys",
    words: "local scripts rate limit hourly requests throttle api limit स्क्रिप्ट प्रति घंटा सीमा",
    owner: true,
    desktopHost: true,
    needs: ["devices.client_key_settings", "devices.set_client_request_limit"],
    available: "client-request-limit",
  },
  {
    id: "mcp-client-keys",
    title: "MCP client keys",
    section: "client-keys",
    words: "mcp client bearer token endpoint key api एमसीपी कुंजी टोकन",
    owner: true,
    desktopHost: true,
    needs: ["devices.client_key_settings"],
  },
  {
    id: "model-api-keys",
    title: "Model API keys",
    section: "client-keys",
    words: "openai compatible model api key client endpoint bearer token मॉडल एपीआई कुंजी",
    owner: true,
    desktopHost: true,
    needs: ["devices.client_key_settings"],
  },
  {
    id: "backups",
    title: "Backups",
    section: "data",
    words: "backup restore recovery snapshot daily copies rollback बैकअप पुनर्स्थापना रिकवरी",
    owner: true,
    needs: ["system.backup", "backups.list"],
  },
  {
    id: "export-workspace",
    title: "Take one workspace with you",
    section: "data",
    words: "transfer export move download file निर्यात",
    owner: true,
    needs: exportWorkspaceOps,
  },
  {
    id: "import-workspace",
    title: "Bring in a workspace",
    section: "data",
    words: "transfer move upload file workspace कार्यक्षेत्र",
    aliases: ["import", "आयात"],
    owner: true,
    needs: importWorkspaceOps,
  },
  {
    id: "instance-transfer",
    title: "Transfer agents between servers",
    section: "data",
    words: "zip copy agents server migration एजेंट सर्वर आयात निर्यात",
    aliases: ["transfer", "transfers", "ट्रांसफ़र", "ट्रांसफर", "स्थानांतरण"],
    owner: true,
    needs: instanceTransferOps,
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
