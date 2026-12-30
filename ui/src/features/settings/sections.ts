import type { OpName } from "@/engine";
import { reminderOps } from "@/features/calendar/reminders";
import type { SettingsPage } from "./settings-navigation";
import { connectionOps } from "./places";

/** `owner`: only the owner's device sees it; everything in it is the owner's to do. */
type Part = SettingsPage & {
  /** What else people call a whole page, for search. */
  words?: string;
  needs?: readonly OpName[];
  owner?: boolean;
  desktopHost?: boolean;
  aliases?: readonly string[];
};
const parts = [
  {
    id: "this-device",
    group: "general",
    title: "This device",
    words: "appearance theme look writing chat local device डिवाइस",
    aliases: ["desktop", "डेस्कटॉप"],
  },
  {
    id: "shortcuts",
    group: "general",
    title: "Shortcuts",
    words: "keyboard hotkeys keybindings keys कीबोर्ड शॉर्टकट",
  },
  {
    id: "workspace",
    group: "general",
    title: "Workspace",
    words: "business company व्यवसाय कंपनी",
    aliases: ["general", "सामान्य"],
  },
  {
    id: "account",
    group: "general",
    title: "Email account",
    words: "email sign in login delete account resend turnstile security ईमेल खाता साइन इन सुरक्षा",
    needs: ["account.status"],
    owner: true,
  },
  {
    id: "ai",
    group: "ai",
    title: "AI",
    words: "model API key local server llm मॉडल",
    aliases: ["provider", "providers", "AI providers", "प्रदाता", "एआई प्रदाता"],
    needs: ["providers.list"],
  },
  {
    id: "usage",
    group: "ai",
    title: "AI usage",
    words: "costs spend tokens csv खर्च टोकन",
    needs: ["usage.summary"],
    owner: true,
  },
  {
    id: "billing",
    group: "ai",
    title: "Plans and credits",
    words: "billing subscription credits plan payment wallet बिलिंग क्रेडिट योजना",
    needs: ["billing.connection"],
    owner: true,
  },
  {
    id: "ai-recipients",
    group: "ai",
    title: "Who receives AI work",
    words:
      "privacy recipients consent accounts backups check-ins memory reviews approval गोपनीयता खाते सहमति समीक्षा",
    needs: ["providers.list"],
    owner: true,
  },
  {
    id: "privacy",
    group: "access",
    title: "Privacy",
    words: "previews trusted sites erasure diagnostics data गोपनीयता",
  },
  {
    id: "vault",
    group: "access",
    title: "Saved sign-ins and contacts",
    words: "browser passwords logins contact profiles csv saved sign-ins पासवर्ड संपर्क प्रोफ़ाइल सहेजे गए साइन-इन",
    aliases: ["vault", "तिजोरी", "वॉल्ट", "passwords", "पासवर्ड"],
    needs: ["browser.profiles"],
    owner: true,
    desktopHost: true,
  },
  {
    id: "devices",
    group: "access",
    title: "Phones and computers",
    words: "pair phone computer team डिवाइस फ़ोन कंप्यूटर",
    needs: ["devices.list"],
    owner: true,
  },
  {
    id: "team-integration-policy",
    group: "access",
    title: "Team integration settings",
    words: "personal integrations tool servers mcp plugins policy team निजी एकीकरण नीति",
    needs: ["devices.team_integration_policy", "devices.set_team_integration_policy"],
    owner: true,
  },
  {
    id: "team-admin",
    group: "access",
    title: "Team admin",
    words: "team admin delegate access history audit reader agent limits टीम एडमिन पहुँच इतिहास ऑडिट",
    needs: ["team_access.history"],
  },
  {
    id: "team-audit",
    group: "access",
    title: "Team audit log",
    words: "organization admin activity actions download export JSONL टीम ऑडिट गतिविधि डाउनलोड",
    needs: ["audit.team_export", "audit.team_scope"],
  },
  {
    id: "routines",
    group: "business",
    title: "Routines",
    words: "schedule recurring automation cron दिनचर्या शेड्यूल रूटीन नियमित काम",
    needs: ["routines.list"],
    owner: true,
  },
  {
    id: "calendar-reminders",
    group: "business",
    title: "Private meeting reminders",
    words: "calendar google outlook meetings schedule alerts कैलेंडर बैठक याद दिलाएँ रिमाइंडर",
    needs: reminderOps,
    owner: true,
  },
  {
    id: "watching",
    group: "business",
    title: "Watching",
    words: "monitor track restock competitor page alerts निगरानी स्टॉक",
    needs: ["watches.list"],
  },
  {
    id: "google-apps",
    group: "business",
    title: "Google apps",
    words: "gmail calendar sheets permissions accounts grants disconnect गूगल कैलेंडर अनुमति खाता",
    aliases: ["gmail", "गूगल ऐप", "गूगल ऐप्स"],
    needs: ["connections.list", ...connectionOps],
    owner: true,
  },
  {
    id: "integration-inventory",
    group: "business",
    title: "Integration inventory",
    words: "integrations connections apps mcp tool servers count team providers एकीकरण गिनती प्रदाता",
    needs: ["connections.inventory"],
    owner: true,
  },
  {
    id: "data",
    group: "data",
    title: "Backup and data",
    words: "backup logs diagnostics बैकअप लॉग",
    needs: ["system.backup"],
  },
  {
    id: "computer",
    group: "advanced",
    title: "Computer control",
    words: "remote desktop screen control apps permissions accessibility डेस्कटॉप कंप्यूटर नियंत्रण अनुमति",
    needs: ["computer.status"],
    owner: true,
  },
  {
    id: "browser",
    group: "advanced",
    title: "Browser profiles",
    words: "cookies sign-ins logins कुकी साइन इन ब्राउज़र ब्राउजर प्रोफाइल प्रोफ़ाइल",
    aliases: ["browser profiles", "ब्राउज़र प्रोफ़ाइल", "ब्राउजर प्रोफाइल"],
    needs: ["browser.profiles"],
    owner: true,
  },
  {
    id: "servers",
    group: "advanced",
    title: "Servers",
    words: "remote worker deploy सर्वर",
    needs: ["servers.list"],
    owner: true,
  },
  {
    id: "client-keys",
    group: "advanced",
    title: "MCP and model API keys",
    words: "mcp model api keys openai bearer token local scripts rate limit एमसीपी मॉडल एपीआई कुंजी",
    needs: ["devices.client_key_settings"],
    owner: true,
    desktopHost: true,
  },
  {
    id: "provisioning",
    group: "advanced",
    title: "New workspace defaults and limits",
    words:
      "server currency time zone language verified email accounts capacity default मुद्रा समय भाषा सत्यापित ईमेल खाता सीमा",
  },
] as const satisfies readonly Part[];

const browsingMemoryOps = [
  "settings.get",
  "settings.set",
  "browser.history",
  "browser.steps",
  "browser.snapshot",
] as const;

export type Section = (typeof parts)[number]["id"];
type SectionPage = Part & { id: Section };

type Access = {
  has: (op: OpName) => boolean;
  can: (op: OpName) => boolean;
  owner?: boolean;
  keepSetup: boolean;
  desktopHost: boolean;
  desktopApp: boolean;
  accountPasskeys: boolean;
  mayProvision: boolean;
  mayUseVault: boolean;
};

/** Browsing, search and direct links must agree on which sections can open. */
export function settingsPages(access: Access): SectionPage[] {
  const pages: readonly SectionPage[] = parts;
  return pages
    .filter((p) => {
      // A local reconnect keeps an in-progress team setup mounted.
      const keeping = access.keepSetup && p.id === "devices";
      return (
        (!p.owner || access.owner || keeping) &&
        (!p.desktopHost || access.desktopHost) &&
        (p.id !== "provisioning" || access.mayProvision) &&
        (p.id !== "vault" || access.mayUseVault) &&
        (!p.needs || p.needs.every((op) => access.has(op) && (keeping || access.can(op))))
      );
    })
    .map((p) => {
      if (p.id === "browser" && browsingMemoryOps.every((op) => access.has(op) && access.can(op))) {
        return { ...p, words: p.words + " browsing memory history खोली गई साइटें याद रखें ब्राउज़र मेमोरी" };
      }
      if (p.id !== "account" || !access.desktopApp) return p;
      const extra = access.accountPasskeys
        ? " organization sso passkeys passkey संगठन पासकी"
        : " organization sso संगठन";
      return { ...p, words: (p.words ?? "") + extra };
    });
}
