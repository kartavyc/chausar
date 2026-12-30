import { useLayoutEffect, useRef, useState } from "react";
import { type Agent, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Segmented, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { agentAccess, useRole } from "@/shell/role";
import { Link, go, usePlace, useQueryValue } from "@/shell/router";
import { useTableAccess } from "../records/table-access";
import { useAgentActions } from "./actions";
import { AgentAbout } from "./agent";
import { memberNoticeAgent, useMemberNoticeAccess } from "./member-notice-access";
import { MemberNotificationLevel } from "./member-notification-level";
import { agentName } from "./names";
import { AgentNotifications } from "./notification-level";
import { type AgentTab, profilePath, requestedTab } from "./settings-route";
import { AgentPreferences } from "./preferences";

export default function AgentSettingsPanel({ id }: PanelProps) {
  const role = useRole();
  const owner = role === "owner";
  const personal = useMemberNoticeAccess()(id);
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] }).data;
  const permitted =
    !!me &&
    (!me.workspaces || me.workspaces.includes(workspace)) &&
    (owner ? agentAccess(me, [id], "view") : personal);
  const manage = owner && permitted && agentAccess(me, [id], "manage");
  const { query } = usePlace();
  const [, clearRequest] = useQueryValue("agentTab");
  const request = requestedTab(query, id);
  const [tab, setTab] = useState<AgentTab>(request ?? "about");
  if (request && tab !== request) setTab(request);
  const tabs = useRef<HTMLDivElement>(null);
  const agent = useOp(
    "agents.get",
    { id },
    { enabled: permitted, topics: ["devices", "workspaces", "runs"] },
  );
  const a = permitted && !agent.error ? agent.data : undefined;
  const unavailable =
    (a && (a.id !== id || a.workspace_id !== workspace)) ||
    (role && (!permitted || (!owner && a && !memberNoticeAgent(a))));
  const key = JSON.stringify([server.id, server.url, workspace, me?.device_id, id]);
  const profile = profilePath(id);
  // Consume the request once. A retained panel must not steal the next agent's
  // selection, or switch back when an unrelated part of the URL changes.
  useLayoutEffect(() => {
    if (!request || !role || (!a && !unavailable && !agent.error)) return;
    if (owner && a && !unavailable) {
      tabs.current?.querySelector<HTMLElement>('[role="radio"][aria-checked="true"]')?.focus();
    }
    clearRequest(null);
  }, [request, role, a, unavailable, agent.error, owner, clearRequest]);
  return (
    <Panel
      title={t("Agent settings")}
      tabTitle={a && !unavailable ? agentName(a) + " · " + t("Agent settings") : null}
      openAs={manage && a && !unavailable && tab !== "manage" ? profilePath(id, tab) : undefined}
    >
      {unavailable ? (
        <p className="text-sm text-fg2">{t("Agent settings are unavailable here.")}</p>
      ) : !role ? (
        <Waiting rows={2} />
      ) : agent.error ? (
        <ErrorNote error={agent.error} onRetry={() => void agent.refetch()} />
      ) : !a ? (
        <Waiting rows={2} />
      ) : !owner ? (
        <MemberNotificationLevel key={key} id={id} workspace={workspace} />
      ) : (
        <>
          <div ref={tabs} className="mb-4 space-y-2">
            <p className="font-medium wrap-anywhere">
              <bdi>{agentName(a)}</bdi>
            </p>
            <Segmented
              label={t("Show")}
              value={tab}
              onChange={setTab}
              options={[
                { value: "about", label: t("About") },
                { value: "preferences", label: t("Preferences") },
                { value: "notifications", label: t("Notifications") },
                { value: "manage", label: t("Manage agent") },
              ]}
            />
          </div>
          {tab === "notifications" ? (
            <AgentNotifications key={key} agent={a} />
          ) : !manage ? (
            <p className="text-sm text-fg2">{t("Agent settings are unavailable here.")}</p>
          ) : tab === "preferences" ? (
            <AgentPreferences key={key} agent={a} showNotifications={false} />
          ) : tab === "manage" ? null : (
            <AgentAbout key={key} a={a} />
          )}
        </>
      )}
      {manage && !unavailable && tab === "manage" && (
        <Manage key={`manage:${key}`} agent={a} profile={profile} />
      )}
    </Panel>
  );
}

function Manage({ agent, profile }: { agent?: Agent; profile: string }) {
  const controls = useAgentActions(true);
  // The deletion event can reach the panel before the operation finishes.
  return (
    <>
      {agent && <ManageButtons agent={agent} profile={profile} controls={controls} />}
      {controls.panels}
    </>
  );
}

function ManageButtons({
  agent,
  profile,
  controls,
}: {
  agent: Agent;
  profile: string;
  controls: ReturnType<typeof useAgentActions>;
}) {
  const archiveTrigger = useRef<HTMLButtonElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const historyTrigger = useRef<HTMLButtonElement>(null);
  const tables = useTableAccess(agent.id);
  const visibility = controls.visibilityAction(agent);
  const archive = controls.archiveAction(agent, () => archiveTrigger, true);
  const history = controls.historyAction(agent, () => historyTrigger);
  const remove = controls.removalAction(agent, () => trigger, true);
  const link = "underline decoration-line-strong underline-offset-2 hover:text-fg";
  return (
    <>
      <ul className="space-y-3">
        <li>
          <Link className={link} to={profile + "?tab=may"}>
            {t("What it may do")}
          </Link>
        </li>
        <li>
          <Link className={link} to={profile + "?tab=knows"}>
            {t("What it knows")}
          </Link>
        </li>
        {tables && (
          <li>
            <Link className={link} to={profile + "?tab=tables"}>
              {t("Agent tables")}
            </Link>
          </li>
        )}
        <li>
          <Link className={link} to={profile + "?tab=details"}>
            {t("Folders it may use")}
          </Link>
        </li>
      </ul>
      <div className="mt-5 flex flex-wrap gap-2">
        {agent.state === "active" && !agent.hidden && controls.allowChat(agent.id) && (
          <Button onClick={() => go("/chat/new?with=" + encodeURIComponent(agent.id))}>
            {t("New chat")}
          </Button>
        )}
        {history && (
          <Button ref={historyTrigger} icon={history.icon} onClick={history.onSelect}>
            {history.label}
          </Button>
        )}
      </div>
      {(visibility || archive) && (
        <div className="mt-4 flex flex-wrap gap-2">
          {visibility && (
            <Button icon={visibility.icon} disabled={visibility.disabled} onClick={visibility.onSelect}>
              {visibility.label}
            </Button>
          )}
          {archive && (
            <Button
              ref={archiveTrigger}
              icon={archive.icon}
              disabled={archive.disabled}
              onClick={archive.onSelect}
            >
              {archive.label}
            </Button>
          )}
        </div>
      )}
      {remove && (
        <section className="mt-5 space-y-2 border-t border-line pt-4">
          <h3 className="font-medium">{t("Delete agent")}</h3>
          <p className="text-sm text-fg2">
            {t("Review private chats and memories before deleting. Shared chats and workspace files stay.")}
          </p>
          <Button ref={trigger} kind="danger" icon={remove.icon} onClick={remove.onSelect}>
            {remove.label}
          </Button>
        </section>
      )}
    </>
  );
}
