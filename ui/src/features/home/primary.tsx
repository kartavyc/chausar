import { ChevronDown, Moon } from "lucide-react";
import { useLayoutEffect, useState, useRef } from "react";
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
import type { Draft } from "@/features/chat/composer";
import { Button, Dialog, Field, Segmented, Select, useStore } from "@/kit";
import { t } from "@/i18n";
import { useAsleep } from "@/shell/asleep";
import { Link } from "@/shell/router";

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
  const attached = items.find((i) => i.id === draft?.update && chosen?.id === target?.id);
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
  async function prepare(d: Draft): Promise<[Draft, string[]]> {
    if (!owner && !draft) return [d, []];
    const signal = session.current;
    if (!signal || !online || !me.isSuccess || me.isFetching || (supported && !choice)) throw conflict();
    if (draft?.update !== undefined) {
      if (!attached || d.to.some((a) => a !== draft?.agent)) throw conflict();
      const item = await check(draft.update, draft.agent);
      const reference =
        item.kind === "reply"
          ? t("Inbox conversation ID {id}", { id: item.source_id })
          : t("Record ID {id}", { id: item.source_id });
      d = { ...d, text: d.text + "\n\n" + reference };
    }
    if (d.to.length && !draft?.update) return [d, []];
    if (!target || query.isError || (id === target.id && choice && !choice.available && !asleep))
      throw conflict();
    if (asleep || !target.lead || draft) {
      const current = await call("agents.get", { id: target.id }, signal);
      if (
        signal.aborted ||
        current.workspace_id !== ws.id ||
        current.id !== target.id ||
        current.hidden ||
        current.state !== "active"
      )
        throw conflict();
    }
    return [d, [target.id]];
  }
  return {
    settings,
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
    prepare,
    attached,
  };
}

export type Primary = ReturnType<typeof usePrimary>;

export function PrimaryButton({ home }: { home: Primary }) {
  const [show, set] = useState(false);
  const { choice, chosen, target, active, filled } = home;
  if (!choice) return null;
  const name = target && agentName(target);
  const label = !name
    ? t("Choose an agent")
    : filled && target !== chosen
      ? t("Draft for {name}", { name })
      : t("Primary agent · {name}", { name });
  return (
    <>
      <button
        type="button"
        className="inline-flex max-w-full items-center gap-1.5 rounded-md px-2 py-1 align-middle text-sm text-fg2 hover:bg-hover touch:min-h-10"
        data-home-primary=""
        disabled={home.asleep}
        aria-haspopup="dialog"
        onClick={() => set(true)}
      >
        {target && <Face agent={target} size={19} />}
        <span className="truncate">{label}</span>
        <span className="sr-only">{t("Primary agent and daily updates")}</span>
        {choice.daily > 0 && (choice.snooze_until || choice.quiet) && <Moon size={13} aria-hidden />}
        <ChevronDown size={13} aria-hidden />
      </button>
      {show && !home.asleep && (
        <Edit choice={choice} chosen={chosen} active={active} close={() => set(false)} />
      )}
    </>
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
          <Select
            value={selected?.id}
            onChange={pick}
            options={active.map((a) => ({
              value: a.id,
              label: agentName(a),
              icon: <Face agent={a} size={20} />,
            }))}
          />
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
              "Check deadlines, unanswered messages and deals when you open Home. Only workspace owners see these suggestions. AI runs only if you send a request.",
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
    </Dialog>
  );
}
