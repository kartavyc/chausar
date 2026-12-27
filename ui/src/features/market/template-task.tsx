import { MessageSquarePlus } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Agent } from "@/contracts";
import { asError, useCall, useHasAll, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { ChatModel } from "@/features/chat/chat-model";
import { draftStore, useDraftKey, useHasDraft } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Field, Textarea, store, useStore } from "@/kit";
import { Markdown } from "@/kit/markdown";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { ours } from "./catalog-hi";
import { prompt } from "./examples";
import { templateChanged, templateReadiness, reviewedTools } from "./template-readiness";
import type { Detail, Installed } from "./words";

type Props = { d: Detail; x: Installed; agent: Agent };
const access = ["agents.ask", "runs.get", "market.installation", "market.installed"] as const;
export function TemplateTask(props: Props) {
  const can = useCan();
  const supported = useHasAll(access);
  const key = useDraftKey(["market", props.x.installation, "agent", props.agent.id].join("/"));
  if (!supported || !access.every(can)) return null;
  return <Task {...props} key={key} draftKey={key} />;
}

function Task({ d, x, agent, draftKey }: Props & { draftKey: string }) {
  const call = useCall();
  const asleep = useAsleep();
  const source = draftStore(draftKey);
  const hasDraft = useHasDraft(draftKey);
  const { text, choice } = useStore(source);
  const [settings] = useState(() => taskSettings(draftKey));
  const { selected, run, uncertain } = useStore(settings);
  const [opened, setOpen] = useState(false);
  const [ready, setReady] = useState<Awaited<ReturnType<typeof templateReadiness>>>();
  const [retry, again] = useState(0);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const [sending, send] = useState(false);
  const lifetime = useRef<AbortController>(null);
  const busy = useRef(false);
  const actualName = agentName(agent);
  const name = ours(d.identity.kind === "built_in" && actualName === d.title, actualName);
  const sample = prompt(d);
  const current = useOp("runs.get", { id: run ?? "" }, { enabled: !!run, topics: ["messages"] });
  const result = current.data;

  useLayoutEffect(() => {
    if (!opened) return;
    const active = new AbortController();
    lifetime.current = active;
    void templateReadiness(call, d, x, agent, active.signal).then(
      (result) => {
        if (!active.signal.aborted) setReady(result);
      },
      (e) => {
        if (!active.signal.aborted) setError(asError(e));
      },
    );
    return () => active.abort();
    // Only refresh on deliberate review. Changes while editing must be flagged at submit.
    // oxlint-disable-next-line eslint-plugin-react-hooks/exhaustive-deps
  }, [call, opened, retry]);

  const options = ready?.tools ?? reviewedTools(d, agent);
  const chosen = selected ?? options.map((tool) => tool.id);
  const invalid = chosen.some((id) => !options.some((tool) => tool.id === id));
  function open() {
    source.refresh?.();
    const draft = source.get();
    if (sample && !draft.text && !draft.files.length && !draft.saved.length && !draft.unsaved) {
      source.set((v) => ({ ...v, text: sample }));
    }
    setReady(undefined);
    setError(undefined);
    setOpen(true);
  }

  async function start() {
    const signal = lifetime.current?.signal;
    if (!signal || signal.aborted || busy.current || asleep || !ready || invalid || !text.trim()) return;
    const key = uncertain ?? crypto.randomUUID();
    busy.current = true;
    send(true);
    setError(undefined);
    try {
      const checked = await templateReadiness(call, d, x, agent, signal);
      signal.throwIfAborted();
      if (ready.revision !== checked.revision) throw templateChanged();
      const answer = await call("agents.ask", {
        agent_id: agent.id,
        title: t("First task with {name}", { name }),
        prompt: text.trim(),
        tools: [...chosen, ...(ready.dependencies.length ? ["skills.read"] : [])],
        choice,
        background: true,
        key,
      });
      settings.set((v) => ({ ...v, run: answer.run_id, uncertain: undefined }));
      source.set((v) => (v.text === text ? { ...v, text: "" } : v));
      if (!signal.aborted) setOpen(false);
    } catch (e) {
      const failure = asError(e);
      if (failure.code === "uncertain") settings.set((v) => ({ ...v, uncertain: key, selected: chosen }));
      if (!signal.aborted) setError(failure);
    } finally {
      busy.current = false;
      if (!signal.aborted) send(false);
    }
  }

  return (
    <section
      className="min-w-0 space-y-3 rounded-xl border border-line bg-wash p-4"
      aria-label={t("First task")}
    >
      <h4 className="font-semibold">{t("First task")}</h4>
      <p className="text-sm text-fg2">
        {sample ?? t("Choose the tools and review the task before it runs.")}
      </p>
      {asleep ? (
        <p className="text-sm text-mute">{t("Wake this workspace before assigning work.")}</p>
      ) : (
        <Button kind="primary" size="sm" icon={MessageSquarePlus} onClick={open}>
          {hasDraft ? t("Resume task draft") : t("Start first task")}
        </Button>
      )}
      {result?.workspace_id === agent.workspace_id && result.agent_id === agent.id && (
        <div className="space-y-2 border-t border-line pt-3">
          <Button size="sm" onClick={() => openPanel("run", result.id)}>
            {t("View task run")}
          </Button>
          {!result.ended_at && (
            <p role="status" className="text-sm text-fg2">
              {t("Task started")}
            </p>
          )}
          {result.result && <Markdown text={result.result} />}
          {result.error && <p role="alert">{said(result.error.message)}</p>}
        </div>
      )}
      {current.error && <ErrorNote error={current.error} />}
      {opened && (
        <Dialog
          open
          width="lg"
          title={t("First task with {name}", { name })}
          about={t("Choose the tools and review the task before it runs.")}
          onOpenChange={(on) => {
            if (!on && !busy.current) setOpen(false);
          }}
          actions={
            <>
              <Button onClick={() => setOpen(false)} disabled={sending}>
                {t("Close")}
              </Button>
              <Button
                kind="primary"
                busy={sending}
                disabled={!ready || (!!error && !uncertain) || invalid || asleep || !text.trim()}
                onClick={() => void start()}
              >
                {uncertain ? t("Check or retry task") : t("Run task")}
              </Button>
            </>
          }
        >
          <div className="min-w-0 space-y-4">
            {uncertain && (
              <p role="alert">{t("Could not confirm the task. Checking again uses the same request.")}</p>
            )}
            {error && (
              <ErrorNote
                error={error}
                onRetry={
                  uncertain
                    ? undefined
                    : () => {
                        setReady(undefined);
                        setError(undefined);
                        again((n) => n + 1);
                      }
                }
              />
            )}
            {!ready && !error ? (
              <p role="status">{t("Checking the installed package…")}</p>
            ) : (
              ready && (
                <>
                  <Field label={t("What to do")}>
                    <Textarea
                      value={text}
                      rows={3}
                      autoFocus
                      readOnly={sending || !!uncertain}
                      onChange={(e) => source.set((v) => ({ ...v, text: e.target.value }))}
                    />
                  </Field>
                  <ChatModel
                    team={[agent]}
                    choice={choice}
                    disabled={sending || !!uncertain}
                    onChoose={(choice) => source.set((v) => ({ ...v, choice }))}
                  />
                  <fieldset className="min-w-0 space-y-2">
                    <legend className="mb-2 font-medium">{t("Tools for this task")}</legend>
                    {invalid && (
                      <div role="alert" className="space-y-2">
                        <p>{t("Some selected tools are unavailable. Review the tool list again.")}</p>
                        <Button
                          size="sm"
                          disabled={!!uncertain}
                          onClick={() => settings.set((v) => ({ ...v, selected: [] }))}
                        >
                          {t("Clear selection")}
                        </Button>
                      </div>
                    )}
                    <div className="grid gap-2 sm:grid-cols-2">
                      {options.map((tool) => (
                        <Checkbox
                          key={tool.id}
                          disabled={sending || !!uncertain}
                          checked={chosen.includes(tool.id)}
                          label={said(tool.title)}
                          onChange={(yes) =>
                            settings.set((v) => ({
                              ...v,
                              selected: yes ? [...chosen, tool.id] : chosen.filter((id) => id !== tool.id),
                            }))
                          }
                        />
                      ))}
                    </div>
                    {!options.length && !ready.dependencies.length && (
                      <p className="text-sm text-fg2">{t("No tools are available for this task.")}</p>
                    )}
                  </fieldset>
                  {!!ready.dependencies.length && (
                    <div>
                      <p className="font-medium">{t("Required skills")}</p>
                      <ul className="list-disc space-y-1 pl-5 text-sm text-fg2">
                        {ready.dependencies.map((s) => (
                          <li key={s.id}>{ours(d.identity.kind === "built_in", s.title)}</li>
                        ))}
                      </ul>
                    </div>
                  )}
                </>
              )
            )}
          </div>
        </Dialog>
      )}
    </section>
  );
}

type Settings = { selected?: string[]; run?: string; uncertain?: string };
const saved = new Map<string, ReturnType<typeof store<Settings>>>();
function taskSettings(key: string) {
  let settings = saved.get(key);
  if (!settings) {
    settings = store<Settings>("chausar.market.task." + key, {});
    saved.set(key, settings);
  }
  return settings;
}
