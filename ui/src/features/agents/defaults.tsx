import { ChevronRight, SlidersHorizontal } from "lucide-react";
import { useState } from "react";
import type { Agent, NewAgentDefaults, Notify } from "@/contracts";
import { useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Select, Switch, toast } from "@/kit";
import { agentName } from "./names";
import { notifyWords } from "./notification-level";
import { Face } from "./use-agents";

type Settings = NewAgentDefaults;
type Option = keyof Settings;
const keys: Option[] = ["plan_first", "steer", "notify"];
function display(s: Settings, key: Option) {
  if (key === "plan_first") return s.plan_first ? t("Review the plan") : t("No plan required");
  if (key === "steer") return s.steer ? t("Join current work") : t("Wait until finished");
  return t(notifyWords[s.notify].title);
}

export function StartingChoices({ value, change }: { value: Settings; change: (v: Settings) => void }) {
  return (
    <div className="flex flex-col gap-4">
      <Switch
        label={t("Review the plan")}
        hint={t("Wait for my approval before making changes.")}
        checked={value.plan_first}
        onChange={(plan_first) => change({ ...value, plan_first })}
      />
      <Field
        label={t("New messages while busy")}
        hint={t("You can choose differently when sending a message.")}
      >
        <Select
          value={value.steer ? "join" : "wait"}
          onChange={(v) => change({ ...value, steer: v === "join" })}
          options={[
            { value: "join", label: t("Join current work") },
            { value: "wait", label: t("Wait until finished") },
          ]}
        />
      </Field>
      <Field label={t("Desktop notices")} hint={t(notifyWords[value.notify].about)}>
        <Select
          value={value.notify}
          onChange={(notify) => change({ ...value, notify })}
          options={(Object.keys(notifyWords) as Notify[]).map((v) => ({
            value: v,
            label: t(notifyWords[v].title),
          }))}
        />
      </Field>
    </div>
  );
}

export function AgentDefaults({ agents }: { agents: Agent[] }) {
  const available = useHas("agents.defaults");
  const defaults = useOp("agents.defaults", {}, { enabled: available, topics: ["workspaces"] });
  const ws = useWorkspace();
  const [open, show] = useState(false);
  if (!available) return null;
  if (defaults.error) return <ErrorNote error={defaults.error} onRetry={() => void defaults.refetch()} />;
  const data = defaults.data;
  if (!data) return null;
  return (
    <>
      <button
        type="button"
        onClick={() => show(true)}
        className="mb-4 flex w-full items-center gap-3 rounded-lg border border-line bg-surface p-3 text-left hover:bg-hover"
      >
        <SlidersHorizontal size={18} aria-hidden className="shrink-0 text-fg2" />
        <span className="min-w-0 flex-1">
          <span className="block font-medium">{t("Defaults for new agents")}</span>
          <span className="block text-sm text-fg2">
            {[
              display(data, "plan_first"),
              display(data, "steer"),
              t("Desktop notices · {choice}", { choice: display(data, "notify") }),
            ].join(" · ")}
          </span>
        </span>
        <ChevronRight size={16} aria-hidden className="shrink-0 text-mute" />
      </button>
      {open && <Edit key={ws.id} initial={data} agents={agents} close={() => show(false)} />}
    </>
  );
}

function Edit({ initial: loaded, agents, close }: { initial: Settings; agents: Agent[]; close: () => void }) {
  const { name } = useWorkspace();
  const [initial] = useState(loaded);
  const [value, change] = useState(initial);
  const [batch, setBatch] = useState(false);
  const save = useAction("agents.set_defaults", {
    quiet: true,
    onSuccess: () => {
      toast(t("Saved for new agents"));
      close();
    },
  });
  if (batch) return <Apply initial={initial} agents={agents} close={close} back={() => setBatch(false)} />;
  const dirty = keys.some((k) => value[k] !== initial[k]);
  return (
    <Dialog
      open
      title={t("Defaults for new agents")}
      onOpenChange={(v) => !v && close()}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={!dirty}
            onClick={() => save.mutate({ previous: initial, defaults: value })}
          >
            {t("Save defaults")}
          </Button>
        </>
      }
    >
      <p className="mb-5 text-sm text-fg2 wrap-anywhere">
        {t(
          "For agents you add in {workspace}. You can change these choices before adding each agent. Copies and imports keep their own settings.",
          { workspace: name },
        )}
      </p>
      <StartingChoices value={value} change={change} />
      <div className="mt-5 border-t border-line pt-4">
        <p className="mb-2 text-sm text-fg2">
          {t("Existing agents keep their settings unless you select them.")}
        </p>
        <Button size="sm" why={dirty && t("Save the defaults first")} onClick={() => setBatch(true)}>
          {t("Apply to existing agents")}
        </Button>
      </div>
      {save.error && <ErrorNote error={save.error} />}
    </Dialog>
  );
}

function current(a: Agent): Settings {
  return { plan_first: a.plan_first ?? false, steer: a.steer ?? true, notify: a.notify ?? "needs_you" };
}

function Apply({
  initial,
  agents,
  close,
  back,
}: {
  initial: Settings;
  agents: Agent[];
  close: () => void;
  back: () => void;
}) {
  const [settings, setSettings] = useState({ plan_first: initial.plan_first, steer: true, notify: true });
  const [picked, pick] = useState<string[]>([]);
  const apply = useAction("agents.apply_defaults", {
    quiet: true,
    onSuccess: (n) => {
      toast(tn(n, "Updated one agent", "Updated {n} agents"));
      close();
    },
  });
  const [snapshot] = useState(agents);
  const rows = snapshot.map((agent) => {
    const from = current(agent);
    const changes = keys.filter((k) => settings[k] && from[k] !== initial[k]);
    const eligible = !agent.run_id && changes.length > 0;
    return { agent, from, changes, eligible };
  });
  const eligible = rows.filter((x) => x.eligible).map((x) => x.agent.id);
  const targets = rows
    .filter((x) => x.eligible && picked.includes(x.agent.id))
    .map((x) => ({ id: x.agent.id, current: x.from }));
  const all = eligible.length > 0 && targets.length === eligible.length;
  return (
    <Dialog
      open
      title={t("Apply to existing agents")}
      onOpenChange={(v) => !v && close()}
      actions={
        <>
          <Button kind="ghost" onClick={back} disabled={apply.isPending}>
            {t("Back")}
          </Button>
          <Button
            kind="primary"
            disabled={!targets.length}
            busy={apply.isPending}
            onClick={() => apply.mutate({ expected: initial, agents: targets, ...settings })}
          >
            {tn(targets.length, "Update one agent", "Update {n} agents")}
          </Button>
        </>
      }
    >
      <p className="mb-4 text-sm text-fg2">
        {t(
          "Choose what to apply once. Agents with work in progress stay as they are. Only individual settings can remove plan approval.",
        )}
      </p>
      <fieldset className="flex flex-col gap-3 rounded-lg border border-line p-3 text-sm">
        {keys
          .filter((k) => k !== "plan_first" || initial.plan_first)
          .map((k) => (
            <Checkbox
              key={k}
              label={
                k === "notify"
                  ? t("Desktop notices · {choice}", { choice: display(initial, k) })
                  : display(initial, k)
              }
              checked={settings[k]}
              onChange={(v) => {
                setSettings({ ...settings, [k]: v });
                pick([]);
              }}
            />
          ))}
      </fieldset>
      <div className="mt-5 mb-2 text-sm">
        <Checkbox
          label={t("Select all with changes")}
          disabled={!eligible.length}
          checked={all || (targets.length ? "indeterminate" : false)}
          onChange={(v) => pick(v ? eligible : [])}
        />
      </div>
      <ul className="divide-y divide-line">
        {rows.map(({ agent, from, eligible, changes }) => (
          <li key={agent.id} className="flex items-center gap-3 py-3">
            <Face agent={agent} size={32} />
            <div className="min-w-0 flex-1 wrap-anywhere">
              <Checkbox
                label={agentName(agent)}
                checked={eligible && picked.includes(agent.id)}
                disabled={!eligible}
                onChange={(v) => pick(v ? [...picked, agent.id] : picked.filter((id) => id !== agent.id))}
              />
              <div className="ml-6 text-sm text-fg2">
                {agent.run_id
                  ? t("Work in progress")
                  : changes.length
                    ? changes.map((k) => (
                        <p key={k}>
                          {display(from, k)} → {display(initial, k)}
                        </p>
                      ))
                    : t("No changes")}
              </div>
            </div>
          </li>
        ))}
      </ul>
      {apply.error && <ErrorNote error={apply.error} />}
    </Dialog>
  );
}
