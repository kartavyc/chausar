/** The saved public record of a run. */
import { CircleAlert, Square } from "lucide-react";
import { type Run, type RunCall, useAction, useHas, useOp, useWorkspace } from "@/engine";
import { useFileUrl } from "@/engine/files";
import { t, tn } from "@/i18n";
import {
  Button,
  Elapsed,
  Empty,
  ErrorNote,
  Facts,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Select,
  Switch,
  prefs,
  useStore,
  StateIcon,
  StateLabel,
  Textarea,
  Time,
  type Tone,
  count,
  clock,
  date,
  cost,
  duration,
  toast,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { usePanelNotes } from "@/shell/panel-tabs";
import { usePath } from "@/shell/router";
import { readRunTarget, recordedModel } from "./run-selection";
import { useRunChat } from "./run-access";
import { Plan } from "./message-plan";
import { Panel } from "@/shell/panel";
import { callProgress, validCallLimit, workCost } from "@/features/agents/work-budget";
import { useAgents } from "@/features/agents/use-agents";
import { TaskCard } from "../t3-code/card";
import { RunDelegation, RunDelivery, RunStatusHistory, RunWaits, useRunReply } from "./run-record";
import { privateStep, toolCounts, toolName } from "./tool-names";
import { told } from "./steps";
import { useLayoutEffect, useState } from "react";
import { agentName, cleanText } from "@/features/agents/names";
import { useMay, useOwner } from "@/shell/role";

const toneOf: Record<RunCall["state"], Tone> = {
  started: "working",
  asked: "needs",
  done: "done",
  failed: "trouble",
  lost: "quiet",
};

/** States the engine lets the owner continue from (`runs.resume`). */
const stuck: Run["state"][] = ["blocked", "waiting", "failed", "over_budget"];

const stoppedAt = (run: Run) => JSON.stringify([run.id, run.state, run.turn, run.ended_at]);

/** Go on with a note, and with more to use when a limit stopped it. */
function CarryOn({ run }: { run: Run }) {
  const tabs = usePanelNotes();
  const saved = tabs?.notes;
  const save = tabs?.save;
  const revision = stoppedAt(run);
  const prior = saved?.revision === revision ? saved : undefined;
  const resume = useAction("runs.resume", {
    quiet: true,
    onSuccess: () => {
      tabs?.clearNote(revision);
      toast(t("It carries on"));
    },
  });
  const [note, setNote] = useState(prior?.note ?? "");
  const review = run.error?.code === "uncertain";
  const [calls, setCalls] = useState(prior?.calls ?? "");
  const [turns, setTurns] = useState(prior?.turns ?? "");
  const [tokens, setTokens] = useState(prior?.tokens ?? "");
  const [minutes, setMinutes] = useState(prior?.minutes ?? "");
  const [dollars, setDollars] = useState(prior?.dollars ?? "");
  useLayoutEffect(() => {
    if (!resume.isSuccess) save?.({ revision, note, calls, turns, tokens, minutes, dollars });
  }, [save, revision, note, calls, turns, tokens, minutes, dollars, resume.isSuccess]);
  const num = (x: string) => (x.trim() && Number.isFinite(Number(x)) ? Number(x) : null);
  const [dollarPart = "", fraction = ""] = dollars.trim().split(".");
  const micros = dollars.trim() ? Number(dollarPart + fraction.padEnd(6, "0")) : null;
  const charged = run.family_tool_calls ?? run.used.tool_calls ?? 0;
  const atCallLimit = run.budget.tool_calls != null && charged >= run.budget.tool_calls;
  const over = run.state === "over_budget" || atCallLimit;
  const invalidCalls = over && (atCallLimit || !!calls.trim()) && !validCallLimit(calls, charged);
  const invalid =
    over &&
    ([turns, tokens].some(
      (n) => n.trim() && (!/^\d+$/.test(n.trim()) || !Number.isSafeInteger(+n) || +n <= 0),
    ) ||
      (minutes.trim() &&
        (!/^\d*\.?\d+$/.test(minutes.trim()) ||
          !Number.isSafeInteger(Math.round(+minutes * 60)) ||
          Math.round(+minutes * 60) < 1)) ||
      (dollars.trim() &&
        (!/^\d*\.?\d{1,6}$/.test(dollars.trim()) || !Number.isSafeInteger(micros) || !micros)));
  const used = run.used;
  const may = useMay("runs.resume");
  // More to use is the owner's to give; others see why it stopped.
  const owner = useOwner();
  if (!may) return null;
  if (over && !owner)
    return (
      <p className="mb-6 rounded-md border border-line p-3 text-sm text-fg2">
        {t("It stopped at a limit. Only the owner can give it more.")}
      </p>
    );
  return (
    <form
      className="mb-6 flex flex-col gap-3 rounded-md border border-line p-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (invalid || invalidCalls || (review && !note.trim())) return;
        const budget = over
          ? {
              tool_calls: num(calls),
              turns: num(turns),
              tokens: num(tokens),
              seconds: num(minutes) === null ? null : Math.round((num(minutes) ?? 0) * 60),
              cost_micros: micros,
            }
          : null;
        resume.mutate({ id: run.id, note: note.trim() || null, budget });
      }}
    >
      <Field label={review ? t("Review note") : t("Anything it should know before it goes on")}>
        <Textarea rows={2} required={review} value={note} onChange={(e) => setNote(e.target.value)} />
      </Field>
      {over && (
        <>
          <p className="text-sm text-mute">
            {t("It stopped at a limit. Its limits now: {limits}. Give it more where it ran out.", {
              limits:
                [
                  run.budget.tool_calls != null &&
                    tn(run.budget.tool_calls, "1 tool call", "{n} tool calls", {
                      n: count(run.budget.tool_calls),
                    }),
                  run.budget.turns != null &&
                    tn(run.budget.turns, "{n} turn", "{n} turns", { n: count(run.budget.turns) }),
                  run.budget.tokens != null &&
                    tn(run.budget.tokens, "{n} token", "{n} tokens", { n: count(run.budget.tokens) }),
                  run.budget.seconds != null && duration(run.budget.seconds * 1000),
                  run.budget.cost_micros != null && cost(run.budget.cost_micros),
                ]
                  .filter(Boolean)
                  .join(", ") || t("none"),
            })}{" "}
            {t("Used so far: {cost}.", { cost: workCost(used) })}
          </p>
          <p className="text-sm text-fg2">{t("Enter new totals. Leave a field blank to keep its limit.")}</p>
          <div className="grid grid-cols-2 gap-2">
            <Field label={t("Tool calls")}>
              <Input
                inputMode="numeric"
                aria-invalid={invalidCalls}
                value={calls}
                onChange={(e) => setCalls(e.target.value)}
              />
            </Field>
            <Field label={t("Turns")}>
              <Input inputMode="numeric" value={turns} onChange={(e) => setTurns(e.target.value)} />
            </Field>
            <Field label={t("Tokens")}>
              <Input inputMode="numeric" value={tokens} onChange={(e) => setTokens(e.target.value)} />
            </Field>
            <Field label={t("Minutes")}>
              <Input inputMode="decimal" value={minutes} onChange={(e) => setMinutes(e.target.value)} />
            </Field>
            <Field label={t("US dollars")}>
              <Input inputMode="decimal" value={dollars} onChange={(e) => setDollars(e.target.value)} />
            </Field>
          </div>
        </>
      )}
      {resume.error && <ErrorNote error={resume.error} />}
      {invalidCalls && (
        <p role="alert" className="text-sm text-fail">
          {t("Enter a whole number above {used} for the new tool call total.", { used: count(charged) })}
        </p>
      )}
      {invalid && (
        <p role="alert" className="text-sm text-fail">
          {t("Use positive numbers. Turns and tokens must be whole numbers.")}
        </p>
      )}
      <div>
        <Button
          type="submit"
          disabled={Boolean(invalid) || invalidCalls || (review && !note.trim())}
          busy={resume.isPending}
        >
          {t("Carry on")}
        </Button>
      </div>
    </form>
  );
}

function FinishReview({ reason }: { reason: NonNullable<Run["finish_review"]> }) {
  const reasons = {
    open_plan: t("A plan step is still marked open."),
    action_failed: t("The last change failed."),
    action_uncertain: t("Check whether a change went through before trying again."),
    file_missing: t("A file could not be attached. Check Files for the latest version."),
    incomplete: t("The reply may have missed part of your request."),
    repeat_reply: t("The reply repeats the previous answer to a different question."),
  };
  return (
    <aside className="mb-5 flex items-start gap-2 rounded-lg border border-line bg-hover p-3">
      <CircleAlert size={16} aria-hidden className="mt-0.5 shrink-0 text-wait-strong" />
      <div>
        <h3 className="font-medium">{t("Review the reply")}</h3>
        <p className="mt-1 text-sm text-fg2">{reasons[reason]}</p>
      </div>
    </aside>
  );
}

export default function RunPanel({ id }: PanelProps) {
  const ws = useWorkspace();
  const available = useHas("runs.get");
  const may = useMay("runs.get") && available;
  const target = readRunTarget(id);
  const run = useOp(
    "runs.get",
    { id: target?.run ?? "" },
    {
      enabled: may && !!target,
      topics: ["messages", "agents", "approvals", "devices", "workspaces", "run_calls", "runs", "run_waits"],
    },
  );
  const current =
    may && target && !run.error && run.data?.id === target.run && run.data.workspace_id === ws.id
      ? run.data
      : undefined;
  const title = current?.kind === "task" ? cleanText(current.title) : "";
  const heading = t("How this was made");
  return (
    <Panel
      title={heading}
      tabTitle={
        current
          ? [
              title || heading,
              clock(current.started_at ?? current.created_at),
              (target?.message ?? current.id).slice(-6),
            ].join(" · ")
          : null
      }
    >
      {!may || !target || (!current && !run.isPending && !run.error) ? (
        <Empty title={t("This cannot be shown here yet")} />
      ) : run.error ? (
        <ErrorNote error={run.error} onRetry={() => void run.refetch()} />
      ) : (
        <Load query={run}>
          {() => current && <RunDetails key={id} run={current} title={title} selected={target.message} />}
        </Load>
      )}
    </Panel>
  );
}

function RunDetails({ run: r, title, selected }: { run: Run; title: string; selected?: string }) {
  const current = usePath("/chat/:id")?.id;
  const access = useRunChat(r);
  const name = cleanText(access.chat?.title);
  const record = useRunReply(r, selected);
  const { model, provider, requested, requestedProvider } = recordedModel(r, record.reply);
  const when = record.reply?.created_at ?? r.started_at ?? r.created_at;
  const delivery = <RunDelivery run={r} record={record} selected={selected} />;
  const stop = useAction("runs.stop", { quiet: true });
  const supported = useHas("runs.stop");
  const mayStop = useMay("runs.stop") && supported && access.current;
  const { byId } = useAgents();
  const open =
    r.ended_at == null && ["queued", "working", "waiting", "checking", "blocked"].includes(r.state);
  const providerWait = r.state === "waiting" && r.waiting.some((wait) => wait.kind === "provider");
  const used = r.used;
  const tokens = (used.input_tokens ?? 0) + (used.output_tokens ?? 0);
  if (selected && !record.reply) return delivery;
  return (
    <>
      <div className="mb-2 space-y-1 text-sm text-fg2 wrap-anywhere">
        {current && current !== "new" && current !== "people" && current !== r.conversation_id && (
          <p className="font-medium text-wait-strong">{t("This work belongs to another chat.")}</p>
        )}
        {name && (
          <p className="text-read font-semibold text-fg">
            <bdi>{name}</bdi>
          </p>
        )}
        <p>
          <bdi>{agentName(byId.get(r.agent_id))}</bdi> · {date(when)} · {clock(when)}
        </p>
      </div>
      {title && title !== name && <p className="text-read wrap-anywhere font-medium">{title}</p>}
      <div className="mb-5 mt-1 flex flex-wrap items-center gap-3 text-sm text-mute">
        <StateLabel state={r.state} />
        {open && r.started_at && <Elapsed since={r.started_at} />}
        {open && mayStop && (
          <Button
            size="sm"
            icon={Square}
            className="ml-auto"
            busy={stop.isPending}
            disabled={stop.isPending}
            onClick={() => stop.mutate({ id: r.id })}
          >
            {t("Stop")}
          </Button>
        )}
      </div>
      {stop.error && <ErrorNote error={stop.error} />}
      {r.stuck && r.stuck !== r.error?.message && (
        <p className="mb-3 text-sm wrap-anywhere">{cleanText(r.stuck)}</p>
      )}
      {r.error && <ErrorNote className="mb-3 wrap-anywhere" error={r.error} />}
      {r.plan.length > 0 && <Plan steps={r.plan} live={r.state === "working" || r.state === "checking"} />}
      {r.finish_review ? (
        <FinishReview reason={r.finish_review} />
      ) : (
        r.state === "done" &&
        r.plan.some((step) => step.state !== "done") && (
          <p className="mb-5 text-sm text-fg2">{t("A plan step is still marked open.")}</p>
        )
      )}
      {r.report?.met === false && <p className="mb-5 text-sm text-fg2">{t("Some criteria are not met.")}</p>}
      <RunWaits run={r} />
      {access.writable && !providerWait && stuck.includes(r.state) && <CarryOn key={stoppedAt(r)} run={r} />}
      {delivery}
      <Facts
        rows={[
          [t("Model"), model || (record.pending ? null : t("Not recorded"))],
          [t("Provider"), provider],
          [t("Requested model"), !model && requested],
          [t("Requested provider"), !provider && requestedProvider],
          [t("Started"), r.started_at ? <Time key="s" at={r.started_at} /> : t("Not yet")],
          [t("Took"), r.started_at && r.ended_at ? spent(r.ended_at - r.started_at) : null],
          [t("Tokens"), tokens > 0 ? count(tokens) : null],
          [
            t("Uncached input"),
            tokens > 0 ? count(Math.max(0, (used.input_tokens ?? 0) - (used.cached_tokens ?? 0))) : null,
          ],
          [t("Cached input"), tokens > 0 ? count(used.cached_tokens ?? 0) : null],
          [t("Output tokens"), tokens > 0 ? count(used.output_tokens ?? 0) : null],
          [t("Tool calls"), count(used.tool_calls ?? 0)],
          [
            t("Calls including delegated work"),
            r.family_tool_calls != null ? callProgress(r.family_tool_calls, r.budget.tool_calls) : null,
          ],
          [t("AI cost estimate"), workCost(used)],
        ]}
      />
      <RunStatusHistory id={r.id} />
      <RunDelegation run={r} agents={byId} />
      <RunCalls id={r.id} />
    </>
  );
}

function RunCalls({ id }: { id: string }) {
  const available = useHas("runs.calls");
  const may = useMay("runs.calls") && available;
  const calls = useOp("runs.calls", { id }, { enabled: may, topics: ["messages", "run_calls", "approvals"] });
  if (!may) return null;
  if (calls.error) return <ErrorNote error={calls.error} onRetry={() => void calls.refetch()} />;
  return (
    <Section title={t("Steps")} className="mt-7">
      <Load
        query={calls}
        isEmpty={(list) => !list.some((call) => call.run_id === id)}
        empty={
          <p className="py-2 text-mute">
            {t("No tool calls recorded here. Check the reply for steps reported by your AI.")}
          </p>
        }
      >
        {(list) => <Actions list={list.filter((call) => call.run_id === id)} />}
      </Load>
    </Section>
  );
}

function Actions({ list }: { list: RunCall[] }) {
  const named = useStore(prefs, (p) => p.showToolNames === true);
  const [changed, toggle] = useState(false);
  const changes = list.filter((c) => c.state === "done" && c.effect !== "read" && c.effect !== "fetch");
  const applied = changed && !!changes.length;
  return (
    <>
      <Switch
        label={t("Show exact tool names")}
        checked={named}
        onChange={(showToolNames) => prefs.set((p) => ({ ...p, showToolNames }))}
      />
      {!!changes.length && (
        <Button size="sm" className="mt-2" aria-pressed={applied} onClick={() => toggle(!applied)}>
          {applied ? t("Show all steps") : t("Show completed actions ({n})", { n: changes.length })}
        </Button>
      )}
      <Calls key={String(named) + String(applied)} list={applied ? changes : list} named={named} />
    </>
  );
}

function Calls({ list, named }: { list: RunCall[]; named: boolean }) {
  const [filter, select] = useState<string>("");
  const counts = named ? toolCounts(list) : new Map<string, number>();
  const active = counts.has(filter) ? filter : "";
  const shown = active ? list.filter((c) => c.name === active) : list;
  return (
    <>
      {named && (
        <>
          {counts.size > 1 && (
            <div className="mt-3">
              <Select
                label={t("Filter by exact tool name")}
                className="w-full"
                value={active || "*"}
                onChange={(v) => select(v === "*" ? "" : v)}
                options={[
                  { value: "*", label: t("All tools ({n})", { n: list.length }) },
                  ...[...counts].map(([name, n]) => ({ value: name, label: name + " (" + n + ")" })),
                ]}
              />
            </div>
          )}
          <p className="mt-2 text-xs text-mute">
            {t("Recorded calls only. Times include any wait for approval.")}
          </p>
        </>
      )}
      <List className="mt-2" aria-label={t("Recorded calls")}>
        {shown.map((c) => (
          <Call key={c.id} c={c} named={named} />
        ))}
      </List>
    </>
  );
}
function spent(ms: number) {
  if (ms <= 0) return null;
  return ms < 1000 ? t("{n} ms", { n: ms }) : duration(ms);
}
function Call({ c, named }: { c: RunCall; named: boolean }) {
  const [open, setOpen] = useState(false);
  const owner = useOwner();
  const name = toolName(c.name);
  // A run record can include arguments and private tool output. Only a completed
  // MCP result has a bounded, owner-visible preview independent of that payload.
  const result = c.output as Preview | null;
  const details =
    owner &&
    name &&
    !privateStep(name) &&
    c.name.startsWith("mcp.") &&
    c.state === "done" &&
    result &&
    (result.truncated === true ||
      (typeof result.omitted_images === "number" && result.omitted_images > 0) ||
      (Array.isArray(result.attachments) && result.attachments.length > 0));
  const span = c.state === "done" || c.state === "failed" ? spent(c.updated_at - c.created_at) : null;
  const status = {
    started: t("Working"),
    asked: t("Waiting for approval"),
    done: t("Done"),
    failed: t("Did not work"),
    lost: t("Cut short, outcome unknown"),
  }[c.state];
  return (
    <Row
      stack
      lead={<StateIcon tone={toneOf[c.state]} />}
      title={<span className="block whitespace-normal wrap-anywhere">{told(c)}</span>}
      sub={
        <span className="block whitespace-normal">
          {named && name && (
            <code className="block text-xs text-fg2 wrap-anywhere" dir="ltr">
              {name}
            </code>
          )}
          <span className="text-xs text-mute">
            {[status, span, named && t("Turn {n}", { n: c.turn })].filter(Boolean).join(" · ")}
          </span>
        </span>
      }
      meta={<Time at={c.created_at} clock />}
      onOpen={details ? () => setOpen(!open) : undefined}
    >
      {owner && <TaskCard call={c} />}
      {details && open && (
        <div className="flex flex-col gap-2 pb-3 pl-10">
          <ToolResult result={result} />
        </div>
      )}
    </Row>
  );
}

type Preview = {
  attachments?: unknown;
  truncated?: unknown;
  omitted_images?: unknown;
};
function ToolResult({ result }: { result: Preview }) {
  const mayPreview = useMay("files.preview");
  const files = Array.isArray(result.attachments) ? result.attachments.slice(0, 4) : [];
  return (
    <>
      {result.truncated === true && (
        <p className="text-xs text-mute">{t("Some of this result was left out.")}</p>
      )}
      {typeof result.omitted_images === "number" && result.omitted_images > 0 && (
        <p className="text-xs text-mute">{t("Some images could not be shown.")}</p>
      )}
      {mayPreview &&
        files.map((file: unknown, index) => {
          if (file == null || typeof file !== "object") return null;
          const { file_id, version, mime } = file as Record<string, unknown>;
          if (
            typeof file_id !== "string" ||
            !/^file_[a-f\d]{32}$/.test(file_id) ||
            typeof version !== "number" ||
            !Number.isSafeInteger(version) ||
            version < 1 ||
            mime !== "image/png"
          )
            return null;
          return <ToolImage key={`${file_id}:${version}:${index}`} id={file_id} version={version} />;
        })}
    </>
  );
}

function ToolImage({ id, version }: { id: string; version: number }) {
  const { url, error } = useFileUrl(id, version);
  const [broken, fail] = useState(false);
  if (error || broken) return <p className="text-xs text-mute">{t("This version is unavailable.")}</p>;
  return url ? (
    <img
      src={url}
      alt={t("Image from the tool")}
      className="max-h-64 max-w-full self-start rounded-md object-contain"
      onError={() => fail(true)}
    />
  ) : null;
}
