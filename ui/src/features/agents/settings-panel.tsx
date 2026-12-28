import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Segmented } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { AgentAbout } from "./agent";
import { agentName } from "./names";
import { AgentNotifications } from "./notification-level";
import { AgentPreferences } from "./preferences";

export default function AgentSettingsPanel({ id }: PanelProps) {
  const owner = useOwner() === true;
  const [tab, setTab] = useState<"about" | "preferences" | "notifications">("about");
  const agent = useOp("agents.get", { id }, { enabled: owner });
  const a = agent.error ? undefined : agent.data;
  return (
    <Panel
      title={t("Agent settings")}
      tabTitle={owner && a ? agentName(a) + " · " + t("Agent settings") : null}
      openAs={
        owner && a
          ? "/agents/" + encodeURIComponent(id) + (tab === "about" ? "" : "?tab=preferences")
          : undefined
      }
    >
      {owner && (
        <Load query={agent}>
          {(a) => {
            const key = a.workspace_id + "/" + a.id;
            return (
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
            );
          }}
        </Load>
      )}
    </Panel>
  );
}
