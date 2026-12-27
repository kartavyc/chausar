import { cardPage, firstCardPage, reportOf } from "./report-data";
import { Pin } from "lucide-react";
import { useState } from "react";
import type { Dashboard, Page, Query, TypeDef, Widget } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { withWidget } from "./edit-widget";
import { actions } from "./record-action";
import { Cells, choices, Conditions, privateTableNote } from "./records";

export function AddRecords({ kind, query }: { kind: TypeDef; query: Query }) {
  const [open, set] = useState<Query>();
  const can = useCan();
  if (!can("dashboards.save") || !can("dashboards.list") || !can("objects.type_get")) return null;
  return (
    <>
      <Button icon={Pin} size="sm" onClick={() => set({ ...query, limit: 25 })}>
        {t("Add live table")}
      </Button>
      {open && <Picker kind={kind} query={open} close={() => set(undefined)} />}
    </>
  );
}

type Original = { d: Dashboard; w: Widget };
export function ModifyRecords({ d, w, close }: Original & { close: () => void }) {
  // A save applies to the exact dashboard version that opened the editor.
  const [original] = useState({ d, w });
  const query = (original.w.query as { records: Query }).records;
  const kind = useOp("objects.type_get", { name: query.type }, { topics: ["object_types"] });
  if (kind.error || !kind.data)
    return (
      <Dialog open title={t("Edit live table")} onOpenChange={(o) => !o && close()}>
        {kind.error ? <ErrorNote error={kind.error} /> : <Waiting />}
      </Dialog>
    );
  return <Picker kind={kind.data} query={query} close={close} original={original} />;
}

function Picker({
  kind,
  query,
  close,
  original,
}: {
  kind: TypeDef;
  query: Query;
  close: () => void;
  original?: Original;
}) {
  const all = choices(kind);
  const prior = original?.w.options?.columns;
  const initialAction = original?.w.options?.change;
  const [action, setAction] = useState(typeof initialAction === "string" ? initialAction : "");
  const [columns, set] = useState<string[]>(() =>
    Array.isArray(prior)
      ? all.filter((f) => prior.includes(f.key)).map((f) => f.key)
      : all
          .filter((f) => f.important || f.required)
          .map((f) => f.key)
          .slice(0, 3),
  );
  const [target, choose] = useState<Dashboard | undefined>(original?.d);
  const [page, setPage] = useState(
    String(original?.d.pages.findIndex((p) => p.widgets?.some((w) => w.id === original.w.id)) ?? 0),
  );
  const [title, rename] = useState(original?.w.title ?? kind.plural);
  const [name, setName] = useState("");
  const [limit, show] = useState(String(query.limit ?? 50));
  const preview = useOp("objects.query", { ...query, limit: 4 }, { topics: ["objects"] });
  const boards = useOp("dashboards.list", {});
  const save = useAction("dashboards.save", { quiet: true });
  const changed = target && boards.data?.find((b) => b.id === target.id)?.version !== target.version;
  const selectedPage = target?.pages[Number(page)];
  const existing = reportOf(selectedPage) ? undefined : selectedPage;
  const fields = all.filter((f) => columns.includes(f.key));
  const editable = actions(kind, fields);
  const ready = !!(
    (!action || editable.some((f) => f.key === action)) &&
    boards.data &&
    preview.data &&
    !preview.error &&
    !boards.error &&
    !changed &&
    title.trim() &&
    (target ? existing : name.trim()) &&
    fields.length === columns.length
  );
  const submit = () => {
    if (!ready || save.isPending) return;
    const widget: Widget = {
      id: original?.w.id ?? crypto.randomUUID(),
      layout: original?.w.layout,
      kind: "records",
      title: title.trim(),
      query: { records: { ...query, limit: Number(limit) } },
      options: { columns: fields.map((f) => f.key), ...(action ? { change: action } : {}) },
    };
    const pages: Page[] = original
      ? withWidget(original.d, original.w.id!, widget)
      : target
        ? target.pages.map((p) => (p === existing ? { ...p, widgets: [...(p.widgets ?? []), widget] } : p))
        : [{ title: t("Overview"), widgets: [widget] }];
    save.mutate(
      { id: target?.id, version: target?.version, title: target?.title ?? name.trim(), pages },
      {
        onSuccess: (d) => {
          close();
          if (original) return;
          go(
            "/dashboards/" +
              encodeURIComponent(d.id) +
              "?page=" +
              encodeURIComponent(d.pages[Number(page)]?.id ?? ""),
          );
        },
      },
    );
  };
  return (
    <Dialog
      open
      width="lg"
      title={original ? t("Edit live table") : t("Add live table")}
      about={t(
        "The dashboard follows changes to these records. People with dashboard access can see your search and filters.",
      )}
      onOpenChange={(o) => !o && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={!ready || save.error?.code === "conflict"}
            busy={save.isPending}
            onClick={submit}
          >
            {original ? t("Save") : target ? t("Pin and open") : t("Create and open")}
          </Button>
        </>
      }
    >
      <fieldset
        disabled={save.isPending}
        className="grid min-w-0 grid-cols-2 items-start gap-5 narrow:grid-cols-1"
      >
        <div className="min-w-0 space-y-3">
          <div className="space-y-2 rounded-lg border border-line bg-bg p-3">
            <div className="flex flex-wrap items-center justify-between text-sm font-medium">
              <span>{t("Preview")}</span>
              {preview.data && !preview.error && (
                <span>{t("Matching records: {n}", { n: preview.data.total })}</span>
              )}
            </div>
            <Conditions kind={kind} query={query} />
            {preview.error ? (
              <ErrorNote error={preview.error} />
            ) : !preview.data ? (
              <Waiting rows={2} />
            ) : (
              <Cells kind={kind} rows={preview.data.rows ?? []} fields={fields} />
            )}
          </div>
          {!!all.length && (
            <fieldset className="min-w-0 space-y-2">
              <legend className="text-sm font-medium">{t("Extra columns (up to six)")}</legend>
              <div className="grid max-h-40 grid-cols-2 gap-3 overflow-auto p-1 text-sm">
                {all.map((f) => (
                  <Checkbox
                    key={f.key}
                    label={f.title}
                    checked={columns.includes(f.key)}
                    disabled={!columns.includes(f.key) && columns.length >= 6}
                    onChange={(on) => {
                      if (!on && action === f.key) setAction("");
                      set((before) => (on ? [...before, f.key] : before.filter((k) => k !== f.key)));
                    }}
                  />
                ))}
              </div>
            </fieldset>
          )}
        </div>
        <div className="min-w-0 space-y-3">
          <Field label={t("Title")}>
            <Input value={title} maxLength={120} onChange={(e) => rename(e.target.value)} />
          </Field>
          {(editable.length > 0 || !!action) && (
            <Field label={t("Edit directly in the table")}>
              <Select
                value={action || "@none"}
                onChange={(x) => setAction(x === "@none" ? "" : x)}
                options={[
                  { value: "@none", label: t("No quick edits") },
                  ...editable.map((f) => ({ value: f.key, label: f.title })),
                ]}
              />
            </Field>
          )}
          {action && (
            <p className="text-sm text-fg2">
              {t("Only people who can edit records can use this shortcut. Each change opens for review.")}
            </p>
          )}
          <Field label={t("Rows to show")}>
            <Select
              value={limit}
              onChange={show}
              options={[...new Set(["10", "25", "50", "100", String(query.limit ?? 50)])].map((value) => ({
                value,
                label: value,
              }))}
            />
          </Field>
          {boards.error ? (
            <ErrorNote error={boards.error} />
          ) : original ? null : !boards.data ? (
            <Waiting rows={2} />
          ) : (
            <>
              {boards.data.length > 0 && (
                <Field label={t("Destination")}>
                  <Select
                    value={target?.id ?? "new"}
                    onChange={(id) => {
                      const board = boards.data.find((b) => b.id === id);
                      choose(board);
                      setPage(firstCardPage(board));
                      save.reset();
                    }}
                    options={[
                      { value: "new", label: t("New dashboard") },
                      ...boards.data
                        .filter((d) => d.pages.some(cardPage))
                        .map((d) => ({ value: d.id, label: d.title })),
                    ]}
                  />
                </Field>
              )}
              {target ? (
                target.pages.length > 1 && (
                  <Field label={t("Page")}>
                    <Select
                      value={page}
                      onChange={setPage}
                      options={target.pages.map((p, i) => ({
                        value: String(i),
                        label: p.title,
                        disabled: !!reportOf(p),
                      }))}
                    />
                  </Field>
                )
              ) : (
                <Field label={t("Dashboard name")}>
                  <Input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
                </Field>
              )}
            </>
          )}
          <p className="text-sm text-fg2">{privateTableNote()}</p>
          {changed || save.error?.code === "conflict" ? (
            <div role="alert" className="space-y-2">
              <p>
                {original
                  ? t("The dashboard changed. Close this editor and open the latest table.")
                  : t("This dashboard changed. Check the latest pages before pinning.")}
              </p>
              {!original && (
                <Button
                  busy={boards.isFetching}
                  onClick={async () => {
                    const latest = await boards.refetch();
                    if (!latest.error) {
                      const board = latest.data?.find((d) => d.id === target?.id);
                      choose(board);
                      setPage(firstCardPage(board));
                      save.reset();
                    }
                  }}
                >
                  {t("Reload pages")}
                </Button>
              )}
            </div>
          ) : (
            save.error && <ErrorNote error={save.error} />
          )}
        </div>
      </fieldset>
    </Dialog>
  );
}
