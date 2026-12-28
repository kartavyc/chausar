import { useState } from "react";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Segmented, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useRole } from "@/shell/role";
import { AgentAbout } from "./agent";
import { memberNoticeAgent, useMemberNoticeAccess } from "./member-notice-access";
import { MemberNotificationLevel } from "./member-notification-level";
import { agentName } from "./names";
import { AgentNotifications } from "./notification-level";
import { AgentPreferences } from "./preferences";

export default function AgentSettingsPanel({ id }: PanelProps) {
  const role = useRole();
  const owner = role === "owner";
  const personal = useMemberNoticeAccess()(id);
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const [tab, setTab] = useState<"about" | "preferences" | "notifications">("about");
  const agent = useOp(
    "agents.get",
    { id },
    { enabled: owner || personal, topics: ["devices", "workspaces"] },
  );
  const a = (owner || personal) && !agent.error ? agent.data : undefined;
  const unavailable =
    role &&
    !owner &&
    (!personal || (a && (a.id !== id || a.workspace_id !== workspace || !memberNoticeAgent(a))));
  const key = JSON.stringify([server.id, server.url, workspace, id]);
  return (
    <Panel
      title={t("Agent settings")}
      tabTitle={a && !unavailable ? agentName(a) + " · " + t("Agent settings") : null}
      openAs={
        owner && a
          ? "/agents/" + encodeURIComponent(id) + (tab === "about" ? "" : "?tab=preferences")
          : undefined
      }
    >
      {unavailable ? (
        <p className="text-sm text-fg2">{t("Agent settings are unavailable here.")}</p>
      ) : !role ? (
        <Waiting rows={2} />
      ) : agent.error ? (
        <ErrorNote error={agent.error} onRetry={() => void agent.refetch()} />
      ) : !a ? (
        <Waiting rows={2} />
      ) : personal ? (
        <MemberNotificationLevel key={key} id={id} workspace={workspace} />
      ) : (
        <>
          <div className="mb-4">
            <Segmented
              label={t("Show")}
              value={tab}
              onChange={setTab}
              options={[
                { value: "about", label: t("About") },
                { value: "preferences", label: t("Preferences") },
                { value: "notifications", label: t("Notifications") },
              ]}
            />
          </div>
          {tab === "notifications" ? (
            <AgentNotifications agent={a} />
          ) : tab === "preferences" ? (
            <AgentPreferences key={key} agent={a} showNotifications={false} />
          ) : (
            <AgentAbout key={key} a={a} />
          )}
        </>
      )}
    </Panel>
  );
}
