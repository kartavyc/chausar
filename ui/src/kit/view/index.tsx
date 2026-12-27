import { useMemo, useState } from "react";
import { useFileUrl } from "@/engine";
import { useRun } from "./action";
import { t } from "@/i18n";
import { Button } from "../button";
import { Chart } from "../chart";
import { cx } from "../cx";
import { Checkbox, Field, Input, Select, Textarea } from "../field";
import { money, percent } from "../format";
import { List, Row } from "../list";
import { Markdown } from "../markdown";
import { Progress } from "../progress";
import { Status, type Tone, Tag } from "../status";
import { Table } from "../table";
import { type Press, type View as Spec, type ViewField, type ViewTone, isMoney, readView } from "./spec";

import { show } from "./cells";
import { DataView, type Explore } from "./explore";

export { show } from "./cells";
export { isMoney, readView } from "./spec";
export type { View as ViewSpec } from "./spec";

/** Draws a spec written by an agent, a dashboard or a report. */
export function View({ spec, explore }: { spec: unknown; explore?: Explore }) {
  const view = useMemo(() => readView(spec), [spec]);
  return <ViewBody view={view} explore={explore} />;
}

/** A view already read by readView, with any separate heading presented by its host. */
export function ViewBody({ view, explore }: { view: Spec | null; explore?: Explore }) {
  if (!view) return <p className="text-sm text-mute">{t("This view could not be shown.")}</p>;
  return <Node explore={explore} v={view} />;
}

const toneOf: Record<ViewTone, Tone> = {
  neutral: "quiet",
  info: "quiet",
  good: "done",
  warn: "needs",
  bad: "trouble",
};
const inkOf: Record<ViewTone, string> = {
  neutral: "text-fg2",
  info: "text-fg2",
  good: "text-done",
  warn: "text-wait-strong",
  bad: "text-fail",
};
const small = new Set(["button", "badge", "stat"]);

function child(explore: Explore | undefined, i: number) {
  return explore?.pin
    ? { ...explore, path: [...(explore.path ?? []), i + (explore.firstChild ?? 0)], firstChild: undefined }
    : explore;
}

function Node({ v, explore }: { v: Spec; explore?: Explore }) {
  switch (v.type) {
    case "stack":
      return (
        <div className="flex min-w-0 flex-col gap-4">
          {v.items.map((c, i) => (
            <Node key={i} explore={child(explore, i)} v={c} />
          ))}
        </div>
      );
    case "row": {
      const buttons = v.items.every((c) => c.type === "button");
      return (
        <div className={cx("flex flex-wrap items-start", buttons ? "gap-2" : "gap-x-8 gap-y-4")}>
          {v.items.map((c, i) => (
            <div key={i} className={cx("min-w-0", !small.has(c.type) && "flex-1 basis-56")}>
              <Node explore={child(explore, i)} v={c} />
            </div>
          ))}
        </div>
      );
    }
    case "text":
      return v.size === "heading" ? (
        <h3 className="text-lg font-semibold">{v.text}</h3>
      ) : (
        <Markdown
          text={v.text}
          className={cx(v.size === "small" && "text-sm text-fg2", v.tone && inkOf[v.tone])}
        />
      );
    case "stat":
      return <Stat label={v.label} value={v.value} delta={v.delta} tone={v.tone} hint={v.hint} />;
    case "table":
      if (explore) return <DataView v={v} explore={explore} />;
      return (
        <Table<Record<string, unknown>>
          label={t("Table")}
          rows={v.rows.map((r, i) => ({ ...r, "#": i }))}
          id={(r) => String(r["#"])}
          className="max-h-80"
          columns={v.columns.map((c) => ({
            id: c.key,
            title: c.label,
            align: c.numeric || v.rows.some((r) => isMoney(r[c.key])) ? "right" : "left",
            cell: (r) => show(r[c.key]),
            sort: (r) => {
              const x = r[c.key];
              return isMoney(x) ? x.minor : typeof x === "number" ? x : show(x);
            },
          }))}
        />
      );
    case "chart": {
      if (explore) return <DataView v={v} explore={explore} />;
      // Money in a chart is plain numbers to the axis and full amounts in the reading.
      const first = v.data.map((d) => d[v.series[0]?.key ?? ""]).find(isMoney);
      const num = (x: unknown) => (isMoney(x) ? x.minor : typeof x === "number" ? x : null);
      return (
        <Chart
          kind={v.kind}
          label={v.series.map((s) => s.label).join(", ")}
          labels={v.data.map((d) => show(d[v.x]))}
          series={v.series
            .slice(0, 5)
            .map((s) => ({ name: s.label, values: v.data.map((d) => num(d[s.key])) }))}
          format={first && ((n) => money({ minor: n, currency: first.currency }))}
          tick={first && ((n) => money({ minor: n, currency: first.currency }, { compact: true }))}
        />
      );
    }
    case "list":
      return (
        <List>
          {v.items.map((i, n) => (
            <Row
              key={n}
              lead={v.ordered && <span className="nums text-sm text-mute">{n + 1}</span>}
              title={i.title}
              sub={i.text}
              meta={i.badge && <Tag>{i.badge}</Tag>}
              showActions
              actions={i.press && <PressButton label={i.press.does ?? t("Open")} press={i.press} size="sm" />}
            />
          ))}
        </List>
      );
    case "form":
      return <ViewForm key={JSON.stringify(v)} v={v} />;
    case "button":
      return <PressButton label={v.label} press={v.press} />;
    case "image":
      return <Picture id={v.file_id} alt={v.alt} />;
    case "progress": {
      const part = Math.min(1, Math.max(0, v.value / v.max));
      return (
        <div className="flex flex-col gap-1.5">
          <span className="flex justify-between text-sm text-fg2">
            {v.label} <span className="nums">{percent(part)}</span>
          </span>
          <Progress value={v.value} of={v.max} label={v.label} />
        </div>
      );
    }
    case "badge":
      return <Status tone={toneOf[v.tone]}>{v.label}</Status>;
  }
}

/** One number worth knowing, what it is, and how it moved. */
export function Stat({
  label,
  value,
  delta,
  tone,
  hint,
}: {
  label: string;
  value: string;
  delta?: string;
  tone?: ViewTone;
  hint?: string;
}) {
  return (
    <div className="min-w-24">
      <p className="text-sm text-fg2">{label}</p>
      <p className="mt-0.5 text-xl font-semibold">{value}</p>
      {(delta || hint) && (
        <p className="nums text-sm text-mute">
          {delta && <span className={inkOf[tone ?? "neutral"]}>{delta} </span>}
          {hint}
        </p>
      )}
    </div>
  );
}

export function Picture({
  id,
  alt,
  className,
  version,
}: {
  id: string;
  alt: string;
  className?: string;
  version?: number | null;
}) {
  const { url, error } = useFileUrl(id, version);
  if (error && version != null)
    return <p className="text-sm text-mute">{t("This version is unavailable.")}</p>;
  if (error) return <p className="text-sm text-mute">{alt || t("This picture is no longer there.")}</p>;
  return url ? (
    <img
      src={url}
      alt={alt}
      className={cx("max-h-96 max-w-full rounded-md border border-line object-contain", className)}
    />
  ) : (
    <span className={cx("skeleton block h-40 w-full max-w-sm", className)} />
  );
}

function PressButton({ label, press, size }: { label: string; press: Press; size?: "sm" }) {
  const action = useRun(press);
  return (
    <div className="min-w-0">
      <Button
        size={size}
        busy={action.busy}
        disabled={action.locked}
        why={action.reason}
        onClick={() => void action.run(press.input)}
      >
        {label}
      </Button>
      {action.label && action.label !== label && (
        <span className="ml-2 text-xs text-mute">{action.label}</span>
      )}
      {action.receipt}
    </div>
  );
}

type Filled = Record<string, string | boolean | string[]>;
const start = (f: ViewField): Filled[string] =>
  f.kind === "checkbox"
    ? f.value === true
    : f.kind === "multi_select"
      ? Array.isArray(f.value)
        ? f.value.map(String)
        : []
      : f.value === null || f.value === undefined
        ? ""
        : String(f.value);

function ViewForm({ v }: { v: Extract<Spec, { type: "form" }> }) {
  const action = useRun(v.submit);
  const [value, setValue] = useState<Filled>(() =>
    Object.fromEntries(v.fields.map((f) => [f.name, start(f)])),
  );
  const set = (name: string, x: Filled[string]) => setValue((s) => ({ ...s, [name]: x }));
  const missing = v.fields.find((f) => {
    if (!f.required) return false;
    const x = value[f.name];
    return x === false || !x?.toString().trim();
  });
  const invalid = v.fields.find((f) => {
    const x = value[f.name];
    return (
      f.kind === "number" &&
      typeof x === "string" &&
      x.trim() &&
      (!/^[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)$/.test(x.trim()) || !Number.isFinite(Number(x)))
    );
  });
  const problem =
    action.reason ||
    (missing
      ? t("{field} is needed.", { field: missing.label })
      : invalid
        ? t("Enter a valid number for {field}.", { field: invalid.label })
        : undefined);
  const submit = () => {
    const typed = v.fields.map((f) => {
      const x = value[f.name];
      return [f.name, f.kind === "number" ? (String(x).trim() === "" ? null : Number(x)) : x];
    });
    void action.run(
      { ...v.submit.input, ...Object.fromEntries(typed) },
      v.fields.some((f) => f.value != null),
    );
  };
  return (
    <form
      className="flex max-w-md flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (!problem && !action.busy && !action.locked) submit();
      }}
    >
      <fieldset className="flex min-w-0 flex-col gap-4" disabled={action.busy || action.locked}>
        {v.fields.map((f) => (
          <FieldFor key={f.name} f={f} value={value[f.name] ?? ""} set={(x) => set(f.name, x)} />
        ))}
      </fieldset>
      {invalid && (
        <p role="alert" className="text-sm text-fail">
          {t("Enter a valid number for {field}.", { field: invalid.label })}
        </p>
      )}
      {action.label && action.label !== v.label && <span className="text-xs text-mute">{action.label}</span>}
      <Button
        kind="primary"
        type="submit"
        className="self-start"
        busy={action.busy}
        disabled={action.locked}
        why={problem}
      >
        {v.label}
      </Button>
      {action.receipt}
    </form>
  );
}
const types: Partial<Record<ViewField["kind"], string>> = { date: "date", email: "email", phone: "tel" };
function FieldFor({
  f,
  value,
  set,
}: {
  f: ViewField;
  value: Filled[string];
  set: (v: Filled[string]) => void;
}) {
  if (f.kind === "checkbox") return <Checkbox label={f.label} checked={value === true} onChange={set} />;
  if (f.kind === "multi_select") {
    const on = Array.isArray(value) ? value : [];
    return (
      <fieldset className="flex flex-col gap-1.5">
        <legend className="mb-1.5 font-medium">{f.label}</legend>
        {f.options.map((o) => (
          <Checkbox
            key={o}
            label={o}
            checked={on.includes(o)}
            onChange={(yes) => set(yes ? [...on, o] : on.filter((x) => x !== o))}
          />
        ))}
      </fieldset>
    );
  }
  const text = typeof value === "string" ? value : "";
  return (
    <Field label={f.label} optional={!f.required} hint={f.hint}>
      {f.kind === "select" ? (
        <Select value={text} onChange={set} options={f.options.map((o) => ({ value: o, label: o }))} />
      ) : f.kind === "long_text" ? (
        <Textarea value={text} onChange={(e) => set(e.target.value)} />
      ) : (
        <Input
          type={types[f.kind]}
          value={text}
          inputMode={f.kind === "number" ? "decimal" : undefined}
          onChange={(e) => set(e.target.value)}
        />
      )}
    </Field>
  );
}
