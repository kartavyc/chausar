/** Live tables have no private copy. The engine reads and projects the
 * selected columns again under the viewer's own permissions. */
import { FolderInput, Pencil, Plus, TableProperties } from "lucide-react";
import { useState } from "react";
import type {
  Dashboard,
  FieldDef,
  Object as RecordRow,
  Query,
  QueryResult,
  TypeDef,
  Widget,
} from "@/contracts";
import { useOp, useStatus, useWorkspace } from "@/engine";
import { actions, ReviewCell, type Selection } from "./record-action";
import { RecordDialog } from "../records/form";
import { addWords, sayFilter } from "../records/kinds";
import { Value } from "../records/value";
import { t, tn } from "@/i18n";
import { Button, Table, Time, Waiting } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";

export const liveTables = (d: Dashboard) => d.pages.some((p) => p.widgets?.some((w) => w.kind === "records"));
export const privateTableNote = () =>
  t("Live tables stay in this workspace. Reports, shared snapshots and saved history leave them out.");
export const choices = (k: TypeDef) =>
  k.fields.filter(
    (f) =>
      !f.removed && f.key !== k.title_field && !["file", "json", "relation", "computed"].includes(f.kind),
  );

function view(q: Query) {
  const params = new URLSearchParams({ type: q.type });
  if (q.search) params.set("q", q.search);
  if (q.where?.length) params.set("f", JSON.stringify(q.where));
  const s = q.sort?.[0];
  if (s) params.set("sort", s.field + ":" + (s.dir ?? "asc"));
  return "/records?" + params.toString();
}

export function Conditions({ query, kind }: { query: Query; kind: TypeDef }) {
  if (!query.search && !query.where?.length) return null;
  return (
    <div className="flex flex-wrap gap-1.5 text-xs text-fg2">
      {query.search && (
        <span className="max-w-full rounded-md bg-inner px-2 py-1 wrap-anywhere">
          {t("Search for “{term}”", { term: query.search })}
        </span>
      )}
      {query.where?.map((f, i) => (
        <span key={i} className="max-w-full rounded-md bg-inner px-2 py-1 wrap-anywhere">
          {sayFilter(kind, f)}
        </span>
      ))}
    </div>
  );
}

export function Cells({
  kind,
  rows,
  fields,
  editable,
  action,
  change,
}: {
  kind: TypeDef;
  rows: RecordRow[];
  fields: FieldDef[];
  editable?: boolean;
  action?: FieldDef;
  change?: (row: RecordRow) => void;
}) {
  if (!rows.length) return <p className="text-sm text-mute">{t("No matching records")}</p>;
  return (
    <Table
      label={kind.plural}
      rows={rows}
      id={(r) => r.id}
      onOpen={editable ? (r) => openPanel("entry", r.id) : undefined}
      columns={[
        {
          id: "title",
          title: kind.fields.find((f) => f.key === kind.title_field)?.title ?? t("Name"),
          cell: (r) => r.title || t("Untitled"),
        },
        ...fields.map((f) => ({
          id: "field-" + f.key,
          title: f.title,
          cell: (r: RecordRow) =>
            action === f && change ? (
              <Button
                kind="ghost"
                size="sm"
                icon={Pencil}
                aria-label={t("Change {field} for {name}", {
                  field: f.title,
                  name: r.title || t("Untitled"),
                })}
                onClick={() => change(r)}
              >
                <Value f={f} v={r.fields[f.key]} />
              </Button>
            ) : (
              <Value f={f} v={r.fields[f.key]} />
            ),
        })),
        { id: "updated", title: t("Last change"), cell: (r) => <Time at={r.updated_at} /> },
      ]}
    />
  );
}

export function LiveTable({ w, data, presenting }: { w: Widget; data: unknown; presenting: boolean }) {
  const can = useCan();
  const online = useStatus().state === "online";
  const workspace = useWorkspace().id;
  const [selection, choose] = useState<Selection>();
  const [adding, setAdding] = useState(false);
  const q = (w.query as { records?: Query } | undefined)?.records;
  const allowed = online && can("objects.query") && can("objects.type_get") && can("dashboards.data");
  const schema = useOp(
    "objects.type_get",
    { name: q?.type ?? "" },
    { enabled: allowed && !!q?.type, topics: ["object_types"] },
  );
  const kind = schema.data;
  const value = data as QueryResult | undefined;
  const rows = value?.rows;
  const selected = w.options?.columns;
  const editable = !presenting && can("objects.get") && canOpen("entry");
  const unavailable = (
    <p role="status" className="text-sm text-mute">
      {t("This live table is unavailable. Check the connection, access and selected fields.")}
    </p>
  );
  if (!allowed || !q || schema.error || !Array.isArray(rows) || !Array.isArray(selected)) return unavailable;
  if (!kind) return <Waiting rows={2} />;
  const available = choices(kind);
  const fields = selected.flatMap((key) => available.filter((f) => f.key === key));
  if (
    kind.name !== q.type ||
    fields.length !== selected.length ||
    rows.some((r) => r.workspace_id !== workspace || r.type !== q.type)
  )
    return unavailable;
  const action =
    editable && can("objects.update")
      ? actions(kind, fields).find((f) => f.key === w.options?.change)
      : undefined;
  const add = editable && !kind.managed && !kind.managed_by && can("objects.create");
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2 text-sm text-fg2">
        <span className="flex items-center gap-1.5 font-medium">
          <TableProperties size={15} aria-hidden />
          {w.title === kind.plural ? t("Live table") : kind.plural}
        </span>
        <span className="mr-auto">
          {(value?.total ?? 0) > rows.length
            ? t("First {shown} of {n}", { shown: rows.length, n: value!.total })
            : tn(rows.length, "1 record", "{n} records")}
        </span>
        {editable && (
          <Button size="sm" onClick={() => go(view(q))}>
            {t("Open in Records")}
          </Button>
        )}
        {add && can("objects.import_file") && (
          <Button icon={FolderInput} size="sm" onClick={() => go("/records/files")}>
            {t("Client files")}
          </Button>
        )}
        {add && (
          <Button icon={Plus} kind="primary" size="sm" onClick={() => setAdding(true)}>
            {addWords(kind)}
          </Button>
        )}
      </div>
      {!presenting && <Conditions query={q} kind={kind} />}
      <Cells
        kind={kind}
        rows={rows}
        fields={fields}
        editable={editable}
        action={action}
        change={action ? (row) => choose({ row, field: action, schema: kind.version }) : undefined}
      />
      {selection && action && (
        <ReviewCell
          selection={selection}
          close={() => choose(undefined)}
          current={
            selection.field.key === action.key &&
            selection.schema === kind.version &&
            rows.some(
              (r) =>
                r.id === selection.row.id &&
                r.version === selection.row.version &&
                r.workspace_id === selection.row.workspace_id &&
                r.type === selection.row.type,
            )
          }
        />
      )}
      {add && adding && <RecordDialog kind={kind} close={() => setAdding(false)} />}
    </div>
  );
}
