import { type ComponentType, useMemo } from "react";
import { type OpName, useCurrentServer, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, List, Page, Row, Waiting, cx } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useNarrow } from "@/shell/layout";
import { Link, go, usePlace } from "@/shell/router";
import { useHostDraft, useOwner } from "@/shell/role";
import { Account } from "@/features/account/account";
import { useSettingsComputer } from "@/features/agents/open-computer";
import { Profiles } from "@/features/browser/profiles";
import ComputerSettings from "@/features/computer/screen";
import { RoutineSettings } from "@/features/routines/settings";
import { Ai } from "./ai";
import { Billing } from "@/features/billing/screen";
import { Usage } from "./usage";
import { Data } from "./data";
import { Devices } from "./devices";
import { Servers } from "./servers";
import { Shortcuts } from "./shortcuts";
import { Privacy } from "./privacy";
import { ThisDevice } from "./this-device";
import { Watching } from "./watching";
import { WorkspaceSettings } from "./workspace";
import { FindSetting } from "./find-setting";
import { useSettingsAccess } from "./target";
import { BrowserLanguage } from "./browser-language";
import { TeamIntegrationPolicy } from "./team-integration-policy";
import { IntegrationInventory } from "./integration-inventory";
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
    words: "providers model API key local server मॉडल",
    needs: "providers.list",
    Body: Ai,
  },
  { id: "usage", title: "AI usage", needs: "usage.summary", owner: true, Body: Usage },
  { id: "billing", title: "Plans and credits", needs: "billing.connection", owner: true, Body: Billing },
  {
    id: "routines",
    title: "Routines",
    words: "schedule recurring automation दिनचर्या",
    needs: "routines.list",
    owner: true,
    Body: RoutineSettings,
  },
  {
    id: "calendar-reminders",
    title: "Private meeting reminders",
    needs: "calendar.private_reminders",
    owner: true,
    Body: CalendarReminderSettings,
  },
  { id: "workspace", title: "Workspace", words: "general सामान्य", Body: WorkspaceSettings },
  {
    id: "integration-inventory",
    title: "Integration inventory",
    needs: "connections.inventory",
    owner: true,
    Body: IntegrationInventory,
  },
  {
    id: "team-integration-policy",
    title: "Team integration settings",
    needs: "devices.team_integration_policy",
    owner: true,
    Body: TeamIntegrationPolicy,
  },
  { id: "account", title: "Email account", needs: "account.status", owner: true, Body: Account },
  { id: "this-device", title: "This device", Body: ThisDevice },
  { id: "privacy", title: "Privacy", Body: Privacy },
  {
    id: "computer",
    title: "Computer control",
    words: "remote desktop screen डेस्कटॉप",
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
  { id: "watching", title: "Watching", needs: "watches.list", Body: Watching },
  { id: "devices", title: "Phones and computers", needs: "devices.list", owner: true, Body: Devices },
  {
    id: "client-keys",
    title: "MCP and model API keys",
    needs: "devices.client_key_settings",
    owner: true,
    desktopHost: true,
    Body: ClientKeys,
  },
  { id: "data", title: "Backup and data", needs: "system.backup", Body: Data },
  { id: "servers", title: "Servers", needs: "servers.list", owner: true, Body: Servers },
  { id: "shortcuts", title: "Shortcuts", Body: Shortcuts },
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
  const keepSetup = useHostDraft() && params.section === "devices";
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const desktopHost = !!host && host.url === server.url && host.token === server.token;
  const here = useMemo(
    () =>
      parts.filter(
        (p) =>
          (!p.needs || ops?.has(p.needs)) &&
          (!p.owner || owner || (keepSetup && p.id === "devices")) &&
          (!p.desktopHost || desktopHost),
      ),
    [ops, owner, keepSetup, desktopHost],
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
  if (narrow)
    return part ? (
      <Page title={t(part.title)} up={{ to: "/settings", label: t("Settings") }}>
        <part.Body />
      </Page>
    ) : (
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
  return (
    <Page title={t("Settings")} width="wide">
      <div className="grid grid-cols-[12rem_minmax(0,1fr)] gap-9">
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
        <div className="min-w-0 max-w-[41rem]">
          {unavailable}
          {part && <part.Body />}
        </div>
      </div>
    </Page>
  );
}
