import { useState } from "react";
import type { Connection, FieldDef, Object as Obj, TypeDef } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Field,
  Input,
  List,
  Load,
  Page,
  Row,
  Section,
  Select,
  StateLabel,
  Status,
  Textarea,
  toast,
} from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { PlaybookRecovery } from "./playbook-recovery";
import { around } from "./screen";
import { optionLabel } from "./words";

type View = {
  installation: string;
  playbook: string;
  version: string;
  title: string;
  state: string;
  explain: string;
  items: Item[];
  waiting_for: string[];
  connections: Need[];
  first_delivery: string[];
  error?: string | null;
  /** Its own rules that are not on now, in words from the rule. */
  off?: string[];
};
type Item = { key: string; kind: string; title: string; status: string; id?: string | null };
type Need = {
  connector: string;
  title: string;
  why: string;
  manual: string;
  optional: boolean;
  status: string;
};
type Input = { id: string; label: string; kind: string; required?: boolean };

const topics = [...around, "playbooks", "outreach", "approvals"];

/**
 * A business that was started from a playbook: whether it runs, what it still needs, the first
 * delivery step by step, its records, the things to start by hand, and switching it off or taking
 * it away with what stays said first.
 */
export default function Business({ params }: ScreenProps) {
  const view = useOp("playbooks.installation", { installation: params.id ?? "" }, { topics });
  return (
    <Load query={view} rows={8}>
      {(v) => <Inside v={v as unknown as View} again={() => void view.refetch()} />}
    </Load>
  );
}

/** Say which client a connected mailbox belongs to, without leaving the business. */
function Whose({
  accounts,
  connectors,
  types,
}: {
  accounts: Connection[];
  connectors: string[];
  types: { id: string; title: string }[];
}) {
  const kinds = useOp("playbooks.client_types", {}, { topics: ["playbooks"] });
  const client = types.find((x) =>
    ((kinds.data as { types?: { type: string }[] } | undefined)?.types ?? []).some((k) => k.type === x.id),
  );
  const shown = accounts.filter((a) => connectors.includes(a.connector) && a.state === "ready");
  const people = useOp(
    "objects.query",
    { type: client?.id ?? "", where: [], sort: [{ field: "updated_at", dir: "desc" }], limit: 200 },
    { topics, enabled: !!client },
  );
  const save = useAction("connections.belongs", { onSuccess: () => toast(t("Saved")) });
  if (!client || shown.length < 2) return null;
  const options = [
    { value: "", label: t("Yours") },
    ...((people.data?.rows ?? []) as Obj[]).map((r) => ({ value: r.id, label: r.title })),
  ];
  return (
    <div className="mt-4">
      <h3 className="mb-1 text-sm font-medium">{t("Whose mailbox is it?")}</h3>
      <p className="mb-2 text-sm text-mute">
        {t("A reminder for a client goes out from their own mailbox, never from another client's.")}
      </p>
      <List>
        {shown.map((a) => {
          const name = a.account?.email ?? a.account?.name ?? a.label;
          return (
            <Row
              key={a.id}
              title={<span className="font-normal">{name}</span>}
              meta={
                <Select
                  label={t("Whose is {name}?", { name })}
                  quiet
                  value={a.belongs_to?.type === client.id ? a.belongs_to.id : ""}
                  options={options}
                  disabled={save.isPending}
                  onChange={(id) => save.mutate({ id: a.id, to: id ? { type: client.id, id } : null })}
                />
              }
            />
          );
        })}
      </List>
    </div>
  );
}

function Inside({ v, again }: { v: View; again: () => void }) {
  const may = useMay("playbooks.activate");
  const mayPause = useMay("playbooks.pause");
  const mayRemove = useMay("playbooks.remove");
  // What it says now is read again at once, not when the next event happens to arrive.
  const activate = useAction("playbooks.activate", { onSuccess: again });
  const pause = useAction("playbooks.pause", { onSuccess: again });
  const [removing, setRemoving] = useState(false);
  const live = v.state !== "removed";
  const types = v.items.filter(
    (i) => i.kind === "object_type" && (i.status === "done" || i.status === "kept") && i.id,
  );
  const flows = v.items.filter((i) => i.kind === "workflow" && i.status === "done" && i.id);
  // Whether an account is there is asked of Connections now, not of what the install saw.
  const accounts = useOp("connections.list", {}, { topics });
  const ready = (connector: string) =>
    ((accounts.data ?? []) as { connector: string; state: string }[]).some(
      (a) => a.connector === connector && a.state === "ready",
    );
  const missing = v.connections.filter((c) => !ready(c.connector) && !c.optional);
  if (v.state === "changing") {
    return (
      <Page title={v.title} up={{ to: "/playbooks", label: t("Playbooks") }}>
        <div className="py-6">
          <Section title={t("Review interrupted version change")}>
            <PlaybookRecovery installation={v.installation} onResolved={again} />
          </Section>
        </div>
      </Page>
    );
  }
  return (
    <Page
      title={v.title}
      lead={<StateLabel state={v.state} />}
      up={{ to: "/playbooks", label: t("Playbooks") }}
      actions={
        live && (
          <>
            {v.state === "active" && mayPause && (
              <Button busy={pause.isPending} onClick={() => pause.mutate({ installation: v.installation })}>
                {t("Pause")}
              </Button>
            )}
            {(v.state === "installed" || v.state === "paused") && may && (
              <Button
                kind="primary"
                busy={activate.isPending}
                onClick={() => activate.mutate({ installation: v.installation })}
              >
                {v.state === "paused" ? t("Resume playbook") : t("Turn it on")}
              </Button>
            )}
            {v.state !== "active" && mayRemove && (
              <Button kind="ghost" onClick={() => setRemoving(true)}>
                {t("Remove")}
              </Button>
            )}
          </>
        )
      }
    >
      <div className="flex flex-col gap-8 py-6">
        {(v.off ?? []).map((x) => (
          <Status key={x} tone="trouble">
            {said(x)}
          </Status>
        ))}
        <p className="text-fg2">{said(v.explain)}</p>
        {v.error && <Status tone="trouble">{said(v.error)}</Status>}
        {v.state === "active" && mayRemove && (
          <p className="text-sm text-mute">{t("To remove it, pause it first.")}</p>
        )}

        {live && <Waiting flows={flows.map((f) => f.id ?? "")} types={types.map((x) => x.id ?? "")} />}

        {live && v.connections.length > 0 && (
          <Section title={t("What it needs")}>
            <List>
              {v.connections.map((c) => (
                <Row
                  key={c.connector}
                  title={<span className="font-normal">{c.title}</span>}
                  stack
                  sub={[c.why, ready(c.connector) ? null : c.manual].filter(Boolean).join(" ")}
                  meta={
                    ready(c.connector) ? (
                      <Status tone="done">{t("Connected")}</Status>
                    ) : (
                      <Button size="sm" onClick={() => openPanel("connector", c.connector)}>
                        {t("Connect")}
                      </Button>
                    )
                  }
                />
              ))}
            </List>
            {missing.length === 0 && (
              <p className="mt-2 text-sm text-mute">
                {t("A client's own mailbox is connected in Connections, then marked as theirs here.")}{" "}
                <button type="button" className="text-link" onClick={() => go("/connections")}>
                  {t("Open Connections")}
                </button>
              </p>
            )}
            {missing.length === 0 && (
              <Whose
                accounts={(accounts.data ?? []) as Connection[]}
                connectors={v.connections.map((c) => c.connector)}
                types={types.map((x) => ({ id: x.id ?? "", title: x.title }))}
              />
            )}
          </Section>
        )}

        {live && v.first_delivery.length > 0 && (
          <Section title={t("Your first delivery")}>
            <ol className="list-decimal space-y-1 pl-5 text-fg2">
              {v.first_delivery.map((x) => (
                <li key={x}>{x}</li>
              ))}
            </ol>
          </Section>
        )}

        {types.map((x) => (
          <Records key={x.key} type={x.id ?? ""} installation={v.installation} flows={flows} live={live} />
        ))}

        {live && flows.length > 0 && <Flows flows={flows} types={types.map((x) => x.id ?? "")} />}

        <Made v={v} />
      </div>
      {removing && <RemoveDialog v={v} onClose={() => setRemoving(false)} />}
    </Page>
  );
}

/** What its workflows ask the owner, answered here, and its messages waiting for a yes. */
function Waiting({ flows, types }: { flows: string[]; types: string[] }) {
  const asked = useOp("workflows.questions", {}, { topics });
  const prepared = useOp("outreach.prepared", { limit: 200 }, { topics });
  const answer = useAction("workflows.answer");
  const mine = (asked.data ?? []).filter((q) => flows.includes(q.workflow_id ?? ""));
  const messages = (prepared.data?.messages ?? []).filter((m) => m.about && types.includes(m.about.type));
  if (mine.length === 0 && messages.length === 0) return null;
  return (
    <Section title={t("Waiting for you")}>
      <List>
        {mine.map((q) => (
          <Row
            key={q.id}
            title={<span className="font-normal text-pretty">{q.question}</span>}
            stack
            sub={q.title}
            meta={
              <div className="flex flex-wrap justify-end gap-2">
                {(q.choices ?? []).map((c, i) => (
                  <Button
                    key={c.id ?? c.label}
                    size="sm"
                    kind={i === 0 ? "primary" : "plain"}
                    busy={answer.isPending && answer.variables?.choice === c.id}
                    onClick={() => answer.mutate({ id: q.id, choice: c.id ?? c.label })}
                  >
                    {c.label}
                  </Button>
                ))}
              </div>
            }
          />
        ))}
        {messages.length > 0 && (
          <Row
            title={tn(
              messages.length,
              "1 message waits for your approval",
              "{n} messages wait for your approval",
            )}
            sub={t("Nothing goes out until you have read it and said yes.")}
            stack
            meta={
              <Button size="sm" kind="primary" onClick={() => go("/outreach")}>
                {t("Read and approve")}
              </Button>
            }
          />
        )}
      </List>
    </Section>
  );
}

/** The records of one type the playbook made, newest first, with a way to add one by hand. */
function Records({ type, live }: { type: string; installation: string; flows: Item[]; live: boolean }) {
  const def = useOp("objects.type_get", { name: type });
  const rows = useOp("objects.query", { type, sort: [{ field: "updated_at", dir: "desc" }], limit: 20 });
  const [adding, setAdding] = useState(false);
  const d = def.data as TypeDef | undefined;
  if (!d) return null;
  const list = (rows.data?.rows ?? []) as Obj[];
  return (
    <Section
      title={d.plural}
      aside={
        live && (
          <Button size="sm" onClick={() => setAdding(true)}>
            {t("Add {thing}", { thing: d.title.toLowerCase() })}
          </Button>
        )
      }
    >
      {list.length === 0 ? (
        <p className="py-2 text-mute">{t("None yet.")}</p>
      ) : (
        <List>
          {list.map((o) => (
            <Row
              key={o.id}
              title={o.title}
              onOpen={() => openPanel("record", o.id)}
              meta={o.state ? <StateLabel state={o.state} words={stateWords(d)} /> : null}
            />
          ))}
        </List>
      )}
      {adding && <AddRecord d={d} onClose={() => setAdding(false)} />}
    </Section>
  );
}

const stateWords = (d: TypeDef) =>
  Object.fromEntries(
    (d.states?.states ?? []).map((s) => [s.name, ["quiet", s.title] as [string, string]]),
  ) as Parameters<typeof StateLabel>[0]["words"];

const ASKED: FieldDef["kind"][] = [
  "text",
  "long_text",
  "email",
  "phone",
  "url",
  "integer",
  "number",
  "select",
  "boolean",
  "date",
];

/** Add one record by hand: the fields a person can type, and where it stands now. */
function AddRecord({ d, onClose }: { d: TypeDef; onClose: () => void }) {
  const fields = d.fields.filter((f) => ASKED.includes(f.kind) && !f.removed && !f.written_by);
  const states = (d.states?.states ?? []).filter((s) => !s.terminal);
  const [values, setValues] = useState<Record<string, string>>({});
  const [state, setState] = useState<string | null>(null);
  const add = useAction("objects.create", {
    onSuccess: () => {
      toast(t("{thing} added", { thing: d.title }));
      onClose();
    },
  });
  const save = () => {
    const out: Record<string, unknown> = {};
    for (const f of fields) {
      const v = values[f.key]?.trim();
      if (!v) continue;
      out[f.key] =
        f.kind === "boolean" ? v === "true" : f.kind === "integer" || f.kind === "number" ? Number(v) : v;
    }
    add.mutate({ type: d.name, fields: out, state: state ?? undefined, origin: "owner" });
  };
  const gap = fields.find((f) => f.required && !values[f.key]?.trim());
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && onClose()}
      title={t("Add {thing}", { thing: d.title.toLowerCase() })}
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={add.isPending}
            why={gap ? t("Fill in “{field}” first.", { field: gap.title }) : undefined}
            onClick={save}
          >
            {t("Add")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (!gap) save();
        }}
      >
        {states.length > 1 && (
          <Field
            label={t("Where they are now")}
            hint={t("Someone you already work with can start further along.")}
          >
            <Select<string>
              value={state ?? states[0]?.name ?? null}
              onChange={setState}
              options={states.map((s) => ({ value: s.name, label: s.title }))}
            />
          </Field>
        )}
        {fields.map((f) => (
          <Field key={f.key} label={f.title} hint={f.help ?? undefined} optional={!f.required}>
            {f.kind === "select" || f.kind === "boolean" ? (
              <Select<string>
                value={values[f.key] || null}
                onChange={(v) => setValues((x) => ({ ...x, [f.key]: v }))}
                options={
                  f.kind === "boolean"
                    ? [
                        { value: "true", label: t("Yes") },
                        { value: "false", label: t("No") },
                      ]
                    : (f.options ?? []).map((o) => ({ value: o, label: optionLabel(o) }))
                }
              />
            ) : f.kind === "long_text" ? (
              <Textarea
                value={values[f.key] ?? ""}
                onChange={(e) => setValues((x) => ({ ...x, [f.key]: e.target.value }))}
              />
            ) : (
              <Input
                type={f.kind === "date" ? "date" : f.kind === "email" ? "email" : "text"}
                inputMode={f.kind === "integer" || f.kind === "number" ? "decimal" : undefined}
                value={values[f.key] ?? ""}
                onChange={(e) => setValues((x) => ({ ...x, [f.key]: e.target.value }))}
              />
            )}
          </Field>
        ))}
        {add.error && <Status tone="trouble">{said(add.error.message)}</Status>}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

/** The workflows a person starts by hand, each with what it asks for. */
function Flows({ flows, types }: { flows: Item[]; types: string[] }) {
  const [running, setRunning] = useState<Item | null>(null);
  return (
    <Section title={t("Start by hand")}>
      <List>
        {flows.map((f) => (
          <FlowRow key={f.key} f={f} onRun={() => setRunning(f)} />
        ))}
      </List>
      {running && <RunDialog f={running} types={types} onClose={() => setRunning(null)} />}
    </Section>
  );
}

function FlowRow({ f, onRun }: { f: Item; onRun: () => void }) {
  const w = useOp("workflows.get", { id: f.id ?? "" });
  const def = w.data?.definition;
  const manual = def?.nodes?.some(
    (n) => n.kind === "trigger" && ((n.config as { on?: string } | null)?.on ?? "manual") === "manual",
  );
  if (!w.data || !manual) return null;
  return (
    <Row
      title={w.data.title}
      stack
      sub={w.data.description || undefined}
      meta={
        <Button size="sm" onClick={onRun}>
          {t("Run")}
        </Button>
      }
    />
  );
}

/** Asks for a workflow's inputs; one named like a record type is picked from those records. */
function RunDialog({ f, types, onClose }: { f: Item; types: string[]; onClose: () => void }) {
  const w = useOp("workflows.get", { id: f.id ?? "" });
  const inputs = ((w.data?.definition as { inputs?: Input[] } | undefined)?.inputs ?? []) as Input[];
  const [values, setValues] = useState<Record<string, string>>({});
  const run = useAction("workflows.run", {
    onSuccess: (r) => {
      toast(t("Started: {title}", { title: w.data?.title ?? f.title }));
      onClose();
      go(`/workflows/runs/${r.id}`);
    },
  });
  const gap = inputs.find((i) => i.required && !values[i.id]?.trim());
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && onClose()}
      title={w.data?.title ?? f.title}
      about={t("This is a real run. Messages wait for your approval before they go.")}
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={run.isPending}
            why={gap ? t("Fill in “{field}” first.", { field: gap.label }) : undefined}
            onClick={() => run.mutate({ id: f.id ?? "", input: values })}
          >
            {t("Run it")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {inputs.length === 0 && <p className="text-mute">{t("It does not need anything from you.")}</p>}
        {inputs.map((i) => (
          <Field key={i.id} label={i.label} optional={!i.required}>
            <Value
              i={i}
              types={types}
              value={values[i.id] ?? ""}
              set={(v) => setValues((x) => ({ ...x, [i.id]: v }))}
            />
          </Field>
        ))}
        {run.error && <Status tone="trouble">{said(run.error.message)}</Status>}
      </div>
    </Dialog>
  );
}

function Value({
  i,
  types,
  value,
  set,
}: {
  i: Input;
  types: string[];
  value: string;
  set: (v: string) => void;
}) {
  const defs = useOp("objects.types", {});
  const type = (defs.data ?? []).find(
    (d) => types.includes(d.name) && d.title.toLowerCase() === i.label.toLowerCase(),
  );
  if (type) return <RecordPick type={type.name} value={value} set={set} />;
  if (i.kind === "long_text")
    return <Textarea rows={6} value={value} onChange={(e) => set(e.target.value)} />;
  return <Input value={value} onChange={(e) => set(e.target.value)} />;
}

function RecordPick({ type, value, set }: { type: string; value: string; set: (v: string) => void }) {
  const rows = useOp("objects.query", { type, sort: [{ field: "updated_at", dir: "desc" }], limit: 200 });
  return (
    <Select<string>
      value={value || null}
      onChange={set}
      options={((rows.data?.rows ?? []) as Obj[]).map((o) => ({ value: o.id, label: o.title }))}
    />
  );
}

const KIND: Record<string, string> = {
  object_type: "Record type",
  skill: "Skill",
  agent: "Agent",
  workflow: "Workflow",
  routine: "Routine",
  dashboard: "Dashboard",
  permission: "Permission",
};

/** Everything the install made, each opening where it lives. */
function Made({ v }: { v: View }) {
  return (
    <Section title={v.state === "removed" ? t("What happened to each part") : t("What it made")}>
      <List>
        {v.items.map((i) => {
          const open = i.status === "done" && i.id ? place(i.kind, i.id) : null;
          return (
            <Row
              key={i.key}
              title={<span className="font-normal">{i.title}</span>}
              sub={t(KIND[i.kind] ?? i.kind)}
              onOpen={open ?? undefined}
              meta={i.status === "done" ? null : <StateLabel state={i.status} />}
            />
          );
        })}
      </List>
    </Section>
  );
}

function place(kind: string, id: string): (() => void) | null {
  if (kind === "agent") return () => openPanel("agent", id);
  if (kind === "workflow") return () => go(`/workflows/${id}`);
  if (kind === "dashboard") return () => go(`/dashboards/${id}`);
  if (kind === "routine") return () => openPanel("routine", id);
  return null;
}

/** Removing says first what goes and what stays. */
function RemoveDialog({ v, onClose }: { v: View; onClose: () => void }) {
  const remove = useAction("playbooks.remove", { onSuccess: onClose });
  const goes = v.items.filter((i) => i.status === "done" && i.kind !== "object_type");
  const types = v.items.filter((i) => i.kind === "object_type" && i.status === "done");
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && onClose()}
      title={t("Remove {title}?", { title: v.title })}
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Keep it")}
          </Button>
          <Button
            kind="danger"
            busy={remove.isPending}
            onClick={() => remove.mutate({ installation: v.installation })}
          >
            {t("Remove")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div>
          <p className="mb-1 font-medium">{t("These go")}</p>
          <p className="text-fg2">{goes.map((i) => i.title).join(", ")}</p>
        </div>
        <div>
          <p className="mb-1 font-medium">{t("These stay")}</p>
          <ul className="list-disc space-y-1 pl-5 text-fg2">
            {types.length > 0 && (
              <li>
                {t("Your records and their kinds: {list}", { list: types.map((i) => i.title).join(", ") })}
              </li>
            )}
            <li>{t("The mailboxes and other accounts you connected; disconnect them in Connections.")}</li>
            <li>{t("Messages already sent, and what was recorded about them.")}</li>
          </ul>
        </div>
        {remove.error && <Status tone="trouble">{said(remove.error.message)}</Status>}
      </div>
    </Dialog>
  );
}
