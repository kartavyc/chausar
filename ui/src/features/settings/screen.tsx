import { type ComponentType, createElement, useLayoutEffect, useRef } from "react";
import { useCurrentServer, useOp, useOperations } from "@/engine";
import { servers } from "@/engine/servers";
import { serverLabel } from "@/shell/server-choice";
import { t } from "@/i18n";
import { Button, Page, Waiting, useStore } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useNarrow } from "@/shell/layout";
import { go, usePlace } from "@/shell/router";
import { useHostDraft, useCan, useOwner } from "@/shell/role";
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
import { settingsPages, type Section } from "./sections";
import { SettingsNavigation } from "./settings-navigation";
import { ThisDevice } from "./this-device";
import { Watching } from "./watching";
import { WorkspaceSettings } from "./workspace";
import { FindSetting, focusSection } from "./find-setting";
import { useSettingsAccess } from "./target";
import { BrowserVault } from "./browser-vault";
import { useBrowserVaultAccess } from "./browser-vault-access";
import { BrowserLanguage } from "./browser-language";
import { TeamAdmin } from "./team-admin";
import { TeamAudit } from "./team-audit";
import { TeamIntegrationPolicy } from "./team-integration-policy";
import { IntegrationInventory } from "./integration-inventory";
import { GoogleApps } from "./google-apps";
import { ClientKeys } from "./client-keys";
import { CalendarReminderSettings } from "@/features/calendar/reminders";

const bodies: Record<Section, ComponentType> = {
  "this-device": ThisDevice,
  shortcuts: Shortcuts,
  workspace: WorkspaceSettings,
  account: Account,
  ai: Ai,
  usage: Usage,
  billing: Billing,
  "ai-recipients": AiRecipients,
  privacy: Privacy,
  vault: BrowserVault,
  devices: Devices,
  "team-integration-policy": TeamIntegrationPolicy,
  "team-admin": TeamAdmin,
  "team-audit": TeamAudit,
  routines: RoutineSettings,
  "calendar-reminders": CalendarReminderSettings,
  watching: Watching,
  "google-apps": GoogleApps,
  "integration-inventory": IntegrationInventory,
  data: Data,
  computer: ComputerSettings,
  browser: () => (
    <>
      <BrowserLanguage />
      <Profiles settings />
    </>
  ),
  servers: Servers,
  "client-keys": ClientKeys,
  provisioning: ServerProvisioning,
};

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
  const can = useCan();
  const mayProvision = useServerProvisioningAccess();
  const mayUseVault = useBrowserVaultAccess();
  const keepSetup = useHostDraft() && params.section === "devices";
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const desktopHost = !!host && host.url === server.url && host.token === server.token;
  const desktopApp = host?.platform === "desktop";
  const several = useStore(servers, (saved) => saved.servers.length > 1);
  const connection = desktopApp && (several || !desktopHost) && (
    <p className="truncate text-sm text-fg2" title={serverLabel(server)}>
      {t("Current server")} · <bdi>{server.login ? serverLabel(server) : t(server.name)}</bdi>
    </p>
  );
  const account = useOp(
    "account.status",
    {},
    {
      enabled: owner === true && !!ops?.has("account.status") && desktopApp,
      topics: ["account", "account_sessions"],
    },
  );
  const accountPasskeys = desktopApp && Boolean(account.data?.can_configure);
  const here = settingsPages({
    has: (op) => !!ops?.has(op),
    can,
    owner,
    keepSetup,
    desktopHost,
    desktopApp,
    accountPasskeys,
    mayProvision,
    mayUseVault,
  });
  const { ready, rows, places } = useSettingsAccess();
  const { query } = usePlace();
  const requested = query.getAll("show");
  const destination = here.find((p) => p.id === params.section);
  const section = useRef<HTMLDivElement>(null);
  const wholePage = requested.length === 0 ? destination?.id : undefined;
  useLayoutEffect(() => {
    // The scroll pane survives changes between sections. Start at the new
    // controls, leaving row links to focus their more specific target.
    if (!wholePage || new URLSearchParams(window.location.search).has("panel")) return;
    // Sidebar links are a keyboard sequence. Keep Tab on that sequence,
    // even when the new section was loaded asynchronously.
    if (document.activeElement?.closest('nav[data-window-chrome] a[aria-current="page"]')) {
      section.current?.closest("#page-scroll")?.scrollTo(0, 0);
      return;
    }
    focusSection(section.current);
  }, [wholePage]);
  if (requested.length && !ready)
    return (
      <Page title={t("Settings")}>
        <Waiting />
      </Page>
    );
  const blocked =
    requested.length > 0 &&
    (requested.length !== 1 || !rows.some((r) => r.id === requested[0] && r.section === destination?.id));
  const index = !params.section && !blocked;
  const part = blocked ? undefined : destination;
  const current = index && !narrow ? here.find((p) => p.id === "this-device") : part;
  const unavailable = (blocked || (ready && params.section && !destination)) && (
    <p role="alert" className="mb-3 rounded-md bg-hover p-3 text-fg2">
      {t("This setting is unavailable here. Search for another setting.")}
    </p>
  );
  const navigation = (
    <nav aria-label={t("Settings")} className={narrow ? undefined : "-ml-2"}>
      <div className={narrow ? undefined : "sticky top-0 max-h-[calc(100dvh-8rem)] overflow-y-auto p-1"}>
        {!narrow && connection && <div className="mb-2 px-1">{connection}</div>}
        <FindSetting parts={here} rows={rows} places={places}>
          <SettingsNavigation parts={here} current={current} places={places} />
        </FindSetting>
      </div>
    </nav>
  );
  // Keep the form at the same position in the tree when a window narrows.
  // Replacing the page here discards unfinished edits and validation errors.
  return (
    <Page
      title={narrow && part ? t(part.title) : t("Settings")}
      width={narrow ? "reading" : "wide"}
      tools={narrow && connection}
      up={narrow && part ? { to: "/settings", label: t("Settings") } : undefined}
    >
      <div className={narrow ? undefined : "grid grid-cols-[14rem_minmax(0,1fr)] gap-7"}>
        {!narrow && navigation}
        <div
          ref={section}
          id="settings-section"
          tabIndex={wholePage ? -1 : undefined}
          role={wholePage ? "group" : undefined}
          aria-label={wholePage && part ? t(part.title) : undefined}
          className={narrow ? undefined : "min-w-0 max-w-[41rem]"}
        >
          {unavailable}
          {index ? (
            <ThisDevice navigation={narrow ? navigation : undefined} />
          ) : part ? (
            createElement(bodies[part.id])
          ) : (
            narrow && navigation
          )}
        </div>
      </div>
    </Page>
  );
}
