/** Live tables have no private copy. The engine reads and projects the
 * selected columns again under the viewer's own permissions. */
import { FolderInput, Pencil, Plus, TableProperties } from "lucide-react";
import { useRef, useState } from "react";
import type {
  Dashboard,
  FieldDef,
  Object as RecordRow,
  PageListGrant,
  Query,
  QueryResult,
  TypeDef,
  Widget,
} from "@/contracts";
import { useOp, useStatus, useWorkspace } from "@/engine";
import { Board } from "./board";
import { actions, ReviewCell, type Selection } from "./record-action";
import { RecordDialog } from "../records/form";
import { addWords, sayFilter } from "../records/kinds";
import { Value } from "../records/value";
import { t, tn } from "@/i18n";
import { Button, Segmented, Table, Time, Waiting } from "@/kit";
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
  only,
}: {
  kind: TypeDef;
  rows: RecordRow[];
  fields: FieldDef[];
  editable?: boolean;
  action?: FieldDef;
  change?: (row: RecordRow) => void;
  only?: unknown;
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
            action === f && change && (only == null || only !== r.fields[f.key]) ? (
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

/** The last change saved here, kept only while this table is on screen. */
type Changed = { row: RecordRow; field: string; schema: TypeDef["version"]; was: unknown; undone?: boolean };

/** The review offers only the field's own values, so emptiness cannot be put back. */
const restorable = (field: FieldDef, was: unknown) =>
  field.kind === "boolean" ? typeof was === "boolean" : !!field.options?.includes(was as string);

export function LiveTable({
  w,
  data,
  presenting,
  grant,
}: {
  w: Widget;
  data: unknown;
  presenting: boolean;
  grant?: PageListGrant;
}) {
  const can = useCan();
  const online = useStatus().state === "online";
  const workspace = useWorkspace().id;
  const [selection, choose] = useState<Selection>();
  const [adding, setAdding] = useState(false);
  const [layout, setLayout] = useState<"table" | "board">("table");
  const [changed, setChanged] = useState<Changed>();
  const back = useRef<HTMLElement | null>(null);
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
  const editable = !presenting && !grant && can("objects.get") && canOpen("entry");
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
  const sharedEdit =
    grant &&
    grant.widget === w.id &&
    grant.schema === kind.version &&
    grant.field === w.options?.change &&
    can("dashboards.page_update_record");
  const action =
    (editable || sharedEdit) && can("objects.update")
      ? actions(kind, fields).find((f) => f.key === w.options?.change)
      : undefined;
  const add = editable && !kind.managed && !kind.managed_by && can("objects.create");
  const columns = editable && action?.kind === "select";
  const newer = (than: RecordRow) => rows.some((r) => r.id === than.id && r.version > than.version);
  const last =
    action &&
    changed &&
    changed.field === action.key &&
    changed.schema === kind.version &&
    changed.row.workspace_id === workspace &&
    (changed.undone || !newer(changed.row))
      ? changed
      : undefined;
  const review = (row: RecordRow, to?: string, from: HTMLElement | null = null) => {
    if (!action) return;
    back.current = from;
    setChanged(undefined);
    choose({ row, field: action, schema: kind.version, to, grant });
  };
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
      {columns && (
        <Segmented
          label={t("Show records as")}
          value={layout}
          onChange={setLayout}
          options={[
            { value: "table", label: t("Table") },
            { value: "board", label: t("Board") },
          ]}
        />
      )}
      {columns && layout === "board" ? (
        <Board
          kind={kind}
          rows={rows}
          field={action}
          details={fields.filter((f) => f !== action)}
          move={review}
        />
      ) : (
        <Cells
          kind={kind}
          rows={rows}
          fields={fields}
          editable={editable}
          action={action}
          only={(grant as (PageListGrant & { edit_value?: unknown }) | undefined)?.edit_value}
          change={action ? (row) => review(row) : undefined}
        />
      )}
      {last && (
        <div
          // Saving can move a card or drop it from the list. The keyboard lands here.
          ref={(el) => {
            if (el) back.current = el;
          }}
          tabIndex={-1}
          role="status"
          className="flex flex-wrap items-center gap-2 text-sm text-fg2"
        >
          <span className="min-w-0 wrap-anywhere">
            {last.undone
              ? t("Change undone")
              : t("{field} saved for {name}", {
                  field: action!.title,
                  name: last.row.title || t("Untitled"),
                })}
          </span>
          {!last.undone && restorable(action!, last.was) && (
            <Button
              size="sm"
              onClick={() =>
                choose({
                  row: last.row,
                  field: action!,
                  schema: kind.version,
                  to: String(last.was),
                  undo: true,
                })
              }
            >
              {t("Undo")}
            </Button>
          )}
        </div>
      )}
      {selection && action && (
        <ReviewCell
          selection={selection}
          close={() => choose(undefined)}
          returnTo={back}
          saved={(record) =>
            setChanged({
              row: record,
              field: selection.field.key,
              schema: selection.schema,
              was: selection.row.fields[selection.field.key],
              undone: selection.undo,
            })
          }
          current={
            selection.grant?.revision === grant?.revision &&
            selection.field.key === action.key &&
            selection.schema === kind.version &&
            // A changed record may have left this list. The engine still checks its version.
            (selection.undo
              ? selection.row.workspace_id === workspace && !newer(selection.row)
              : rows.some(
                  (r) =>
                    r.id === selection.row.id &&
                    r.version === selection.row.version &&
                    r.workspace_id === selection.row.workspace_id &&
                    r.type === selection.row.type,
                ))
          }
        />
      )}
      {add && adding && <RecordDialog kind={kind} close={() => setAdding(false)} />}
    </div>
  );
}
