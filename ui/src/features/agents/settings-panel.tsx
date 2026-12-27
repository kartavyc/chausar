import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { AgentAbout } from "./agent";
import { agentName } from "./names";

export default function AgentSettingsPanel({ id }: PanelProps) {
  const owner = useOwner() === true;
  const agent = useOp("agents.get", { id }, { enabled: owner });
  const a = agent.error ? undefined : agent.data;
  return (
    <Panel
      title={t("Agent settings")}
      tabTitle={owner && a ? agentName(a) + " · " + t("Agent settings") : null}
      openAs={owner && a ? "/agents/" + encodeURIComponent(id) : undefined}
    >
      {owner && <Load query={agent}>{(a) => <AgentAbout a={a} />}</Load>}
    </Panel>
  );
}
