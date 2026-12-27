import { useEffect, useState, useRef } from "react";
import { Lightbulb, Users } from "lucide-react";
import type { Agent, TaskSuggestion, TaskSuggestionRequest } from "@/contracts";
import { asError, type EngineError, useCall } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { Face } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, cx, ErrorNote, SearchField } from "@/kit";
import { useMay } from "@/shell/role";

function summary(a: Agent) {
  return [cleanText(a.role), cleanText(a.description)].filter(Boolean).join(" · ");
}

type FinderProps = {
  team: Agent[];
  current?: string;
  draft: TaskSuggestionRequest;
  disabled: boolean;
  select: (agent: Agent) => void;
};

export function AgentFinder(props: FinderProps) {
  const { team, current, draft, disabled, select } = props;
  const [open, show] = useState(false);
  const [search, find] = useState("");
  const active = team.find((a) => a.id === current);
  const name = active && agentName(active);
  const match = search.trim().toLowerCase();
  const list = team.filter((a) => (agentName(a) + " " + summary(a)).toLowerCase().includes(match));
  const may = useMay("tasks.suggest");
  const ask = may && team.length > 1 && draft.title.trim();
  const choose = (a: Agent) => {
    show(false);
    find("");
    select(a);
  };
  if (!team.length) return <p className="text-sm text-mute">{t("No active agents on this team.")}</p>;
  return (
    <div className="min-w-0 space-y-2 text-sm">
      {active && (
        <p className="wrap-anywhere text-fg2">
          <span className="font-medium text-fg">{name}</span>
          {" · "}
          {active.activity === "idle"
            ? t("Available")
            : active.activity === "waiting"
              ? t("Waiting for input")
              : t("Busy")}
          {summary(active) && <span className="block">{summary(active)}</span>}
        </p>
      )}
      {team.length > 1 && (
        <div className="rounded-lg border border-line p-3">
          <Button size="sm" icon={Users} aria-expanded={open} onClick={() => show(!open)} disabled={disabled}>
            {open ? t("Hide team") : t("Compare agents")}
          </Button>
          {open && (
            <div className="mt-2 space-y-2">
              <SearchField
                value={search}
                placeholder={t("Search by name or expertise")}
                onChange={find}
                onKeyDown={(e) => {
                  if (e.key === "Enter") e.preventDefault();
                }}
              />
              <ul className="max-h-48 overflow-y-auto">
                {list.map((a) => (
                  <li key={a.id}>
                    <button
                      type="button"
                      className={cx(
                        "flex w-full items-start gap-2 rounded-md p-2 text-left hover:bg-inner",
                        a.id === current && "bg-accent-soft",
                      )}
                      disabled={disabled}
                      aria-pressed={a.id === current}
                      onClick={() => choose(a)}
                    >
                      <Face agent={a} size={26} />
                      <span className="min-w-0 flex-1 wrap-anywhere">
                        <strong className="font-medium">{agentName(a)}</strong>
                        <span className="ml-2 text-xs text-fg2">
                          {a.activity === "idle"
                            ? t("Available")
                            : a.activity === "waiting"
                              ? t("Waiting for input")
                              : t("Busy")}
                        </span>
                        {summary(a) && <span className="block text-fg2">{summary(a)}</span>}
                      </span>
                    </button>
                  </li>
                ))}
                {!list.length && <li className="p-2 text-mute">{t("No matching agents")}</li>}
              </ul>
            </div>
          )}
          {ask && (
            <Recommendation
              key={JSON.stringify([draft, team.map((a) => [a.id, a.updated_at]), current])}
              {...props}
              select={choose}
            />
          )}
        </div>
      )}
    </div>
  );
}

function Recommendation({ team, draft, disabled, select }: FinderProps) {
  const call = useCall();
  const [result, set] = useState<TaskSuggestion>();
  const [error, fail] = useState<EngineError>();
  const [pending, wait] = useState(false);
  const lock = useRef<AbortController | null>(null);
  useEffect(() => () => lock.current?.abort(), []);
  const reset = () => {
    lock.current?.abort();
    lock.current = null;
    set(undefined);
    fail(undefined);
    wait(false);
  };
  const ask = async () => {
    if (lock.current || disabled) return;
    const request = new AbortController();
    lock.current = request;
    wait(true);
    try {
      const answer = await call("tasks.suggest", draft, request.signal);
      if (!request.signal.aborted) set(answer);
    } catch (e) {
      if (!request.signal.aborted) fail(asError(e));
    } finally {
      if (lock.current === request) {
        lock.current = null;
        wait(false);
      }
    }
  };
  const choice = team.find((a) => a.id === result?.agent_id);
  const reviewer = team[0];
  if (!reviewer) return null;
  return (
    <div className="mt-3 space-y-2">
      {error && <ErrorNote error={error} />}
      {result && (
        <p role="status" className="wrap-anywhere rounded-md bg-accent-soft p-2">
          {choice && (
            <strong className="block font-medium">
              {t("Suggested agent")} · {agentName(choice)}
            </strong>
          )}
          {cleanText(result.question || result.reason)}
        </p>
      )}
      {!error && !result && !pending && (
        <p className="text-xs text-mute">
          {t("Ask {agent} to match the brief to this team’s roles. You choose who starts.", {
            agent: agentName(reviewer),
          })}
        </p>
      )}
      {pending && (
        <p role="status" className="text-fg2">
          {t("Comparing roles…")}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {choice && (
          <Button
            size="sm"
            disabled={disabled}
            onClick={() => {
              reset();
              select(choice);
            }}
          >
            {t("Choose {agent}", { agent: agentName(choice) })}
          </Button>
        )}
        {error || result || pending ? (
          <Button size="sm" kind="ghost" onClick={reset}>
            {pending ? t("Cancel suggestion") : t("Dismiss")}
          </Button>
        ) : (
          <Button size="sm" icon={Lightbulb} disabled={disabled} onClick={() => void ask()}>
            {t("Suggest someone")}
          </Button>
        )}
      </div>
    </div>
  );
}
