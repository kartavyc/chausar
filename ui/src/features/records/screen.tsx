/** Every kind of record, in one list driven by the kind: filters, saved views, and a way to add one. */
import { Download, Filter as FilterIcon, MoreHorizontal, Plus } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { Filter, Query, TypeDef } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  IconButton,
  Load,
  Menu,
  Page,
  SearchField,
  Select,
  StateLabel,
  Table,
  Waiting,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useMay, useOwner } from "@/shell/role";
import { go, Link, useQueryValue } from "@/shell/router";
import { leadSource } from "../customers/words";
import { AddRecords } from "../dashboards/add-records";
import { AgentTableNote, AgentTables } from "./agent-tables";
import { Chips, FilterDialog } from "./filters";
import { RecordDialog } from "./form";
import { addWords, columns, fieldName, placeOf, stateWords, useKinds } from "./kinds";
import { AddField, NewKind } from "./schema";
import { type Look, ViewsMenu } from "./views";
import { Value, plain } from "./value";

const SORTABLE = new Set([
  "text",
  "email",
  "phone",
  "url",
  "select",
  "integer",
  "number",
  "money",
  "date",
  "boolean",
]);

function parse(raw: string | null): Filter[] {
  if (!raw) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v as Filter[]) : [];
  } catch {
    return [];
  }
}

export default function RecordsScreen() {
  const can = useCan();
  if (!can("objects.types") || !can("objects.get") || !can("objects.query"))
    return (
      <Page title={t("Records")}>
        <p>{t("This table is unavailable.")}</p>
      </Page>
    );
  return <Records />;
}

function Records() {
  const { kinds, isLoading, error, refetch } = useKinds();
  const [named, setNamed] = useQueryValue("type");
  const [q, setQ] = useQueryValue("q");
  const [filters, setF] = useQueryValue("f");
  const [order, setS] = useQueryValue("sort");
  const [making, setMaking] = useState(false);
  // Old saved links sometimes omitted the implicit customer type. Never
  // substitute another kind for an explicitly requested, unavailable table.
  const requested = named ?? (q || filters || order ? "customer" : null);
  useEffect(() => {
    if (named === null && requested) setNamed(requested);
  }, [named, requested, setNamed]);
  const kind = kinds.find((k) => k.name === requested);
  const mayImport = useMay("objects.imports");
  const files = useHas("objects.imports") && mayImport;
  const mayType = useMay("objects.type_save");
  const pick = (name: string) => {
    setNamed(name);
    setQ(null);
    setF(null);
    setS(null);
  };
  return (
    <Page
      title={kind ? t("Records") : t("More tables")}
      up={kind ? { to: "/records", label: t("More tables") } : { to: "/customers", label: t("Customers") }}
      width="full"
      actions={
        <>
          {!error && <AgentTables kinds={kinds} onKind={pick} />}
          <Menu
            label={t("More about kinds of records")}
            trigger={<IconButton icon={MoreHorizontal} label={t("More")} />}
            items={[
              {
                label: t("Add a kind of record"),
                disabled: !mayType,
                hint: mayType ? undefined : t("Only the owner can change what kinds of records there are"),
                onSelect: () => setMaking(true),
              },
              files && { label: t("Client files"), onSelect: () => go("/records/files") },
            ]}
          />
        </>
      }
    >
      {error ? (
        <ErrorNote error={error} onRetry={() => void refetch()} />
      ) : isLoading ? (
        <Waiting />
      ) : kind ? (
        <RecordTable key={kind.name} kind={kind} kinds={kinds} onKind={pick} />
      ) : (
        <>
          {requested && (
            <p role="alert" className="mb-4">
              {t("This table is unavailable.")}
            </p>
          )}
          <Tables kinds={kinds} files={files} />
        </>
      )}
      {making && <NewKind close={() => setMaking(false)} done={pick} />}
    </Page>
  );
}

const tableName = (kind: TypeDef) => (kind.builtin ? t(kind.plural) : kind.plural);

function Tables({ kinds, files }: { kinds: TypeDef[]; files: boolean }) {
  const [search, setSearch] = useState("");
  const needle = search.trim().toLowerCase();
  const visible = kinds.filter((k) =>
    [k.title, k.plural, tableName(k)].some((name) => name.toLowerCase().includes(needle)),
  );
  return (
    <div className="mx-auto max-w-3xl">
      <div className="mb-3 flex flex-wrap items-center gap-3">
        <SearchField
          value={search}
          onChange={setSearch}
          placeholder={t("Find a table")}
          className="grow basis-48"
        />
        {files && (
          <Button asChild>
            <Link to="/records/files">{t("Client files")}</Link>
          </Button>
        )}
      </div>
      {!visible.length && <Empty title={t("Nothing matches")} />}
      <ul className="grid gap-x-8 sm:grid-cols-2">
        {visible.map((k) => (
          <li key={k.name} className="min-w-0 border-b border-line">
            <Link
              className="block rounded-sm py-3 px-2 hover:bg-hover wrap-anywhere"
              to={"/records?type=" + encodeURIComponent(k.name)}
            >
              {k.name === "customer" ? t("Customer fields and views") : tableName(k)}
            </Link>
          </li>
        ))}
      </ul>
    </div>
  );
}

const PAGE = 200;

export function RecordTable({
  kind,
  kinds,
  onKind,
}: {
  kind: TypeDef;
  kinds?: TypeDef[];
  onKind?: (n: string) => void;
}) {
  const [q, setQ] = useQueryValue("q");
  const [raw, setRaw] = useQueryValue("f");
  const [order, setOrder] = useQueryValue("sort");
  const [typed, setTyped] = useState(q ?? "");
  const [filtering, setFiltering] = useState(false);
  const [adding, setAdding] = useState(false);
  const [fielding, setFielding] = useState(false);
  // How many are asked for: 200 at a time, more when the person asks for the next ones.
  const [limit, setLimit] = useState(PAGE);
  const mayCreate = useMay("objects.create");
  const mayAdd = useHas("objects.create") && mayCreate;
  const exportAccess = useMay("objects.export");
  const mayExport = useHas("objects.export") && exportAccess;
  const owner = useOwner();
  const mayType = useMay("objects.type_save") && (!kind.schema_agent_id || !!owner);
  const filters = useMemo(() => parse(raw), [raw]);
  const [field, dir] = (order ?? "").split(":");
  const sort = field ? { field, dir: dir === "desc" ? ("desc" as const) : ("asc" as const) } : null;
  useEffect(() => {
    if (typed === (q ?? "")) return;
    const h = setTimeout(() => setQ(typed || null), 200);
    return () => clearTimeout(h);
  }, [typed, q, setQ]);
  const query: Query = {
    type: kind.name,
    search: q || null,
    where: filters,
    sort: [sort ?? { field: "title", dir: "asc" }],
    limit,
  };
  const rows = useOp("objects.query", query, { topics: ["objects", "devices", "privacy"] });
  const exp = useAction("objects.export", {
    onSuccess: (x) => {
      const url = URL.createObjectURL(new Blob([x.csv], { type: "text/csv" }));
      Object.assign(document.createElement("a"), { href: url, download: x.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  const now: Look = { search: q ?? "", filters, sort };
  const open = (l: Look) => {
    setTyped(l.search);
    setQ(l.search || null);
    setRaw(l.filters.length ? JSON.stringify(l.filters) : null);
    setOrder(l.sort ? `${l.sort.field}:${l.sort.dir ?? "asc"}` : null);
  };
  const shown = columns(kind);
  const contact = kind.name === "lead" || kind.name === "customer";
  const titleOf = kind.fields.find((f) => f.key === kind.title_field)?.title ?? t("Name");
  const plural = tableName(kind);
  const narrowed = Boolean(q || filters.length);
  const why =
    (kind.managed || kind.managed_by) && t("These are made and changed on their own screen, not here.");
  const blocked = why || (!mayAdd && t("Only people who can add records can do this"));
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {kinds && onKind && (
          <div className="w-52 max-w-full">
            <Select
              label={t("Kind of record")}
              value={kind.name}
              onChange={onKind}
              options={kinds.map((k) => ({ value: k.name, label: tableName(k) }))}
            />
          </div>
        )}
        <SearchField
          value={typed}
          onChange={setTyped}
          placeholder={t("Search {kind}", { kind: plural.toLowerCase() })}
          className="w-64 max-w-full"
        />
        <Button icon={FilterIcon} size="sm" onClick={() => setFiltering(true)}>
          {t("Add a filter")}
        </Button>
        <ViewsMenu kind={kind.name} now={now} onOpen={open} />
        <AddRecords kind={kind} query={{ ...query, search: typed || null }} />
        <div className="ml-auto flex flex-wrap items-center gap-2">
          {rows.data && !rows.error && (
            <span className="text-sm text-mute">
              {rows.data.total > limit
                ? t("First {shown} of {n}", { shown: limit, n: rows.data.total })
                : tn(rows.data.total, "1 record", "{n} records")}
            </span>
          )}
          {mayExport && (
            <Button
              size="sm"
              icon={Download}
              busy={exp.isPending}
              disabled={!!rows.error || !rows.data || typed !== (q ?? "")}
              onClick={() => exp.mutate({ ...query, limit: null })}
            >
              {t("Export")}
            </Button>
          )}
          {!kind.managed && !kind.managed_by && (
            <Button
              size="sm"
              icon={Plus}
              onClick={() => setFielding(true)}
              disabled={!mayType}
              why={!mayType && t("Only the owner can change what a kind of record holds")}
            >
              {t("Add a field")}
            </Button>
          )}
          {kind.name === "customer" && !blocked ? (
            <Button asChild kind="primary" size="sm">
              <Link to="/customers?add=customer">{t("Add a customer")}</Link>
            </Button>
          ) : (
            <Button kind="primary" size="sm" icon={Plus} why={blocked} onClick={() => setAdding(true)}>
              {addWords(kind)}
            </Button>
          )}
        </div>
      </div>
      {onKind && kind.schema_agent_id && <AgentTableNote kind={kind} />}
      <Chips kind={kind} filters={filters} onChange={(f) => setRaw(f.length ? JSON.stringify(f) : null)} />
      {rows.error ? (
        <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
      ) : (
        <Load
          query={rows}
          isEmpty={(r) => !r.rows?.length}
          empty={
            <Empty
              title={narrowed ? t("Nothing matches") : t("No {kind} yet", { kind: plural.toLowerCase() })}
            >
              {narrowed
                ? t("Take a filter off, or search for other words.")
                : why || t("Add the first one, or bring them in from a file.")}
            </Empty>
          }
        >
          {(r) => (
            <Table
              label={plural}
              rows={r.rows ?? []}
              id={(o) => o.id}
              className="max-h-[calc(100dvh-14rem)]"
              onOpen={(o) => openPanel(placeOf(o), o.id)}
              sort={sort ? { id: sort.field, dir: sort.dir } : undefined}
              onSort={(s) => setOrder(`${s.id}:${s.dir}`)}
              columns={[
                {
                  id: "title",
                  title: contact ? t(titleOf) : titleOf,
                  cell: (o) => o.title || t("Untitled"),
                  sort: (o) => o.title,
                },
                ...(kind.states?.states.length
                  ? [
                      {
                        id: "state",
                        title: t("State"),
                        width: "9rem",
                        cell: (o: (typeof r.rows & object)[number]) =>
                          o.state && <StateLabel state={o.state} words={stateWords(kind)} />,
                        sort: (o: (typeof r.rows & object)[number]) => o.state,
                      },
                    ]
                  : []),
                ...shown.map((f, i) => ({
                  id: f.key,
                  title: fieldName(kind, f),
                  align: ["money", "integer", "number"].includes(f.kind) ? ("right" as const) : undefined,
                  cell: (o: (typeof r.rows & object)[number]) =>
                    kind.name === "lead" && f.key === "source" ? (
                      leadSource(o.fields.source)
                    ) : (
                      <Value f={f} v={o.fields[f.key]} />
                    ),
                  sort: SORTABLE.has(f.kind)
                    ? (o: (typeof r.rows & object)[number]) => plain(o.fields[f.key])
                    : undefined,
                  hide: i >= 3 ? ("narrow" as const) : i >= 1 ? ("medium" as const) : undefined,
                  filled: (o: (typeof r.rows & object)[number]) => o.fields[f.key],
                })),
              ]}
            />
          )}
        </Load>
      )}
      {/* The engine gives at most 1000 at once; past that, search or a filter narrows them. */}
      {rows.data && rows.data.total > limit && limit < 1000 && (
        <Button className="mt-3" onClick={() => setLimit((l) => l + PAGE)}>
          {t("Show {n} more", { n: Math.min(PAGE, rows.data.total - limit, 1000 - limit) })}
        </Button>
      )}
      {filtering && (
        <FilterDialog
          kind={kind}
          close={() => setFiltering(false)}
          onAdd={(f) => setRaw(JSON.stringify([...filters, f]))}
        />
      )}
      {adding && !blocked && <RecordDialog kind={kind} close={() => setAdding(false)} />}
      {fielding && <AddField kind={kind} close={() => setFielding(false)} />}
    </div>
  );
}
