/** Asks for what a run needs before it starts: the start form, or an example of what would set it off. */
import { useMemo, useState } from "react";
import type { WorkflowOffer } from "@/contracts";
import { type EngineError, useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Textarea, Waiting } from "@/kit";
import { MediaPrices } from "../workflow-media/cost";
import { routes } from "./preflight";
import type { Config, Def, Step } from "./model";
import { type Answers, Form, firstAnswers, unfilled } from "./question";
import { detail, nameOf } from "./words";
import type { Names } from "./names";

export type Ask = { dry: boolean; expectedHash?: string; until?: Step; from?: { node: string; run: string } };

export const starts = (def: Def) => def.nodes.filter((n) => n.kind === "trigger");
const manual = (n: Step | undefined) => ((n?.config as Config | undefined)?.on ?? "manual") === "manual";
/** Nothing to ask: it can simply start. */
export const ready = (def: Def) => {
  const all = starts(def);
  return all.length === 1 && manual(all[0]) && !(def.inputs ?? []).length;
};

export function StartDialog({
  id,
  def: current,
  ask,
  names,
  onClose,
  onStarted,
}: {
  id: string;
  def: Def;
  ask: Ask;
  names: Names;
  onClose: () => void;
  onStarted: (run: string) => void;
}) {
  // Keep the reviewed form and its hash together while the dialog is open.
  const [def] = useState(current);
  const ws = useWorkspace();
  const all = starts(def);
  const forms = all.filter(manual);
  const scheduled = all.filter((n) => n.config?.on === "schedule");
  const usable = ask.dry || !forms.length ? all : [...forms, ...scheduled];
  const [from, setFrom] = useState(usable[0]?.id ?? "");
  const start = all.find((n) => n.id === from);
  const form = manual(start);
  const useClock = !ask.dry && start?.config?.on === "schedule";
  const zone = (start?.config?.schedule as { timezone?: string } | undefined)?.timezone ?? ws.timezone;
  const fields = def.inputs ?? [];
  const [values, setValues] = useState<Answers>(() => firstAnswers(fields));
  const [example, setExample] = useState<Answers | null>(null);
  const [missing, setMissing] = useState<string | null>(null);
  const run = useAction("workflows.run", { quiet: true, onSuccess: (r) => onStarted(r.id) });
  const begin = () => {
    const gap = form && unfilled(fields, values);
    if (gap) return setMissing(t("Fill in “{field}” first.", { field: gap.label || gap.id }));
    run.mutate({
      id,
      definition: ask.dry ? def : undefined,
      expected_hash: ask.expectedHash,
      input: form ? values : useClock ? {} : (example ?? {}),
      dry_run: ask.dry,
      trigger_node: from || undefined,
      until_node: ask.until?.id,
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      // The first thing to fill in, or else the button that starts it, not the close button.
      onOpenAutoFocus={(e) => {
        const box = e.currentTarget as HTMLElement;
        const first =
          box.querySelector<HTMLElement>("input, textarea, select, [role=combobox]") ??
          box.querySelector<HTMLElement>("[data-start]");
        if (!first) return;
        e.preventDefault();
        first.focus();
      }}
      title={
        ask.until
          ? t("Try up to “{step}”", { step: nameOf(ask.until) })
          : ask.dry
            ? t("Try it")
            : t("Run it now")
      }
      about={
        ask.dry
          ? t("It looks things up for real. Messages, payments and changes are only shown, not made.")
          : t("This is a real run.")
      }
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" busy={run.isPending} onClick={begin} data-start>
            {ask.dry ? t("Try it") : t("Run it")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          begin();
        }}
      >
        {usable.length > 1 && (
          <Field label={t("Which start")}>
            <Select
              value={from}
              onChange={(v) => {
                setFrom(v);
                setExample(null);
              }}
              options={usable.map((n) => ({ value: n.id, label: detail(n, def, names) }))}
            />
          </Field>
        )}
        {useClock && start ? (
          <div className="rounded-lg border border-line bg-surface p-3">
            <p className="font-medium">{detail(start, def, names)}</p>
            <p className="mt-1 text-fg2">
              {t("Run once using the current time in {zone}. The schedule stays the same.", { zone })}
            </p>
          </div>
        ) : form ? (
          fields.length ? (
            <Form fields={fields} value={values} onChange={setValues} />
          ) : (
            <p className="text-mute">{t("It does not need anything from you.")}</p>
          )
        ) : (
          start && (
            <Example key={start.id} id={id} start={start} def={def} value={example} onChange={setExample} />
          )
        )}
        {!ask.dry && <MediaPrices settings={def.settings} steps={routes(def, from).steps} />}
        {missing && (
          <p role="alert" className="text-fail">
            {missing}
          </p>
        )}
        {run.error && <ErrorNote error={run.error as EngineError} />}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

type Leaf = { path: string[]; label: string; type: string; sample: unknown };
const leaves = (o: WorkflowOffer[], out: Leaf[] = [], above = ""): Leaf[] => {
  for (const x of o) {
    const label = above ? `${above}, ${x.label.toLowerCase()}` : x.label;
    if (x.parts?.length) leaves(x.parts, out, x.path === "trigger" ? "" : label);
    else if (x.path !== "trigger")
      out.push({ path: x.path.split(".").slice(1), label, type: x.type, sample: x.sample });
  }
  return out;
};
const put = (into: Answers, path: string[], v: unknown): Answers => {
  const [first = "", ...rest] = path;
  return { ...into, [first]: rest.length ? put((into[first] as Answers) ?? {}, rest, v) : v };
};

/** For a start that something else sets off: what came in last time, or made-up values. */
function Example({
  id,
  start,
  def,
  value,
  onChange,
}: {
  id: string;
  start: Step;
  def: Def;
  value: Answers | null;
  onChange: (v: Answers) => void;
}) {
  const next = def.edges.find((e) => e.from === start.id)?.to ?? start.id;
  const offers = useOp("workflows.values", { id, node_id: next, definition: def });
  const runs = useOp("workflows.runs", { workflow_id: id, trials: true, limit: 20 });
  const last = runs.data?.runs.find((r) => r.cause.source !== "manual" || r.state === "done");
  const lastRun = useOp("workflows.run_get", { id: last?.id ?? "" }, { enabled: Boolean(last) });
  const came = lastRun.data?.trigger_node === start.id ? (lastRun.data.input as Answers) : null;
  const all = useMemo(
    () =>
      leaves(offers.data?.find((g) => g.values.some((v) => v.path === "trigger"))?.values ?? []).slice(0, 14),
    [offers.data],
  );
  const [all_, setAll] = useState(false);
  if (offers.isLoading) return <Waiting rows={3} />;
  const now = value ?? {};
  const at = (p: string[]) => p.reduce<unknown>((v, k) => (v as Answers | undefined)?.[k], now);
  const shown = all_ ? all : all.slice(0, 6);
  return (
    <>
      <p className="text-fg2">{t("Give it an example of what would come in.")}</p>
      {came && (
        <Button className="self-start" onClick={() => onChange(came)}>
          {t("Use what came in last time")}
        </Button>
      )}
      {shown.map((l) => {
        const v = at(l.path);
        const text =
          v === undefined || v === null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
        const set = (s: string) => onChange(put(now, l.path, typed(s, l.type)));
        return (
          <Field key={l.path.join(".")} label={l.label} optional>
            {/^(text|body|message)$/.test(l.path.at(-1) ?? "") ? (
              <Textarea value={text} onChange={(e) => set(e.target.value)} />
            ) : (
              <Input value={text} onChange={(e) => set(e.target.value)} />
            )}
          </Field>
        );
      })}
      {all.length > shown.length && (
        <Button kind="ghost" size="sm" className="-ml-2 self-start" onClick={() => setAll(true)}>
          {t("Show more")}
        </Button>
      )}
    </>
  );
}
function typed(s: string, type: string): unknown {
  if (/number/.test(type)) return s.trim() && Number.isFinite(Number(s)) ? Number(s) : s;
  if (/yes or no/.test(type)) return /^(yes|true)$/i.test(s.trim());
  if (/^[[{]/.test(s.trim()))
    try {
      return JSON.parse(s);
    } catch {
      return s;
    }
  return s;
}
