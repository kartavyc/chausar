import { useRef, useState } from "react";
import type { Agent, Run, RunState } from "@/contracts";
import { useHas, useOp, useOperations, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  Select,
  StateLabel,
  type StateWords,
  Time,
} from "@/kit";
import { canOpen } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { runStep } from "./words";
import { emptyFilters, historyInput, runPageSize, type RunFilters } from "./run-filters";

const statuses: [RunState, string][] = [
  ["failed", "Failed"],
  ["waiting", "Waiting"],
  ["blocked", "Needs your help"],
  ["over_budget", "Reached its limit"],
  ["queued", "In line"],
  ["working", "Working"],
  ["checking", "Checking the result"],
  ["done", "Done"],
  ["stopped", "Stopped"],
];
const stateWords: StateWords = { failed: ["trouble", "Failed"] };
const accessTopics = ["agents", "conversations", "devices", "privacy", "workspaces"];

export function AgentRuns() {
  const ws = useWorkspace().id;
  const [filters, setFilters] = useState(emptyFilters);
  const mayReadAgents = useMay("agents.list");
  const hasAgents = useHas("agents.list");
  const canReadAgents = mayReadAgents && hasAgents;
  const agents = useOp(
    "agents.list",
    { include_archived: true },
    { enabled: canReadAgents, topics: accessTopics },
  );
  const byId = new Map(
    (canReadAgents && !agents.error ? (agents.data ?? []) : [])
      .filter((a) => a.workspace_id === ws)
      .map((a) => [a.id, a]),
  );
  const schema = useOperations().data?.get("runs.list")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const dateSupport = Boolean(schema?.properties?.updated_from && schema.properties.updated_before);
  const input = historyInput(filters);
  const filtered = Object.values(filters).some((value) => value && value !== "all");
  const invalid = !input;
  const update = <K extends keyof RunFilters>(key: K, value: RunFilters[K]) =>
    setFilters((current) => ({ ...current, [key]: value }));
  return (
    <>
      <fieldset className="mb-5">
        <legend className="sr-only">{t("Filter runs")}</legend>
        <div className="flex flex-wrap gap-3">
          {canReadAgents && (
            <Field label={t("Agent")} className="min-w-36 flex-1">
              <Select
                value={filters.agent}
                onChange={(v) => update("agent", v)}
                options={[
                  { value: "all", label: t("All agents") },
                  ...(filters.agent !== "all" && !byId.has(filters.agent)
                    ? [{ value: filters.agent, label: t("Agent unavailable"), disabled: true }]
                    : []),
                  ...[...byId.values()].map((a) => ({ value: a.id, label: agentName(a) })),
                ]}
              />
            </Field>
          )}
          <Field label={t("Status")} className="min-w-36 flex-1">
            <Select<RunFilters["state"]>
              value={filters.state}
              onChange={(v) => update("state", v)}
              options={[
                { value: "all", label: t("All statuses") },
                ...statuses.map(([value, label]) => ({ value, label: t(label) })),
              ]}
            />
          </Field>
          <Field label={t("Updated from")} className="min-w-36 flex-1">
            <Input
              type="date"
              value={filters.from}
              max={filters.to || undefined}
              disabled={!dateSupport}
              onChange={(e) => update("from", e.target.value)}
            />
          </Field>
          <Field
            label={t("Updated through")}
            className="min-w-36 flex-1"
            error={invalid && <span role="alert">{t("Choose valid dates in order.")}</span>}
          >
            <Input
              type="date"
              value={filters.to}
              min={filters.from || undefined}
              disabled={!dateSupport}
              onChange={(e) => update("to", e.target.value)}
            />
          </Field>
        </div>
        <div className="mt-2 flex flex-wrap items-center justify-between gap-x-3">
          <p className="text-sm text-mute">
            {dateSupport
              ? t("Dates use this device’s time zone.")
              : t("Update Chausar to filter runs by date.")}
          </p>
          {filtered && (
            <Button size="sm" kind="ghost" onClick={() => setFilters(emptyFilters)}>
              {t("Clear filters")}
            </Button>
          )}
        </div>
        {canReadAgents && agents.error && (
          <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />
        )}
      </fieldset>
      {input && (dateSupport || (!filters.from && !filters.to)) && (
        <RunResults key={JSON.stringify(filters)} input={input} byId={byId} filtered={filtered} />
      )}
    </>
  );
}

function RunResults({
  input,
  byId,
  filtered,
}: {
  input: NonNullable<ReturnType<typeof historyInput>>;
  byId: Map<string, Agent>;
  filtered: boolean;
}) {
  const ws = useWorkspace().id;
  const [cursors, setCursors] = useState<string[]>([]);
  const query = useOp("runs.list", { ...input, before_id: cursors.at(-1) }, { topics: accessTopics });
  const results = useRef<HTMLElement>(null);
  const visible = (query.error ? [] : (query.data ?? [])).filter((r) => r.workspace_id === ws);
  const next = visible.length > runPageSize ? visible[runPageSize - 1]?.id : undefined;
  function move(to: string[]) {
    results.current?.focus();
    setCursors(to);
  }
  return (
    <section ref={results} tabIndex={-1} aria-label={t("Run results")}>
      {(cursors.length > 0 || next) && (
        <nav aria-label={t("Run pages")} className="mb-3 flex flex-wrap items-center gap-2">
          <Button size="sm" disabled={!cursors.length} onClick={() => move(cursors.slice(0, -1))}>
            {t("Newer runs")}
          </Button>
          <span role="status" className="text-sm text-mute">
            {t("Page {n}", { n: cursors.length + 1 })}
          </span>
          <Button size="sm" disabled={!next} onClick={() => next && move([...cursors, next])}>
            {t("Older runs")}
          </Button>
        </nav>
      )}
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query}>
          {() =>
            visible.length ? (
              <RunRows runs={visible.slice(0, runPageSize)} byId={byId} />
            ) : (
              <div role="status">
                <Empty
                  title={filtered ? t("No runs match these filters.") : t("No agent runs on this page")}
                />
              </div>
            )
          }
        </Load>
      )}
    </section>
  );
}

function RunRows({ runs, byId }: { runs: Run[]; byId: Map<string, Agent> }) {
  const mayRead = useMay("runs.get");
  const has = useHas("runs.get");
  const mayResume = useMay("runs.resume");
  const resume = useHas("runs.resume") && mayResume;
  const linked = mayRead && has && canOpen("run");
  const { path, query } = usePlace();
  return (
    <List>
      {runs.map((r) => {
        const target = new URLSearchParams(query);
        target.set("view", "runs");
        target.set("panel", `run:${r.id}`);
        return (
          <Row
            key={r.id}
            to={linked ? `${path}?${target}` : undefined}
            title={
              <bdi className="whitespace-normal wrap-anywhere">{cleanText(r.title) || t("Agent run")}</bdi>
            }
            sub={
              <span className="whitespace-normal wrap-anywhere">
                <bdi>{agentName(byId.get(r.agent_id))}</bdi>
                {linked && (
                  <>
                    {" "}
                    · <span className="text-link">{runStep(r, resume)}</span>
                  </>
                )}
              </span>
            }
            meta={
              <>
                <StateLabel state={r.state} words={stateWords} />
                <span>
                  {t("Updated")} <Time at={r.updated_at} />
                </span>
              </>
            }
            stack
          />
        );
      })}
    </List>
  );
}
