import { t } from "@/i18n";
import { Button, Empty, Facts, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { go } from "@/shell/router";
import { Face, useAgents } from "./use-agents";
import { about, autonomy } from "./words";
import { agentName } from "./names";

export default function AgentPanel({ id }: PanelProps) {
  const { byId, query } = useAgents();
  const a = byId.get(id);
  return (
    <Panel
      tabTitle={a && !query.error ? agentName(a) : null}
      title={a ? agentName(a) : t("Agent")}
      openAs={`/agents/${id}`}
      lead={a && <Face agent={a} size={24} />}
    >
      {a ? (
        <>
          <p className="mb-5 text-fg2">{about(a)}</p>
          <Facts
            rows={[
              [t("Job"), a.role],
              [t("On its own"), a.autonomy && t(autonomy[a.autonomy].title)],
              [t("Model"), a.required_ai?.model ?? a.model],
            ]}
          />
          <Button className="mt-6" onClick={() => go(`/chat/new?with=${a.id}`)}>
            {t("Message {name}", { name: agentName(a) })}
          </Button>
        </>
      ) : query.data ? (
        <Empty title={t("This agent is no longer here")} />
      ) : (
        <Waiting />
      )}
    </Panel>
  );
}
