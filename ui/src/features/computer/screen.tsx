import { useState } from "react";
import { Hand, OctagonX, ShieldCheck, RefreshCw } from "lucide-react";
import { useAction, useCurrentServer, useHas, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { agentName, cleanName, cleanText } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { ClientActivity } from "./client-activity";
import { Activity, LastAction } from "./activity";
import { useAccess, useOpenApps } from "./access";
import { MacPermissions } from "./mac-permissions";
import { ComputerHost, useComputerSessions } from "./session";
import { WindowSharing } from "./view";
import { WindowHandoff } from "./handoff";
import { HandBackReaction } from "./hand-back-reaction";
import { StopShortcut } from "./shortcut";
import { RemoteMachines } from "./remote-machines";
import { useNarrow } from "@/shell/layout";
import { said } from "@/i18n/said";
import {
  Button,
  Empty,
  ErrorNote,
  Facts,
  List,
  Load,
  IconButton,
  Row,
  Section,
  SearchField,
  StateLabel,
  type StateWords,
  Status,
  Switch,
  Time,
} from "@/kit";

const words: StateWords = {
  idle: ["quiet", "Not in use"],
  agent: ["working", "An agent is in control"],
  person: ["needs", "Handed to you"],
  stopped: ["trouble", "Stopped"],
};

export default function ComputerSettings() {
  const sessions = useComputerSessions();
  const sharing = useHas("computer.view_request");
  return (
    <>
      {sharing ? (
        <Load query={sessions}>
          {(s) =>
            s.view_role === "host" ? (
              <LocalSettings />
            ) : (
              <>
                <WindowHandoff />
                <WindowSharing />
              </>
            )
          }
        </Load>
      ) : (
        <LocalSettings />
      )}
      <ClientActivity />
      <RemoteMachines />
    </>
  );
}

function LocalSettings() {
  const narrow = useNarrow();
  const server = useCurrentServer();
  const sessions = useComputerSessions();
  const sharing = useHas("computer.view_request");
  const status = useAccess(sharing ? sessions.refetch : undefined);
  const online = useStatus().state === "online" && !status.isError;
  const { byId } = useAgents();
  const refresh = { onError: () => void status.refetch() };
  const ws = useWorkspace();
  const elsewhere = sessions.data?.active.some((item) => item.workspace_id !== ws.id);
  const stop = useAction("computer.stop");
  const tray = useAction("computer.set_tray_names");
  const canName = useHas("computer.set_tray_names");
  const reset = useAction("computer.reset", { quiet: true });
  const take = useAction("computer.hand_over", { quiet: true });
  const back = useAction("computer.hand_back", { quiet: true });
  return (
    <>
      <div className="mb-6 flex items-center justify-between gap-2">
        <div className="min-w-0">
          {!narrow && <h2 className="text-xl font-semibold tracking-tight">{t("Computer control")}</h2>}
          <p className="mt-1 truncate text-sm text-fg2">
            {t(server.name)} · {ws.name}
          </p>
        </div>
        {status.data &&
          !elsewhere &&
          (status.data?.state === "stopped" ? (
            <Button
              busy={reset.isPending}
              onClick={() => reset.mutate({ expected_revision: status.data?.revision }, refresh)}
            >
              {t("Allow again")}
            </Button>
          ) : (
            <Button kind="danger" icon={OctagonX} busy={stop.isPending} onClick={() => stop.mutate({})}>
              {t("Stop now")}
            </Button>
          ))}
      </div>
      <WindowHandoff />
      <WindowSharing />
      {elsewhere && <ComputerHost />}
      <Load query={status}>
        {(s) => (
          <>
            <div className="mb-7 rounded-xl border border-line bg-inner p-4">
              <div className="flex flex-wrap items-center gap-3">
                {elsewhere && <span className="font-medium">{ws.name}</span>}
                {s.reading_window ? (
                  <span role="status">{t("Reading one window")}</span>
                ) : (
                  <StateLabel state={s.state} words={words} />
                )}
                {s.agent_id && (
                  <span className="break-words font-medium">
                    {agentName(byId.get(s.agent_id), { always: true })}
                  </span>
                )}
                {s.app && <span className="break-words text-fg2">{cleanName(s.app)}</span>}
                {s.state === "agent" && !s.reading_window && (
                  <Button
                    size="sm"
                    icon={Hand}
                    busy={take.isPending}
                    onClick={() =>
                      take.mutate({ reason: t("You took control."), expected_revision: s.revision }, refresh)
                    }
                  >
                    {t("Take control")}
                  </Button>
                )}
                {s.state === "person" && !s.shared && !elsewhere && (
                  <Button
                    size="sm"
                    icon={Hand}
                    busy={back.isPending}
                    onClick={() => back.mutate({ expected_revision: s.revision }, refresh)}
                  >
                    {t("Hand back")}
                  </Button>
                )}
                {s.state === "person" && s.agent_id && !s.shared && !elsewhere && (
                  <HandBackReaction
                    key={JSON.stringify([server.id, ws.id, s.agent_id, s.revision])}
                    workspace={ws.name}
                    note={s.reason}
                    disabled={!online || back.isPending}
                    onConfirm={() => back.mutate({ expected_revision: s.revision }, refresh)}
                  />
                )}
              </div>
              {s.state === "person" && back.error && <ErrorNote className="mt-2" error={back.error} />}
              {s.state === "agent" && take.error && <ErrorNote className="mt-2" error={take.error} />}
              {s.state === "stopped" && reset.error && <ErrorNote className="mt-2" error={reset.error} />}
              {(s.state === "person" || s.state === "agent") && (
                <>
                  {s.began_at != null && (
                    <p className="mt-2 text-sm text-fg2">
                      {t("Started")} <Time at={s.began_at} />
                    </p>
                  )}
                  <LastAction since={s.began_at} />
                </>
              )}
              {s.state === "person" && !s.shared && !elsewhere && (
                <p className="mt-2 text-sm text-fg2">
                  {t(
                    "Hand back lets Chausar use allowed apps again. It does not resend your request or restart a finished task.",
                  )}
                </p>
              )}
              {s.shared && (
                <p className="mt-2 text-fg2">
                  {t(
                    "A teammate or an unused invitation can open this workspace. Start computer tasks in an unshared workspace.",
                  )}
                </p>
              )}
              {s.state === "agent" && (
                <p className="mt-2 text-sm text-fg2">
                  {s.reading_window
                    ? t("Read-only access ends one minute after sending. Stop now ends it immediately.")
                    : t("Control ends after one minute without activity. App permissions stay in place.")}
                </p>
              )}
              {s.state === "idle" && !elsewhere && !s.shared && s.permissions.control && (
                <p className="mt-2 text-fg2">
                  {t(
                    "Choose the apps Chausar can use in this workspace. Start a task from Home or a direct chat.",
                  )}
                </p>
              )}
              {s.state === "stopped" && (
                <p className="mt-2 text-fg2">
                  {t("All computer tasks are blocked in this workspace until you allow them again.")}
                </p>
              )}
              {s.reason && (
                <div className="mt-3 rounded-lg border border-line p-3">
                  <p className="text-xs font-medium text-fg2">{t("Handover note")}</p>
                  <p className="mt-1 break-words">{cleanText(said(s.reason))}</p>
                </div>
              )}
              {s.stop_shortcut ? (
                <p className="mt-3 text-sm text-fg2">
                  {t("To stop at once from any app, press")}{" "}
                  <StopShortcut combo={s.stop_shortcut} platform={s.permissions.platform} />
                  {s.permissions.platform === "macos" && (
                    <span className="mt-1 block">
                      {t("Press Escape twice within one second to stop in every workspace.")}
                    </span>
                  )}
                </p>
              ) : s.permissions.guidance.some((g) => g.permission === "accessibility") ? (
                <p className="mt-3 text-sm text-mute">
                  {t("The stop shortcut needs the accessibility permission.")}
                </p>
              ) : null}
            </div>
            {canName &&
              typeof sessions.data?.tray_names === "boolean" &&
              window.__CHAUSAR__?.platform === "desktop" && (
                <Row
                  title={t("Show active agent names in the computer menu")}
                  sub={t(
                    "Anyone looking at the menu can see the name. Leave this off to show session numbers only.",
                  )}
                  meta={
                    <Switch
                      checked={sessions.data.tray_names}
                      disabled={tray.isPending}
                      label={t("Show active agent names in the computer menu")}
                      onChange={(enabled) => tray.mutate({ enabled })}
                    />
                  }
                />
              )}
            {!elsewhere && <ComputerHost />}
            {s.permissions.platform === "macos" ? (
              <MacPermissions
                key={JSON.stringify(["permissions", server.id, ws.id])}
                status={status}
                sessions={sharing ? sessions : undefined}
              />
            ) : (
              <Section
                title={t("Permissions")}
                aside={
                  <IconButton
                    label={t("Check permissions again")}
                    icon={RefreshCw}
                    disabled={status.isFetching}
                    onClick={() => void status.refetch()}
                  />
                }
              >
                <Facts
                  rows={[
                    [
                      t("Control apps"),
                      <Granted
                        key="c"
                        ok={s.permissions.control}
                        permission="accessibility"
                        guides={s.permissions.guidance}
                      />,
                    ],
                    [
                      t("See the screen"),
                      <Granted
                        key="s"
                        ok={s.permissions.screen}
                        permission="screen_recording"
                        guides={s.permissions.guidance}
                      />,
                    ],
                    [
                      t("This system"),
                      s.permissions.verified
                        ? platformName(s.permissions.platform)
                        : t("{platform}, not yet tested", { platform: platformName(s.permissions.platform) }),
                    ],
                  ]}
                />
                {s.permissions.guidance.length > 0 && <Guidance guides={s.permissions.guidance} />}
              </Section>
            )}
            <Apps
              saved={s.allowed_apps ?? {}}
              enabled={
                s.permissions.control || s.permissions.guidance.some((g) => g.permission === "accessibility")
              }
            />
            <Activity key={JSON.stringify([server.id, ws.id])} />
          </>
        )}
      </Load>
    </>
  );
}

type Guide = { permission: string; steps: string; settings_url?: string | null };

function Granted({ ok, permission, guides }: { ok: boolean; permission: string; guides: Guide[] }) {
  if (ok) return <Status tone="done">{t("Allowed")}</Status>;
  return (
    <Status tone="needs">
      {guides.some((g) => g.permission === permission) ? t("Not allowed yet") : t("Unavailable")}
    </Status>
  );
}
function Guidance({ guides }: { guides: Guide[] }) {
  return (
    <ul className="mt-4 space-y-4">
      {guides.map((g) => (
        <li key={g.permission} className="flex items-start gap-2.5">
          <ShieldCheck size={16} aria-hidden className="mt-0.5 shrink-0 text-wait" />
          <div className="min-w-0 flex-1">
            <p className="font-medium">
              {g.permission === "accessibility"
                ? t("Allow Chausar to control apps")
                : g.permission === "screen_recording"
                  ? t("Allow Chausar to see the screen")
                  : g.permission === "window"
                    ? t("Screen capture")
                    : t("Desktop session")}
            </p>
            <p className="mt-1 text-sm text-fg2">{said(g.steps)}</p>
          </div>
        </li>
      ))}
    </ul>
  );
}

function Apps({ saved, enabled }: { saved: Record<string, string>; enabled: boolean }) {
  const apps = useOpenApps(enabled);
  const openApps = enabled ? apps.data : undefined;
  const [query, find] = useState("");
  const matches = (name: string, key: string) =>
    (name + " " + key).toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
  const search = !!query || (openApps?.length ?? 0) + Object.keys(saved).length > 6;
  const allow = useAction("computer.allow_app");
  const closed = Object.entries(saved).filter(
    ([key, name]) => matches(name, key) && !openApps?.some((a) => a.key === key && !a.blocked),
  );

  return (
    <Section
      title={t("Apps agents may use")}
      aside={
        <IconButton
          label={t("Refresh open apps")}
          icon={RefreshCw}
          disabled={!enabled || apps.isFetching}
          onClick={() => void apps.refetch()}
        />
      }
    >
      {enabled && (
        <p className="mb-2 text-sm text-fg2">
          {t("Open an app and refresh this list to add it. Access stays on until you turn it off.")}
        </p>
      )}
      {search && (
        <SearchField value={query} onChange={find} placeholder={t("Find an app")} className="mb-2" />
      )}
      {query && openApps && !closed.length && !openApps.some((a) => matches(a.name, a.key)) && (
        <p className="py-2 text-fg2">{t("No matching apps")}</p>
      )}
      {closed.length > 0 && (
        <List>
          {closed.map(([key, name]) => (
            <Row
              key={key}
              title={name}
              sub={t("Saved access")}
              meta={
                <Switch
                  label={t("Allow {name}", { name })}
                  checked
                  disabled={allow.isPending}
                  onChange={() => allow.mutate({ app: key, name, allowed: false })}
                />
              }
            />
          ))}
        </List>
      )}
      {enabled && (
        <Load query={apps} empty={!query && <Empty title={t("No apps with open windows")} />}>
          {(list) => (
            <List>
              {list
                .filter((a) => matches(a.name, a.key))
                .map((a) => (
                  <Row
                    key={a.key + ":" + a.pid}
                    title={a.name}
                    sub={a.blocked ? t("Kept out: {why}", { why: said(a.blocked) }) : a.bundle_id}
                    meta={
                      a.blocked ? (
                        <Status tone="quiet">{t("Unavailable")}</Status>
                      ) : (
                        <Switch
                          label={t("Allow {name}", { name: a.name })}
                          checked={a.allowed}
                          disabled={allow.isPending}
                          onChange={(on) => allow.mutate({ app: a.key, name: a.name, allowed: on })}
                        />
                      )
                    }
                  />
                ))}
            </List>
          )}
        </Load>
      )}
    </Section>
  );
}

const platformName = (p: string) => ({ macos: "macOS", windows: "Windows", linux: "Linux" })[p] ?? p;
