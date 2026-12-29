import { ChevronDown, Moon, SlidersHorizontal, UserRound } from "lucide-react";
import { useId, useLayoutEffect, useState, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import type { DailyUpdate, PrimaryAgent } from "@/contracts";
import {
  type Agent,
  EngineError,
  opQuery,
  useAction,
  useCall,
  useEngine,
  useHasAll,
  useOp,
  usePatch,
  useStatus,
  useWorkspace,
} from "@/engine";
import { agentName } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { draftStore, hasContents, useDraftKey } from "@/features/chat/drafts";
import { mentions, type Draft } from "@/features/chat/composer";
import { Button, Dialog, Field, Segmented, Select, useStore } from "@/kit";
import { t } from "@/i18n";
import { useAsleep } from "@/shell/asleep";
import { Link } from "@/shell/router";
import { BackgroundReviewSettings, backgroundReviewOps } from "@/features/settings/experiments";

const ops = [
  "briefings.primary",
  "briefings.primary_save",
  "briefings.updates",
  "briefings.update_dismiss",
] as const;
const sources = [
  "objects",
  "inbox",
  "inbox_threads",
  "inbox_outbox",
  "messages",
  "conversations",
  "queued_messages",
  "privacy",
  "agents",
  "policies",
  "insights",
  "briefing_updates",
  "holds",
  "workspaces",
];
const conflict = () =>
  new EngineError({
    code: "conflict",
    message: t("The agent or the evidence changed. Review your draft before asking again."),
  });

export function usePrimary() {
  const ws = useWorkspace();
  const supported = useHasAll(ops);
  const me = useOp("people.me", {});
  const owner = me.data?.role === "owner";
  const online = useStatus().state === "online";
  const asleep = useAsleep();
  // Paused workspaces still accept queued messages for the selected agent.
  // Read the destination without claiming a daily update or waking the business.
  const allowed = owner && supported && online && ws.state === "active" && !me.isFetching && !me.isError;
  const { team, lead, query } = useAgents();
  const active = team.filter((a) => a.state === "active" && a.workspace_id === ws.id);
  const engine = useEngine();
  const settings = useQuery({
    ...opQuery(engine, ws.id, "briefings.primary", {}, ["agents", "holds", "workspaces"]),
    enabled: allowed,
    gcTime: 0,
    refetchOnMount: "always",
    refetchInterval: (q) => (q.state.data?.daily ? 30_000 : false),
  });
  const choice = allowed && settings.isSuccess && settings.isFetchedAfterMount ? settings.data : undefined;
  const id = owner && supported ? choice && (choice.agent_id ?? lead?.id) : lead?.id;
  const chosen = active.find((a) => a.id === id);
  const canShow = !!(
    !asleep &&
    choice?.available &&
    choice.daily &&
    !choice.snooze_until &&
    !choice.quiet &&
    chosen &&
    !query.isError
  );
  // A claim is idempotent and never creates a job. Forget the private result
  // immediately on unmount and refresh it on every return to Home.
  const updates = useQuery({
    ...opQuery(engine, ws.id, "briefings.updates", { expected: choice?.revision ?? 0 }, sources),
    enabled: canShow,
    gcTime: 0,
    refetchOnMount: "always",
    refetchInterval: 30_000,
    refetchOnWindowFocus: "always",
  });
  const items: DailyUpdate[] =
    canShow && updates.isSuccess && updates.isFetchedAfterMount ? updates.data : [];
  const source = draftStore(useDraftKey("home"));
  const draft = useStore(source, (d) => d.home);
  const filled = useStore(source, hasContents);
  const agentId = filled ? (draft?.agent ?? lead?.id) : id;
  const target = active.find((a) => a.id === agentId);
  useLayoutEffect(() => {
    source.forNewHomeDrafts?.(owner ? (settings.data?.agent_id ?? undefined) : undefined);
    return () => {
      source.forNewHomeDrafts?.();
    };
  }, [source, owner, settings.data?.agent_id]);
  const call = useCall();
  const session = useRef<AbortSignal | null>(null);
  useLayoutEffect(() => {
    const ctl = new AbortController();
    session.current = ctl.signal;
    return () => ctl.abort();
  }, [source, owner, allowed, choice?.revision]);
  // A travel draft stays only in its review window. Even a restored or
  // modified Home draft may never attach these private messages to a request.
  const attached = items.find(
    (i) => i.kind !== "late_arrival" && i.id === draft?.update && chosen?.id === target?.id,
  );
  const check = async (update: string, agent: string) => {
    const shown = items.find((i) => i.id === update);
    const signal = session.current;
    if (!choice || chosen?.id !== agent || !canShow || !shown || !signal) throw conflict();
    const fresh = await call("briefings.updates", { expected: choice.revision }, signal);
    if (
      signal.aborted ||
      !fresh.some(
        (u) =>
          u.id === shown.id &&
          u.source_id === shown.source_id &&
          u.title === shown.title &&
          u.kind === shown.kind,
      )
    )
      throw conflict();
    return shown;
  };
  async function checkAgent(agent: Agent, signal: AbortSignal) {
    const current = await call("agents.get", { id: agent.id }, signal);
    if (
      signal.aborted ||
      current.workspace_id !== ws.id ||
      current.id !== agent.id ||
      current.name !== agent.name ||
      current.hidden ||
      current.state !== "active"
    )
      throw conflict();
  }
  // Keep typing and attachment review available while the first choice loads.
  // Parking a draft to send it before then would immediately fail the recipient check.
  const checkingRecipient =
    me.isPending ||
    (owner && (me.isFetching || query.isPending || (allowed && !choice && !settings.isError)));
  async function prepare(d: Draft): Promise<[Draft, string[]]> {
    if (!me.isSuccess || checkingRecipient) throw conflict();
    if (!owner && !draft) return [d, []];
    const signal = session.current;
    if (!signal || !online || (supported && !choice)) throw conflict();
    if (draft?.update !== undefined) {
      if (!attached || d.to.some((a) => a !== draft?.agent)) throw conflict();
      const item = await check(draft.update, draft.agent);
      const reference =
        item.kind === "reply"
          ? t("Inbox conversation ID {id}", { id: item.source_id })
          : t("Record ID {id}", { id: item.source_id });
      d = { ...d, text: d.text + "\n\n" + reference };
    }
    if (!target || query.isError || (id === target.id && choice && !choice.available && !asleep))
      throw conflict();
    if (d.to.length && !draft?.update) return [d, []];
    if (asleep || !target.lead || draft) await checkAgent(target, signal);
    return [d, [target.id]];
  }
  return {
    settings,
    checkingRecipient,
    asleep,
    choice,
    active,
    chosen,
    target,
    filled,
    source,
    draft,
    updates,
    items,
    check,
    checkAgent,
    prepare,
    attached,
  };
}

export type Primary = ReturnType<typeof usePrimary>;

const trigger =
  "inline-flex max-w-full items-center gap-1.5 rounded-md px-2 py-1 align-middle text-sm text-fg2 hover:bg-hover touch:min-h-10";

function agentOptions(active: Agent[]) {
  return active.map((a) => ({
    value: a.id,
    label: agentName(a),
    icon: <Face agent={a} size={20} />,
  }));
}

type RecipientProps = { home: Primary; busy: boolean; today?: boolean; addressed?: Agent[] };

export function PrimaryButton({ home, busy, today, addressed }: RecipientProps) {
  const [show, set] = useState(false);
  const { choice, chosen, target, active, filled } = home;
  const description = useId();
  if (!choice) return null;
  const different = filled && (addressed || (target && target !== chosen));
  const compact = filled && chosen && (today || target === chosen);
  const primary = chosen ? t("Primary agent · {name}", { name: agentName(chosen) }) : t("Choose an agent");
  const settings = t("Primary agent and daily updates");
  const recipient = addressed ? addressed.map((a) => agentName(a)).join(", ") : target && agentName(target);
  const label = recipient
    ? t("Draft for {name}", { name: recipient })
    : addressed
      ? t("Mentioned agents")
      : t("Choose a draft recipient");
  return (
    <span className="inline-flex max-w-full flex-wrap items-center align-middle">
      {filled && <DraftRecipient home={home} busy={busy} addressed={addressed} label={label} />}
      <button
        type="button"
        className={trigger}
        data-home-primary=""
        title={today ? primary + " · " + settings : compact ? settings : undefined}
        aria-label={primary + " " + settings}
        disabled={home.asleep}
        aria-haspopup="dialog"
        aria-describedby={different ? description : undefined}
        onClick={() => set(true)}
      >
        {compact ? (
          <SlidersHorizontal size={15} aria-hidden />
        ) : (
          chosen && <UserRound size={15} aria-hidden />
        )}
        <span className={compact ? "sr-only" : "min-w-0 text-start wrap-anywhere"}>
          {today && !filled && chosen ? agentName(chosen) : primary}
        </span>
        {different && (
          <span id={description} hidden>
            {label}
          </span>
        )}
        {choice.daily > 0 && (choice.snooze_until || choice.quiet) && <Moon size={13} aria-hidden />}
        {!compact && <ChevronDown size={13} aria-hidden />}
      </button>
      {show && !home.asleep && (
        <Edit choice={choice} chosen={chosen} active={active} close={() => set(false)} />
      )}
    </span>
  );
}

function DraftRecipient({ home, busy, addressed, label }: RecipientProps & { label: string }) {
  const { source, asleep } = home;
  const target = addressed ? (addressed.length === 1 ? addressed[0] : undefined) : home.target;
  const [opened, open] = useState<Primary["source"]>();
  return (
    <>
      <button
        type="button"
        className={trigger}
        data-home-recipient=""
        disabled={busy || asleep}
        aria-haspopup="dialog"
        onClick={() => open(source)}
      >
        {target && <Face agent={target} size={19} />}
        <span className="min-w-0 text-start wrap-anywhere">{label}</span>
        <span className="sr-only">{t("Change draft recipient")}</span>
        <ChevronDown size={13} aria-hidden />
      </button>
      {opened === source && !busy && !asleep && <ChangeRecipient home={home} close={() => open(undefined)} />}
    </>
  );
}

function ChangeRecipient({ home, close }: { home: Primary; close: () => void }) {
  const { active, source, target } = home;
  const draft = useStore(source);
  const [initial] = useState(draft);
  const [id, pick] = useState(target?.id);
  const selected = active.find((a) => a.id === id);
  const [checking, check] = useState(false);
  const [failed, fail] = useState(false);
  const pending = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => pending.current?.abort(), [selected?.id, selected?.name]);

  function reason() {
    if (initial !== draft) return t("Your draft changed. Try again when you’re ready.");
    if (draft.home?.update !== undefined)
      return t("Remove the attached source before changing the recipient.");
    if (draft.tool || draft.skill || draft.tab || draft.replyTo !== undefined)
      return t("Remove the selected tool, skill, browser tab or reply before changing the recipient.");
    if (draft.mentions?.length || active.some((a) => mentions(draft.text, a.name)))
      return t("Agent mentions choose who receives this request. Remove them to change the recipient.");
  }

  const blocked = reason();
  const canChange = !blocked && selected && selected.id !== target?.id;
  async function change() {
    if (!canChange || checking) return;
    const ctl = new AbortController();
    pending.current = ctl;
    check(true);
    try {
      await home.checkAgent(selected, ctl.signal);
      // Another window may have replaced the draft during the agent check.
      if (ctl.signal.aborted || source.get() !== initial) return;
      source.set({ ...initial, home: { agent: selected.id }, choice: null });
      close();
    } catch {
      if (!ctl.signal.aborted) fail(true);
    } finally {
      check(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={close}
      title={t("Change draft recipient")}
      width="sm"
      about={t("Only this draft changes. Your primary agent stays the same. Nothing is sent.")}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" disabled={!canChange} busy={checking} onClick={change}>
            {t("Change recipient")}
          </Button>
        </>
      }
    >
      {blocked ? (
        <p role="status">{blocked}</p>
      ) : (
        <Field
          label={t("Draft recipient")}
          hint={draft.choice ? t("The new agent will use its own AI settings.") : undefined}
        >
          <Select
            value={selected?.id}
            options={agentOptions(active)}
            disabled={checking}
            onChange={(next) => {
              pick(next);
              fail(false);
            }}
          />
        </Field>
      )}
      {!blocked && (failed || (id && !selected)) && (
        <p role="alert" className="mt-2 text-sm text-fail">
          {t("Could not confirm this agent. Try again or choose another agent.")}
        </p>
      )}
    </Dialog>
  );
}

function Edit({
  choice,
  chosen,
  active,
  close,
}: {
  choice: PrimaryAgent;
  chosen?: Agent;
  active: Agent[];
  close: () => void;
}) {
  const backgroundReviews = useHasAll(backgroundReviewOps);
  const ws = useWorkspace();
  const [initial] = useState(choice);
  const [id, pick] = useState(chosen?.id);
  const [daily, change] = useState(String(choice.daily));
  const [snooze, pause] = useState<boolean>();
  const paused = snooze ?? !!choice.snooze_until;
  const patch = usePatch();
  const save = useAction("briefings.primary_save", {
    onSuccess: (saved) => {
      patch("briefings.primary", {}, (old) => (saved.revision > old.revision ? saved : old));
      close();
    },
  });
  const stale = initial.revision !== choice.revision;
  const selected = active.find((a) => a.id === id);
  return (
    <Dialog
      open
      onOpenChange={close}
      title={t("Primary agent and daily updates")}
      width="sm"
      about={t(
        "Choose who answers new chats you start on Home in {workspace}. Existing drafts and chats keep their agent.",
        { workspace: ws.name },
      )}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={!selected || stale}
            busy={save.isPending}
            onClick={() =>
              selected &&
              save.mutate({ agent_id: selected.id, daily: Number(daily), expected: initial.revision, snooze })
            }
          >
            {t("Save changes")}
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <Field
          label={t("Primary agent")}
          hint={t("Chausar stays the team lead. Each agent keeps its own permissions.")}
        >
          <Select value={selected?.id} onChange={pick} options={agentOptions(active)} />
        </Field>
        <div className="space-y-2">
          <p className="font-medium">{t("Daily updates on Home")}</p>
          <Segmented
            label={t("Daily updates on Home")}
            value={daily}
            onChange={change}
            options={[
              { value: "0", label: t("Off") },
              { value: "1", label: t("Up to 1") },
              { value: "3", label: t("Up to 3") },
            ]}
          />
          <p className="text-sm text-fg2">
            {t(
              "Check deadlines, unanswered messages, deals and possible time conflicts in your direct chats with this agent when you open Home. Only workspace owners see these suggestions. AI runs only if you send a request.",
            )}
          </p>
          {daily !== "0" && (
            <div className="flex flex-wrap items-center gap-2">
              <Button size="sm" icon={Moon} onClick={() => pause(!paused)}>
                {paused ? t("Resume updates") : t("Snooze until tomorrow")}
              </Button>
              <Link
                className="text-sm text-fg2 underline underline-offset-2"
                to="/settings/this-device?show=briefing"
              >
                {choice.quiet_from === choice.quiet_to
                  ? t("Set quiet hours")
                  : t("Quiet hours {from} to {to}", { from: choice.quiet_from, to: choice.quiet_to })}
              </Link>
              <p className="w-full text-sm text-mute">{ws.timezone}</p>
            </div>
          )}
        </div>
        {stale && (
          <p className="text-sm text-fail" role="alert">
            {t("Another window changed these settings. Close and reopen to review them.")}
          </p>
        )}
      </div>
      {backgroundReviews && (
        <details className="mt-4 border-t border-line pt-3">
          <summary className="mb-3 cursor-pointer font-medium">{t("Background reviews")}</summary>
          <BackgroundReviewSettings />
        </details>
      )}
    </Dialog>
  );
}
