import { History } from "lucide-react";
import { useState } from "react";
import type { Provider } from "@/contracts";
import { useMay } from "@/shell/role";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Spinner, Time } from "@/kit";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { recentAnswers } from "./chat-model-answers";

function Answers({ chat, list }: { chat: string; list: Provider[] }) {
  const { byId } = useAgents();
  const input = { conversation_id: chat, limit: 40 };
  const messages = useOp("messages.list", input);
  const runs = useOp("runs.list", input);
  const error = messages.error ?? runs.error;
  if (error)
    return (
      <ErrorNote
        error={error}
        onRetry={() => {
          void messages.refetch();
          void runs.refetch();
        }}
      />
    );
  if (!messages.data || !runs.data) return <Spinner label={t("Loading")} />;
  const answers = recentAnswers(chat, messages.data, runs.data);
  const name = (id: string) => list.find((p) => p.id === id)?.name ?? id;
  if (!answers.length)
    return <p className="text-sm text-fg2">{t("No recent completed replies with a recorded provider.")}</p>;
  return (
    <ol aria-label={t("Recent AI replies")} className="divide-y divide-line text-sm">
      {answers.map(({ run, provider, model, tried, returned }) => (
        <li key={run.id} className="py-2 wrap-anywhere">
          <div className="flex flex-wrap justify-between gap-1 text-xs text-fg2">
            <bdi>{agentName(byId.get(run.agent_id))}</bdi>
            <Time at={run.ended_at ?? run.updated_at} />
          </div>
          <p>
            <bdi>{[name(provider), model].filter(Boolean).join(" · ")}</bdi>
          </p>
          {tried.length > 0 && (
            <p className="text-fg2">
              {t("Backup reply after {names} could not answer.", { names: tried.map(name).join(" → ") })}
            </p>
          )}
          {returned && <p className="text-fg2">{t("This provider answered again after a backup reply.")}</p>}
        </li>
      ))}
    </ol>
  );
}

export function ModelHistory({ chat, list, work }: { chat: string; list: Provider[]; work?: boolean }) {
  const [open, show] = useState(false);
  const runs = useMay("runs.list");
  const messages = useMay("messages.list");
  const has = useHasAll(["messages.list", "runs.list"]);
  if (!has || !runs || !messages) return null;
  const label = t("Recent AI replies");
  const answers = open && <Answers chat={chat} list={list} />;
  if (work)
    return (
      <>
        <Button icon={History} size="sm" kind="ghost" onClick={() => show(true)}>
          {label}
        </Button>
        {open && (
          <Dialog open title={label} onOpenChange={show}>
            <p className="mb-2 text-sm text-fg2">
              {t("This work chat uses the AI assigned to the work. You can review its replies here.")}
            </p>
            {answers}
          </Dialog>
        )}
      </>
    );
  return (
    <section>
      <Button kind="ghost" size="sm" icon={History} aria-expanded={open} onClick={() => show(!open)}>
        {label}
      </Button>
      {answers}
    </section>
  );
}
