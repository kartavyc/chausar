import { useState } from "react";
import { t } from "@/i18n";
import { Button, Field, Input, Select, Textarea } from "@/kit";
import {
  blank,
  columns,
  deliveries,
  identity,
  importPosts,
  maxBytes,
  maxPosts,
  metrics,
  names,
  parts,
  platforms,
  problem,
  tags,
  type Observation,
} from "./observations";

export function options(labels: Record<string, string>) {
  return Object.entries(labels).map(([value, label]) => ({ value, label: t(label) }));
}
export function Entry({
  rows,
  editing,
  context,
  save,
  cancel,
}: {
  rows: Observation[];
  editing?: Observation;
  context?: Observation;
  save: (o: Observation[]) => void;
  cancel: () => void;
}) {
  const [o, set] = useState<Observation>(
    () =>
      editing ??
      (context
        ? {
            ...blank,
            account: context.account,
            platform: context.platform,
            series: context.series,
            hours: context.hours,
            objective: context.objective,
          }
        : blank),
  );
  const [error, fail] = useState("");
  const change = (key: keyof Observation, value: string) => {
    fail("");
    set({ ...o, [key]: value });
  };
  function field(key: keyof Observation, label: string, values?: Record<string, string>) {
    return (
      <Field label={label} className="min-w-0">
        {values ? (
          <Select value={o[key]} onChange={(v) => change(key, v)} options={options(values)} />
        ) : (
          <Input
            value={o[key]}
            maxLength={80}
            type={key === "date" ? "date" : "text"}
            inputMode={key === "hours" || key === "count" ? "numeric" : undefined}
            onChange={(e) => change(key, e.target.value)}
          />
        )}
      </Field>
    );
  }
  function submit() {
    const post = { ...o, account: o.account.trim(), post: o.post.trim(), series: o.series.trim() };
    const why =
      problem(post) ??
      (rows.some((r) => r !== editing && identity(r) === identity(post)) &&
        t("This account already has that post ID. Edit the saved post instead."));
    if (why) return fail(why);
    if (!editing && rows.length >= maxPosts) return fail(t("Keep up to 500 posts in this study."));
    save([post]);
  }
  return (
    <div className="space-y-4">
      <p className="text-fg2">
        {t(
          "Group posts for the same audience, language, topic and format under one series. Use short IDs instead of links or post text.",
        )}
      </p>
      <div className="grid gap-3 sm:grid-cols-3">
        {field("account", t("Account handle"))}
        {field("platform", t("Platform"), platforms)}
        {field("series", t("Series name"))}
        {field("post", t("Post ID"))}
        {field("date", t("Posting date"))}
        {field("delivery", t("Distribution"), deliveries)}
      </div>
      <fieldset>
        <legend className="font-medium">{t("How the post works")}</legend>
        <p className="mb-2 text-fg2">
          {t("Describe the structure in order. Choose Absent only if you checked the entire post.")}
        </p>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
          {parts.map((key) => (
            <div key={key} className="min-w-0">
              {field(key, t(names[key]), tags[key])}
            </div>
          ))}
        </div>
      </fieldset>
      <div className="grid gap-3 sm:grid-cols-3">
        {field("objective", t("What you measured"), metrics)}
        {field("hours", t("Hours since posting"))}
        {field("count", t("Count at that time"))}
      </div>
      {error && (
        <p role="alert" className="text-fail">
          {error}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        {rows.length > 0 && (
          <Button kind="ghost" onClick={cancel}>
            {t("Cancel")}
          </Button>
        )}
        <Button kind="primary" onClick={submit}>
          {editing ? t("Save changes") : t("Add post")}
        </Button>
      </div>
    </div>
  );
}

export function Import({
  rows,
  save,
  cancel,
}: {
  rows: Observation[];
  save: (o: Observation[]) => void;
  cancel: () => void;
}) {
  const [text, edit] = useState("");
  const [error, fail] = useState("");
  const [busy, reading] = useState(false);
  async function read(file: File) {
    fail("");
    edit("");
    if (file.size > maxBytes) return fail(t("Use a CSV file up to 1 MB."));
    reading(true);
    try {
      edit(await file.text());
    } catch {
      fail(t("Could not read this file. Paste the rows instead."));
    } finally {
      reading(false);
    }
  }
  const lists = { platform: platforms, objective: metrics, delivery: deliveries, ...tags };
  return (
    <div className="space-y-3">
      <p>
        {t(
          "Paste spreadsheet rows with headings or open a CSV file. Use one series name for the same audience, language, topic and format.",
        )}
      </p>
      <code className="block select-all text-xs wrap-anywhere">{columns.join(",")}</code>
      <details>
        <summary className="cursor-pointer font-medium">{t("Column guide and allowed values")}</summary>
        <p className="my-2 text-fg2">
          {t(
            "Use a short post ID, YYYY-MM-DD, whole hours since posting and the count then. The last six columns are optional. Empty labels mean you couldn’t check.",
          )}
        </p>
        {Object.entries(lists).map(([k, list]) => (
          <p key={k} className="mb-1">
            <code>{k}</code> ·{" "}
            {options(list)
              .map((o) => o.value + " (" + o.label + ")")
              .join(", ")}
          </p>
        ))}
      </details>
      <Field label={t("Open CSV or TSV")}>
        <Input
          className="py-1"
          type="file"
          accept=".csv,.tsv"
          disabled={busy}
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            if (file) void read(file);
          }}
        />
      </Field>
      <Field label={t("Spreadsheet rows")}>
        <Textarea
          value={text}
          disabled={busy}
          maxRows={8}
          onChange={(e) => {
            fail("");
            edit(e.target.value);
          }}
        />
      </Field>
      {error && (
        <p role="alert" className="text-fail">
          {error}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        {rows.length > 0 && (
          <Button kind="ghost" onClick={cancel}>
            {t("Cancel")}
          </Button>
        )}
        <Button
          kind="primary"
          busy={busy}
          onClick={() => {
            try {
              save(importPosts(text, rows));
            } catch (e) {
              fail((e as Error).message);
            }
          }}
        >
          {t("Import posts")}
        </Button>
      </div>
    </div>
  );
}
