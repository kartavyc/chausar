import type { Query, RoutineCheck, ToolField, TypeDef, RoutinePreview } from "@/contracts";
import { useOp } from "@/engine";
import { OP_WORDS } from "@/features/records/kinds";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Select } from "@/kit";

const today = "{{today}}";
const marker = /^\{\{today(?:([+-])(\d{1,3})d)?\}\}$/;
export const pointer = (key: string) => "/" + key.replaceAll("~", "~0").replaceAll("/", "~1");

type Target = {
  path: string;
  label: string;
  value: string;
  set: (value: string) => RoutineCheck;
};

// Walk only the saved input. Never follow an entered path through an object's prototype.
function targets(check: RoutineCheck, fields: ToolField[], type?: TypeDef) {
  const out: Target[] = [];
  function visit(
    value: unknown,
    path: string,
    label: string,
    set: (v: unknown) => RoutineCheck,
    depth: number,
  ) {
    if (typeof value === "string") out.push({ path, label, value, set });
    if (depth >= 8 || !value || typeof value !== "object") return;
    for (const [k, item] of Object.entries(value)) {
      const replace = (v: unknown) =>
        set(Array.isArray(value) ? value.with(Number(k), v) : { ...value, [k]: v });
      visit(item, path + pointer(k), label ? label + " › " + k : k, replace, depth + 1);
    }
  }

  if (check.query) {
    const q = check.query as Query;
    if (typeof q.search === "string") {
      visit(q.search, "/search", t("Search"), (search) => ({ ...check, query: { ...q, search } }), 1);
    }
    const where = q.where ?? [];
    for (const [i, f] of where.entries()) {
      const name = type?.fields.find((x) => x.key === f.field)?.title ?? f.field;
      visit(
        f.value,
        `/where/${i}/value`,
        `${name} ${OP_WORDS[f.op]()}`,
        (value) => ({ ...check, query: { ...q, where: where.with(i, { ...f, value }) } }),
        3,
      );
    }
    for (const field of type?.fields ?? []) {
      if (field.kind !== "date" || field.removed || where.some((f) => f.field === field.key)) continue;
      out.push({
        path: `/where/${where.length}/value`,
        label: t("Filter by {field}", { field: field.title }),
        value: "",
        set: (value) => ({
          ...check,
          query: { ...q, where: [...where, { field: field.key, op: "eq", value }] },
        }),
      });
    }
  } else {
    const input = check.input ?? {};
    for (const key of new Set([...Object.keys(input), ...fields.map((f) => f.name)])) {
      const field = fields.find((f) => f.name === key);
      const v = input[key];
      const text = !field || (!field.options.length && ["text", "anything"].includes(field.type));
      if (!text && (typeof v !== "object" || !v)) continue;
      visit(
        v ?? "",
        pointer(key),
        field?.label ?? key,
        (value) => ({ ...check, input: { ...input, [key]: value } }),
        1,
      );
    }
  }
  return check.op?.trim() === "objects.query"
    ? out.filter((f) => f.path === "/search" || /^\/where\/\d+\/value(?:\/|$)/.test(f.path))
    : out;
}

export function CheckDates({
  check,
  schedule,
  fields,
  type,
  onChange,
}: {
  check: RoutineCheck;
  schedule: RoutinePreview;
  fields: ToolField[];
  type?: TypeDef;
  onChange: (check: RoutineCheck) => void;
}) {
  const paths = check.relative_dates ?? [];
  const all = targets(check, fields, type);
  const selected = paths.map((path) => all.find((f) => f.path === path && marker.test(f.value)));
  const available = all.filter((f) => !paths.includes(f.path));
  const fixedFilters = check.query ? available.filter((f) => f.value && f.path.startsWith("/where/")) : [];
  const preview = useOp(
    "routines.schedule_preview",
    { ...schedule, date_markers: selected.map((f) => f?.value ?? "") },
    { enabled: paths.length > 0 },
  );
  if (!paths.length && !available.length) return null;

  return (
    <div className="flex flex-col gap-3">
      {fixedFilters.map((f) => (
        <p key={f.path} className="text-sm text-fg2 wrap-anywhere">
          {f.label} {f.value}
        </p>
      ))}
      {available.length > 0 && (
        <Field
          label={t("Use a date that changes each run")}
          hint={t("Choose a value to replace with the scheduled day or a day before or after it.")}
        >
          <Select
            value=""
            placeholder={t("Choose a field")}
            options={available.map((f, i) => ({ value: String(i), label: f.label }))}
            onChange={(key) => {
              const field = available[Number(key)]!;
              onChange({ ...field.set(today), relative_dates: [...paths, field.path] });
            }}
          />
        </Field>
      )}
      {paths.map((path, i) => {
        const field = selected[i];
        const fixed = preview.data?.dates?.[i];
        const remaining = paths.filter((p) => p !== path);
        if (!field)
          return (
            <Button key={path} onClick={() => onChange({ ...check, relative_dates: remaining })}>
              {t("Remove missing date field {path}", { path })}
            </Button>
          );
        const offset = marker.exec(field.value);
        const direction = offset?.[1] ?? "same";
        const days = Number(offset?.[2] ?? 1);
        const change = (sign: string, count: number) =>
          onChange(field.set(sign === "same" ? today : `{{today${sign}${count}d}}`));
        return (
          <div key={path} className="space-y-1.5">
            <div className="flex flex-wrap items-end gap-2">
              <Field label={field.label} className="min-w-0 flex-1 wrap-anywhere">
                <Select
                  value={direction}
                  onChange={(v) => change(v, days)}
                  options={[
                    { value: "same", label: t("Scheduled day") },
                    { value: "-", label: t("Days before") },
                    { value: "+", label: t("Days after") },
                  ]}
                />
              </Field>
              {direction !== "same" && (
                <Field label={t("Number of days")} className="w-28">
                  <Input
                    type="number"
                    min={0}
                    max={999}
                    value={days}
                    onChange={(e) => {
                      const n = Number(e.target.value);
                      if (Number.isInteger(n) && n >= 0 && n <= 999) change(direction, n);
                    }}
                  />
                </Field>
              )}
            </div>
            {fixed && (
              <div className="flex flex-wrap items-center gap-x-2 text-sm">
                <span aria-live="polite">
                  {t("Next check · {date} · {zone}", { date: fixed, zone: preview.data!.timezone })}
                </span>
                <Button
                  kind="ghost"
                  size="sm"
                  onClick={() => onChange({ ...field.set(fixed), relative_dates: remaining })}
                >
                  {t("Keep this date fixed")}
                </Button>
              </div>
            )}
          </div>
        );
      })}
      {preview.error && <ErrorNote error={preview.error} />}
    </div>
  );
}
