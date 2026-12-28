import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Segmented } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { AgentAbout } from "./agent";
import { agentName } from "./names";
import { AgentPreferences } from "./preferences";

export default function AgentSettingsPanel({ id }: PanelProps) {
  const owner = useOwner() === true;
  const [tab, setTab] = useState<"about" | "preferences">("about");
  const agent = useOp("agents.get", { id }, { enabled: owner });
  const a = agent.error ? undefined : agent.data;
  return (
    <Panel
      title={t("Agent settings")}
      tabTitle={owner && a ? agentName(a) + " · " + t("Agent settings") : null}
      openAs={
        owner && a
          ? "/agents/" + encodeURIComponent(id) + (tab === "preferences" ? "?tab=preferences" : "")
          : undefined
      }
    >
      {owner && (
        <Load query={agent}>
          {(a) => (
            <>
              <div className="mb-4">
                <Segmented
                  label={t("Show")}
                  value={tab}
                  onChange={setTab}
                  options={[
                    { value: "about", label: t("About") },
                    { value: "preferences", label: t("Preferences") },
                  ]}
                />
              </div>
              {tab === "preferences" ? (
                <AgentPreferences key={a.workspace_id + "/" + a.id} agent={a} />
              ) : (
                <AgentAbout key={a.workspace_id + "/" + a.id} a={a} />
              )}
            </>
          )}
        </Load>
      )}
    </Panel>
  );
}
