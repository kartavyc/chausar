import { type ComponentType, useMemo } from "react";
import { type OpName, useCurrentServer, useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, List, Page, Row, Waiting, cx } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useNarrow } from "@/shell/layout";
import { Link, go, usePlace } from "@/shell/router";
import { useHostDraft, useMay, useOwner } from "@/shell/role";
import { Account } from "@/features/account/account";
import { useSettingsComputer } from "@/features/agents/open-computer";
import { Profiles } from "@/features/browser/profiles";
import ComputerSettings from "@/features/computer/screen";
import { RoutineSettings } from "@/features/routines/settings";
import { Ai } from "./ai";
import { AiRecipients } from "./ai-recipients";
import { Billing } from "@/features/billing/screen";
import { Usage } from "./usage";
import { Data } from "./data";
import { Devices } from "./devices";
import { Servers } from "./servers";
import { ServerProvisioning, useServerProvisioningAccess } from "./server-provisioning";
import { Shortcuts } from "./shortcuts";
import { Privacy } from "./privacy";
import { ThisDevice } from "./this-device";
import { Watching } from "./watching";
import { WorkspaceSettings } from "./workspace";
import { FindSetting } from "./find-setting";
import { useSettingsAccess } from "./target";
import { BrowserLanguage } from "./browser-language";
import { TeamAudit } from "./team-audit";
import { TeamIntegrationPolicy } from "./team-integration-policy";
import { IntegrationInventory } from "./integration-inventory";
import { GoogleApps } from "./google-apps";
import { ClientKeys } from "./client-keys";
import { CalendarReminderSettings } from "@/features/calendar/reminders";

/** `owner`: only the owner's device sees it; everything in it is the owner's to do. */
type Part = {
  id: string;
  title: string;
  /** What else people call a whole page, for search. */
  words?: string;
  needs?: OpName;
  owner?: boolean;
  desktopHost?: boolean;
  Body: ComponentType;
};
const parts: Part[] = [
  {
    id: "ai",
    title: "AI",
    words: "providers model API key local server llm मॉडल",
    needs: "providers.list",
    Body: Ai,
  },
  {
    id: "ai-recipients",
    title: "Who receives AI work",
    words:
      "privacy recipients consent accounts backups check-ins memory reviews approval गोपनीयता खाते सहमति समीक्षा",
    needs: "providers.list",
    owner: true,
    Body: AiRecipients,
  },
  {
    id: "usage",
    title: "AI usage",
    words: "costs spend tokens csv खर्च टोकन",
    needs: "usage.summary",
    owner: true,
    Body: Usage,
  },
  {
    id: "billing",
    title: "Plans and credits",
    words: "billing subscription credits plan payment wallet बिलिंग क्रेडिट योजना",
    needs: "billing.connection",
    owner: true,
    Body: Billing,
  },
  {
    id: "routines",
    title: "Routines",
    words: "schedule recurring automation cron दिनचर्या",
    needs: "routines.list",
    owner: true,
    Body: RoutineSettings,
  },
  {
    id: "calendar-reminders",
    title: "Private meeting reminders",
    words: "calendar google outlook meetings schedule alerts कैलेंडर बैठक याद",
    needs: "calendar.private_reminders",
    owner: true,
    Body: CalendarReminderSettings,
  },
  { id: "workspace", title: "Workspace", words: "general सामान्य", Body: WorkspaceSettings },
  {
    id: "google-apps",
    title: "Google apps",
    words: "gmail calendar sheets permissions accounts grants disconnect गूगल कैलेंडर अनुमति खाता",
    needs: "connections.list",
    owner: true,
    Body: GoogleApps,
  },
  {
    id: "integration-inventory",
    title: "Integration inventory",
    words: "integrations connections apps mcp tool servers count team providers एकीकरण गिनती प्रदाता",
    needs: "connections.inventory",
    owner: true,
    Body: IntegrationInventory,
  },
  {
    id: "team-audit",
    title: "Team audit log",
    words: "organization admin activity actions download export JSONL टीम ऑडिट गतिविधि डाउनलोड",
    needs: "audit.team_export",
    Body: TeamAudit,
  },
  {
    id: "team-integration-policy",
    title: "Team integration settings",
    words: "personal integrations tool servers mcp plugins policy team निजी एकीकरण नीति",
    needs: "devices.team_integration_policy",
    owner: true,
    Body: TeamIntegrationPolicy,
  },
  {
    id: "account",
    title: "Email account",
    words: "email sign in login delete account resend turnstile security ईमेल खाता साइन इन सुरक्षा",
    needs: "account.status",
    owner: true,
    Body: Account,
  },
  {
    id: "this-device",
    title: "This device",
    words: "appearance theme look writing chat local device डिवाइस",
    Body: ThisDevice,
  },
  {
    id: "privacy",
    title: "Privacy",
    words: "previews trusted sites erasure diagnostics data गोपनीयता",
    Body: Privacy,
  },
  {
    id: "computer",
    title: "Computer control",
    words: "remote desktop screen control apps permissions accessibility डेस्कटॉप कंप्यूटर नियंत्रण अनुमति",
    needs: "computer.status",
    owner: true,
    Body: ComputerSettings,
  },
  {
    id: "browser",
    title: "Browser profiles",
    words: "cookies sign-ins logins कुकी साइन इन",
    needs: "browser.profiles",
    owner: true,
    Body: () => (
      <>
        <BrowserLanguage />
        <Profiles settings />
      </>
    ),
  },
  {
    id: "watching",
    title: "Watching",
    words: "monitor track restock competitor page alerts निगरानी स्टॉक",
    needs: "watches.list",
    Body: Watching,
  },
  {
    id: "devices",
    title: "Phones and computers",
    words: "members people pair phone computer roles team scim directory डिवाइस सदस्य फ़ोन",
    needs: "devices.list",
    owner: true,
    Body: Devices,
  },
  {
    id: "client-keys",
    title: "MCP and model API keys",
    words: "mcp model api keys openai bearer token local scripts rate limit एमसीपी मॉडल एपीआई कुंजी",
    needs: "devices.client_key_settings",
    owner: true,
    desktopHost: true,
    Body: ClientKeys,
  },
  {
    id: "data",
    title: "Backup and data",
    words: "backup restore export import transfer logs diagnostics बैकअप निर्यात आयात लॉग",
    needs: "system.backup",
    Body: Data,
  },
  {
    id: "servers",
    title: "Servers",
    words: "remote worker deploy storage agent limit labs experiments background reviews सर्वर",
    needs: "servers.list",
    owner: true,
    Body: Servers,
  },
  {
    id: "provisioning",
    title: "New workspace defaults and limits",
    words:
      "server currency time zone language verified email accounts capacity default मुद्रा समय भाषा सत्यापित ईमेल खाता सीमा",
    Body: ServerProvisioning,
  },
  {
    id: "shortcuts",
    title: "Shortcuts",
    words: "keyboard hotkeys keybindings keys कीबोर्ड शॉर्टकट",
    Body: Shortcuts,
  },
];

export default function SettingsScreen(props: ScreenProps) {
  if (!useSettingsComputer())
    return (
      <Page title={t("Settings")}>
        <p role="alert">{t("Choose a computer, then reopen Settings.")}</p>
        <Button className="mt-3" onClick={() => go("/", { replace: true })}>
          {t("Go to Home")}
        </Button>
      </Page>
    );
  return <CurrentSettings {...props} />;
}

function CurrentSettings({ params }: ScreenProps) {
  const narrow = useNarrow();
  const { data: ops } = useOperations();
  const owner = useOwner();
  const mayExportAudit = useMay("audit.team_export");
  const mayProvision = useServerProvisioningAccess();
  const keepSetup = useHostDraft() && params.section === "devices";
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const desktopHost = !!host && host.url === server.url && host.token === server.token;
  const desktopApp = host?.platform === "desktop";
  const account = useOp(
    "account.status",
    {},
    {
      enabled: owner === true && !!ops?.has("account.status") && desktopApp,
      topics: ["account", "account_sessions"],
    },
  );
  const accountPasskeys = desktopApp && Boolean(account.data?.can_configure);
  const here = useMemo(
    () =>
      parts
        .filter(
          (p) =>
            (!p.needs || ops?.has(p.needs)) &&
            (!p.owner || owner || (keepSetup && p.id === "devices")) &&
            (p.id !== "team-audit" || (mayExportAudit && ops?.has("audit.team_scope"))) &&
            (p.id !== "provisioning" || mayProvision) &&
            (!p.desktopHost || desktopHost),
        )
        .map((p) => {
          if (p.id !== "account" || !desktopApp) return p;
          const extra = accountPasskeys
            ? " organization sso passkeys passkey संगठन पासकी"
            : " organization sso संगठन";
          return { ...p, words: (p.words ?? "") + extra };
        }),
    [ops, owner, keepSetup, desktopHost, desktopApp, accountPasskeys, mayExportAudit, mayProvision],
  );
  const { ready, rows, places } = useSettingsAccess();
  const requested = usePlace().query.getAll("show");
  const destination = here.find((p) => p.id === params.section);
  if (requested.length && !ready)
    return (
      <Page title={t("Settings")}>
        <Waiting />
      </Page>
    );
  const blocked =
    requested.length > 0 &&
    (requested.length !== 1 || !rows.some((r) => r.id === requested[0] && r.section === destination?.id));
  const part = blocked ? undefined : (destination ?? (narrow ? undefined : here[0]));
  const unavailable = blocked && (
    <p role="alert" className="mb-3 rounded-md bg-hover p-3 text-fg2">
      {t("This setting is unavailable here. Search for another setting.")}
    </p>
  );
  if (narrow && !part)
    return (
      <Page title={t("Settings")}>
        {unavailable}
        <FindSetting parts={here} rows={rows} places={places}>
          <List>
            {here.map((p) => (
              <Row key={p.id} title={t(p.title)} to={`/settings/${p.id}`} />
            ))}
          </List>
        </FindSetting>
      </Page>
    );
  // Keep the form at the same position in the tree when a window narrows.
  // Replacing the page here discards unfinished edits and validation errors.
  return (
    <Page
      title={narrow && part ? t(part.title) : t("Settings")}
      width={narrow ? "reading" : "wide"}
      up={narrow ? { to: "/settings", label: t("Settings") } : undefined}
    >
      <div className={narrow ? undefined : "grid grid-cols-[12rem_minmax(0,1fr)] gap-9"}>
        {!narrow && (
          <nav aria-label={t("Settings")} className="-ml-2.5">
            <div className="sticky top-0 max-h-[calc(100dvh-9rem)] overflow-y-auto px-1 py-1">
              <FindSetting parts={here} rows={rows} places={places}>
                <ul className="flex flex-col gap-px">
                  {here.map((p) => (
                    <li key={p.id}>
                      <Link
                        to={`/settings/${p.id}`}
                        aria-current={p === part ? "page" : undefined}
                        className={cx(
                          "flex min-h-9 items-center rounded-lg px-3 py-1.5",
                          p === part
                            ? "bg-accent-soft text-accent-text font-semibold"
                            : "text-fg2 hover:bg-hover hover:text-fg",
                        )}
                      >
                        {t(p.title)}
                      </Link>
                    </li>
                  ))}
                </ul>
              </FindSetting>
            </div>
          </nav>
        )}
        <div className={narrow ? undefined : "min-w-0 max-w-[41rem]"}>
          {unavailable}
          {part && <part.Body />}
        </div>
      </div>
    </Page>
  );
}
