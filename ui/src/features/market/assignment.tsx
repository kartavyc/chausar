/** Give the installed agent a job, or try an installed skill with someone who may already use it.
 * Neither an example nor an install ever sends a message or switches on a routine. */
import { CalendarClock, MessageSquarePlus } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Agent, RoutineRow, Skill } from "@/contracts";
import { EngineError, useCall, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { hasSkill } from "@/features/agents/skill-access";
import { Face, useAgents } from "@/features/agents/use-agents";
import { works } from "@/features/ai/ask";
import { Composer } from "@/features/chat/composer";
import { draftStore, useDraftKey, useHasDraft } from "@/features/chat/drafts";
import { useStartChat } from "@/features/chat/send";
import { EditRoutine } from "@/features/routines/edit";
import { TOPICS, states, whenOf } from "@/features/routines/words";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Select, StateLabel, Waiting } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { prompt } from "./examples";
import { ours } from "./catalog-hi";
import { TemplateTask } from "./template-task";
import type { Detail, Installed } from "./words";

type Props = { d: Detail; x: Installed; leave?: () => void };
export type SkillJob = { d: Detail; x: Installed; skill: Skill };
type Job = Omit<SkillJob, "skill"> & { skill?: Skill };
export function target(x: Installed) {
  const made = x.items.filter((item) => item.kind === x.kind);
  return made.length === 1 && x.health.state === "working" ? made[0]?.id : undefined;
}
export function Assignment(props: Props) {
  const { d, x } = props;
  const can = useCan();
  const ws = useWorkspace();
  const item = target(x);
  if (
    !item ||
    x.kind !== d.kind ||
    x.id !== d.id ||
    (d.installed && d.installed.installation !== x.installation) ||
    (x.kind !== "agent" && x.kind !== "skill") ||
    !can("agents.list") ||
    !can("agents.get") ||
    !can("market.installation") ||
    !can("messages.send") ||
    !can("conversations.create") ||
    (x.kind === "skill" && !can("skills.get"))
  )
    return null;
  return <Choose {...props} item={item} key={[ws.id, x.installation, item].join("/")} />;
}

function Choose({ item, ...props }: Props & { item: string }) {
  const { team, query } = useAgents();
  const ws = useWorkspace();
  const skill = props.x.kind === "skill";
  const q = useOp("skills.get", { id: item }, { enabled: skill, topics: ["skills", "skill_versions"] });
  const [chosen, setChosen] = useState<string>();
  const error = query.error ?? (skill && q.error);
  if (error) return <ErrorNote error={error} />;
  if (!query.data || (skill && !q.data)) return <Waiting />;
  const s = skill ? q.data : undefined;
  const agents = team.filter(
    (a) =>
      a.workspace_id === ws.id &&
      a.state === "active" &&
      (s ? s.id === item && s.workspace_id === ws.id && hasSkill(a, s) : a.id === item),
  );
  const agent = chosen ? agents.find((a) => a.id === chosen) : (agents.find((a) => a.lead) ?? agents[0]);
  if (!s && agent)
    return (
      <>
        <TemplateTask d={props.d} x={props.x} agent={agent} />
        <Task jobs={[{ d: props.d, x: props.x }]} a={agent} leave={props.leave} />
      </>
    );
  return (
    <div className="min-w-0 space-y-3 rounded-xl border border-line bg-wash p-4">
      <h4 className="font-semibold">{s ? t("Try this skill") : t("Give this agent a task")}</h4>
      {s && agents.length > 0 && (
        <Field label={t("Ask an agent with access")}>
          <Select
            value={agent?.id ?? ""}
            onChange={setChosen}
            placeholder={t("Choose an agent")}
            options={agents.map((a) => ({ value: a.id, label: agentName(a) }))}
          />
        </Field>
      )}
      {agent ? (
        <Task
          key={[agent.id, props.x.version, s?.current?.id].join("/")}
          jobs={[{ d: props.d, x: props.x, skill: s }]}
          a={agent}
          leave={props.leave}
        />
      ) : (
        <p className="text-sm text-fg2">
          {s && !agents.length
            ? t("No active agent has access. Review access in View skill.")
            : t("This agent is no longer available.")}
        </p>
      )}
    </div>
  );
}

function repeats(r: RoutineRow, a: Agent) {
  return (
    r.workspace_id === a.workspace_id &&
    "prompt" in r.do &&
    !r.do.conversation_id &&
    r.state !== "finished" &&
    r.state !== "removed" &&
    !r.schedule.at &&
    (r.do.agent_id ? r.do.agent_id === a.id : a.lead)
  );
}
function changed(group: boolean) {
  return new EngineError({
    code: "conflict",
    message: group
      ? t("The set or agent changed. Reopen the set to check access and versions. Your message was not sent.")
      : t("The installation or agent changed. Reopen the package to review it."),
  });
}

export function Task({
  jobs,
  leave,
  a,
  group,
}: {
  jobs: [Job] | [SkillJob, ...SkillJob[]];
  leave?: () => void;
  a: Agent;
  group?: { area: string; example: string; choose: () => void; recipient: string };
}) {
  const { d, x, skill } = jobs[0];
  const requested = jobs.flatMap((j) =>
    j.skill?.current ? [{ id: j.skill.id, revision: j.skill.current.id }] : [],
  );
  const call = useCall();
  const start = useStartChat();
  const asleep = useAsleep();
  const owner = useOwner();
  const can = useCan();
  const [mode, setMode] = useState<"chat" | "repeat">();
  const review = useRef<AbortController>(null);
  useLayoutEffect(() => {
    if (mode !== "chat") return;
    const active = new AbortController();
    review.current = active;
    return () => active.abort();
  }, [mode, call]);
  const close = () => setMode(undefined);
  const sample = group?.example ?? prompt(d);
  // A draft belongs to a person, set and agent. It can be reopened after a
  // reinstall, but only from a fresh review of all the installed versions.
  const area = group
    ? [group.area, a.id].join("/")
    : ["market", x.installation, skill?.id ?? "agent", a.id].join("/");
  const key = useDraftKey(area);
  const hasDraft = useHasDraft(key);
  const schedule = !!owner && !skill && can("routines.list") && can("routines.save");
  const q = useOp("routines.list", {}, { topics: TOPICS, enabled: schedule });
  const existing = schedule && q.data?.filter((r) => repeats(r, a));
  const providers = useOp("providers.list", {}, { enabled: !!owner, topics: ["providers"] });
  const choices = useOp("providers.choices", {}, { enabled: !!owner, topics: ["providers"] });
  const provider = a.provider_id || choices.data?.default?.provider_id;
  const available = providers.data?.some((p) => (provider ? p.id === provider : p.default) && works(p));
  const name = group?.recipient ?? agentName(a);
  const verify = async (signal?: AbortSignal) => {
    const [who, checked] = await Promise.all([
      call("agents.get", { id: a.id }, signal),
      Promise.all(
        jobs.map(async ({ x, skill }) => {
          const [fresh, s] = await Promise.all([
            call("market.installation", { installation: x.installation }, signal),
            skill ? call("skills.get", { id: skill.id }, signal) : undefined,
          ]);
          return { fresh, s, x, skill };
        }),
      ),
    ]);
    if (
      who.id !== a.id ||
      who.workspace_id !== a.workspace_id ||
      who.state !== "active" ||
      who.hidden ||
      checked.some(
        ({ fresh, s, skill, x }) =>
          fresh.id !== x.id ||
          fresh.kind !== x.kind ||
          fresh.installation !== x.installation ||
          fresh.version !== x.version ||
          target(fresh) !== (skill?.id ?? a.id) ||
          (skill &&
            (!s ||
              s.id !== skill.id ||
              s.workspace_id !== a.workspace_id ||
              !s.current ||
              s.current.id !== skill.current?.id ||
              !hasSkill(who, s))),
      )
    )
      throw changed(!!group);
  };
  const openRoutine = (id: string) => {
    close();
    leave?.();
    openPanel("routine", id);
  };
  const ask = () => {
    const source = draftStore(key);
    group?.choose();
    source.refresh?.();
    const draft = source.get();
    if (
      sample &&
      !draft.text &&
      !draft.files.length &&
      !draft.saved.length &&
      !draft.unsaved &&
      !draft.tool &&
      !draft.tab &&
      !draft.skill &&
      draft.replyTo === undefined
    )
      source.set((prev) => ({ ...prev, text: sample }));
    setMode("chat");
  };
  const providerError = owner && (providers.error ?? choices.error);
  return (
    <>
      {!skill && (
        <div className="flex items-center gap-2 text-sm text-fg2">
          <Face agent={a} size={22} />
          {name}
        </div>
      )}
      {skill && sample && <p className="text-fg2">{sample}</p>}
      {asleep ? (
        <p className="text-sm text-mute">{t("Wake this workspace before assigning work.")}</p>
      ) : providerError ? (
        <ErrorNote error={providerError} />
      ) : owner && (!providers.data || !choices.data) ? (
        <Waiting />
      ) : owner && !available ? (
        <Button
          size="sm"
          onClick={() => {
            leave?.();
            go("/settings/ai");
          }}
        >
          {t("Connect an AI")}
        </Button>
      ) : (
        <div className="flex flex-wrap gap-2">
          {skill && (
            <Button kind="primary" size="sm" icon={MessageSquarePlus} onClick={ask}>
              {hasDraft ? t("Resume task draft") : group ? t("Use set in chat") : t("Try in chat")}
            </Button>
          )}
          {existing && !existing.length && !q.error && (
            <Button size="sm" icon={CalendarClock} onClick={() => setMode("repeat")}>
              {t("Set a schedule")}
            </Button>
          )}
        </div>
      )}
      {schedule && q.error && <ErrorNote error={q.error} onRetry={() => void q.refetch()} />}
      {existing &&
        existing.map((r) => (
          <div key={r.id} className="space-y-1 border-t border-line pt-3">
            <div className="flex flex-wrap items-center gap-2">
              <StateLabel words={states} state={r.state} />
              <span className="text-sm text-fg2">{whenOf(r)}</span>
            </div>
            <button
              className="text-left font-medium text-link hover:underline [overflow-wrap:anywhere]"
              onClick={() => openRoutine(r.id)}
            >
              {r.title}
            </button>
          </div>
        ))}
      {mode === "chat" && (
        <Dialog
          open
          width="lg"
          title={t("New chat with {name}", { name })}
          about={
            group
              ? t(
                  "Only the selected skills are available for the first reply. Edit the task or add a file before sending.",
                )
              : skill
                ? t("Ask {name} to use {skill}. Edit the task before sending.", { name, skill: skill.name })
                : t("Edit the task before sending. Your other chat drafts stay separate.")
          }
          onOpenChange={(o) => !o && close()}
        >
          {group && (
            <div className="mb-3 flex flex-wrap items-center gap-1.5">
              <ul aria-label={t("Skills for this task")} className="flex flex-wrap items-center gap-1.5">
                {jobs.map(({ d }) => (
                  <li className="rounded-lg bg-accent-soft px-2 py-1 text-sm text-accent-text" key={d.id}>
                    {ours(true, d.title)}
                  </li>
                ))}
              </ul>
              <details className="text-sm text-fg2 open:w-full">
                <summary className="cursor-pointer px-1 py-1 text-accent-ink">{t("Skill versions")}</summary>
                <ul className="mt-1 space-y-1 rounded-lg bg-wash px-3 py-2">
                  {jobs.map(
                    ({ d, skill }) =>
                      skill?.current && (
                        <li key={d.id} className="flex flex-wrap justify-between gap-x-3">
                          <span>{ours(true, d.title)}</span>
                          <span>
                            {t("Version {version}", { version: d.version })} ·{" "}
                            {t("Revision {n}", { n: skill.current.version })}
                          </span>
                        </li>
                      ),
                  )}
                </ul>
              </details>
            </div>
          )}
          <Composer
            draftKey={area}
            team={[a]}
            recipients={[a]}
            autoFocus
            placeholder={t("What should {name} work on?", { name })}
            onSend={async (draft) => {
              const signal = review.current?.signal;
              if (!signal || signal.aborted || asleep) throw changed(!!group);
              if (
                group &&
                (draft.skills?.length ||
                  draft.requested_tool ||
                  draft.browserExcerpt ||
                  draft.computer ||
                  draft.returnTo ||
                  draft.reply_to !== undefined ||
                  draft.to.some((id) => id !== a.id))
              )
                throw changed(true);
              if ((group || skill) && requested.length !== jobs.length) throw changed(!!group);
              await verify(signal);
              signal.throwIfAborted();
              if (group) {
                const files = draft.expect_files ?? [];
                if (files.length !== draft.files.length || files.some((f, i) => f.id !== draft.files[i]))
                  throw changed(true);
                const chat = await call("messages.start_with_skills", {
                  agent_id: a.id,
                  text: draft.text,
                  skills: requested.map((s) => s.id),
                  expect_skills: requested.map((s) => s.revision),
                  files,
                  choice: draft.choice,
                });
                // A late receipt still clears its parked draft if the person has left.
                if (!signal.aborted) go("/chat/" + chat.id);
                return;
              }
              await start(
                {
                  ...draft,
                  to: [a.id],
                  skills: skill ? requested.map((s) => s.id) : undefined,
                  expect_skills: skill ? requested.map((s) => s.revision) : undefined,
                },
                [a.id],
                { signal, opened: (chat) => go("/chat/" + chat.id) },
              );
            }}
          />
        </Dialog>
      )}
      {mode === "repeat" && schedule && (
        <EditRoutine
          assignment={{
            name,
            title: name,
            task: { agent_id: a.id, prompt: sample ?? "" },
            schedule: {
              cron:
                d.identity.kind === "built_in" && d.id === "weekly-reporter" ? "0 17 * * 5" : "0 9 * * 1-5",
            },
            verify: async () => {
              await verify();
              if ((await call("routines.list", {})).some((r) => repeats(r, a)))
                throw new EngineError({
                  code: "conflict",
                  message: t("This agent already has a schedule. Close this window to review it."),
                });
            },
          }}
          onClose={close}
          onSaved={openRoutine}
        />
      )}
    </>
  );
}
