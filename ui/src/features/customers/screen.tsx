import { Download, Plus } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Filter, Query, Sort } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, ErrorNote, Load, Page, SearchField, Segmented } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { Link, useQueryValue } from "@/shell/router";
import { FollowUps } from "./brief";
import { AddCustomer } from "./add-customer";
import { Directory } from "./directory";
import { LeadSourceSelect } from "./lead-source";

const pageSize = 50;

// Only typing schedules a write. A restored URL replaces the draft, even when
// Back or Forward lands on another entry with the same value for this field.
function useFilterInput(value: string | null, commit: (next: string | null) => void, enabled = true) {
  const [typed, setTyped] = useState(value ?? "");
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useLayoutEffect(() => {
    const restore = () => {
      clearTimeout(timer.current);
      setTyped(value ?? "");
    };
    restore();
    window.addEventListener("popstate", restore);
    return () => {
      clearTimeout(timer.current);
      window.removeEventListener("popstate", restore);
    };
  }, [value, enabled]);

  const change = (next: string) => {
    clearTimeout(timer.current);
    setTyped(next);
    if (enabled && next !== (value ?? "")) timer.current = setTimeout(() => commit(next || null), 200);
  };
  const clear = () => {
    clearTimeout(timer.current);
    setTyped("");
    commit(null);
  };
  return [typed, change, clear] as const;
}

export default function CustomersScreen() {
  const owner = useOwner();
  const may = useCan();
  const canRead = may("objects.query") && may("objects.get");
  const canCreate = useHas("objects.create") && may("objects.create");
  const tables = useHas("objects.types") && may("objects.types");
  const imports = useHas("objects.imports") && may("objects.imports");
  const canExport = useHas("objects.export") && may("objects.export");
  const schema = useHas("objects.type_get") && may("objects.type_get");
  const [q, setQ] = useQueryValue("q");
  const [selection, setState] = useQueryValue("state");
  const [source, setSource] = useQueryValue("source");
  const [tag, setTag] = useQueryValue("tag");
  const [open, setOpen] = useQueryValue("open");
  const [panel, setPanel] = useQueryValue("panel");
  const [adding, setAdding] = useQueryValue("add");
  const [sort, setSort] = useState<Sort>({ field: "name", dir: "asc" });
  const [position, setPosition] = useState({ page: 0, q, tag });
  const setPage = (page: number) => setPosition({ page, q, tag });
  const page = position.q === q && position.tag === tag ? position.page : 0;
  if (page !== position.page) setPage(0);
  const results = useRef<HTMLDivElement>(null);
  const state = selection === "lead" && !owner ? null : selection;
  const leads = state === "lead";
  const type = leads ? "lead" : "customer";
  const leadType = useOp(
    "objects.type_get",
    { name: "lead" },
    { enabled: schema && leads, topics: ["object_types", "devices"] },
  );
  const customerType = useOp(
    "objects.type_get",
    { name: "customer" },
    { enabled: Boolean(schema && !leads && (owner || canCreate)), topics: ["object_types", "devices"] },
  );
  const kind = leads ? leadType : customerType;
  const sourceField =
    schema &&
    leads &&
    !leadType.error &&
    leadType.data?.fields.find((f) => f.key === "source" && f.kind === "select" && !f.removed);
  const sources = sourceField ? (sourceField.options ?? []) : [];
  const filterTags = Boolean(
    owner &&
    schema &&
    !leads &&
    !customerType.error &&
    customerType.data?.fields.some((f) => f.key === "tags" && f.kind === "multi_select" && !f.removed),
  );
  const bySource = leads && source && sources.includes(source) ? source : null;
  const byTag = filterTags ? tag : null;

  const [typed, setTyped, clearSearch] = useFilterInput(q, setQ);
  const [typedTag, setTypedTag, clearTag] = useFilterInput(tag, setTag, filterTags);
  useEffect(() => {
    if (open && canRead) {
      if (!panel) setPanel("customer:" + open);
      setOpen(null);
    }
  }, [open, canRead, panel, setPanel, setOpen]);
  const where: Filter[] = [];
  if (state && !leads) where.push({ field: "state", op: "eq", value: state });
  if (bySource) where.push({ field: "source", op: "eq", value: bySource });
  if (byTag?.trim()) where.push({ field: "tags", op: "contains", value: byTag.trim() });
  const waitingForFilter = Boolean(schema && (leads ? source : owner && tag) && !kind.data && !kind.error);
  const by =
    (!leads && ["company", "source"].includes(sort.field)) ||
    (leads && ["city", "since"].includes(sort.field))
      ? { field: "name", dir: "asc" as const }
      : sort;
  const query: Query = {
    type,
    search: q || null,
    where,
    sort: [by],
    limit: pageSize,
    offset: page * pageSize,
  };
  const rows = useOp("objects.query", query, {
    enabled: canRead && !waitingForFilter,
    topics: ["devices", "privacy"],
  });
  const exp = useAction("objects.export", {
    onSuccess: (x) => {
      const url = URL.createObjectURL(new Blob([x.csv], { type: "text/csv" }));
      Object.assign(document.createElement("a"), { href: url, download: x.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  if (!canRead)
    return (
      <Page title={t("Customers")}>
        <p>{t("Customer unavailable")}</p>
      </Page>
    );

  const filtered = Boolean(q || where.length);
  const empty = !rows.error && rows.data?.total === 0 && !filtered && !page;
  const title = leads ? t("Add a lead") : t("Add a customer");
  const create = canCreate && (
    <Button kind="primary" icon={Plus} onClick={() => setAdding(type)}>
      {title}
    </Button>
  );
  const clear = () => {
    setPage(0);
    clearSearch();
    if (leads) setSource(null);
    else {
      setState(null);
      clearTag();
    }
  };
  const move = (next: number) => {
    setPage(next);
    results.current?.focus();
    results.current?.scrollIntoView({ block: "start" });
  };
  return (
    <Page
      title={t("Customers")}
      width="full"
      actions={
        <>
          {tables && (
            <Button asChild kind="ghost">
              <Link to="/records">{t("More tables")}</Link>
            </Button>
          )}
          {!empty && create}
        </>
      }
    >
      {canCreate && adding === type && (!schema || !!kind.data || !!kind.error) && (
        <AddCustomer
          type={type}
          kind={schema && !kind.error ? kind.data : undefined}
          close={() => setAdding(null)}
        />
      )}
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <Segmented
          label={t("Show")}
          value={state ?? "all"}
          onChange={(v) => {
            setPage(0);
            setSort({ field: "name", dir: "asc" });
            setState(v === "all" ? null : v);
          }}
          options={[
            { value: "all", label: t("All customers") },
            { value: "active", label: t("Active") },
            { value: "paused", label: t("Paused") },
            { value: "churned", label: t("Former customers") },
            ...(owner ? [{ value: "lead", label: t("Leads") }] : []),
          ]}
        />
        {leads && tables && (
          <Button asChild kind="ghost" size="sm">
            <Link to="/records?type=lead">{t("Lead records")}</Link>
          </Button>
        )}
        {tables && imports && (
          <Button asChild kind="ghost" size="sm" className="ml-auto">
            <Link to="/records/files">{t("Client files")}</Link>
          </Button>
        )}
        {!empty && canExport && (
          <Button
            size="sm"
            kind="ghost"
            icon={Download}
            busy={exp.isPending}
            disabled={
              !rows.data ||
              waitingForFilter ||
              !!kind.error ||
              !!rows.error ||
              typed !== (q ?? "") ||
              (filterTags && typedTag !== (tag ?? ""))
            }
            onClick={() => exp.mutate({ ...query, limit: null, offset: 0 })}
          >
            {t("Export")}
          </Button>
        )}
      </div>
      {(!empty || typed || (filterTags && typedTag)) && (
        <div className="mb-4 flex flex-wrap items-center gap-2">
          <SearchField
            value={typed}
            onChange={setTyped}
            placeholder={leads ? t("Search leads") : t("Search customers")}
            className="max-w-full grow basis-56"
          />
          {leads && sources.length > 0 && (
            <div className="max-w-full">
              <LeadSourceSelect
                label={t("Filter by source")}
                value={bySource}
                sources={sources}
                onChange={(v) => {
                  setPage(0);
                  setSource(v);
                }}
                unset={t("All sources")}
              />
            </div>
          )}
          {filterTags && (
            <SearchField
              value={typedTag}
              onChange={setTypedTag}
              placeholder={t("Filter by tag")}
              className="w-44 max-w-full"
            />
          )}
          {filtered && (
            <Button size="sm" kind="ghost" onClick={clear}>
              {t("Clear filters")}
            </Button>
          )}
        </div>
      )}
      {kind.error && schema && <ErrorNote error={kind.error} onRetry={() => void kind.refetch()} />}
      {!leads && !filtered && !page && !rows.error && !!rows.data?.total && <FollowUps />}
      <div
        ref={results}
        tabIndex={-1}
        className="scroll-mt-3 rounded-sm"
        aria-label={leads ? t("Leads") : t("Customers")}
        role="region"
      >
        {rows.data && !rows.error && (rows.data.total > 0 || page > 0) && (
          <div className="mb-2 flex flex-wrap items-center gap-2 text-sm text-mute">
            <span role="status" className="mr-auto">
              {rows.data.total > pageSize || page > 0
                ? t("{start}–{end} of {n}", {
                    start: Math.min(page * pageSize + 1, rows.data.total),
                    end: Math.min((page + 1) * pageSize, rows.data.total),
                    n: rows.data.total,
                  })
                : leads
                  ? tn(rows.data.total, "1 lead", "{n} leads")
                  : tn(rows.data.total, "1 customer", "{n} customers")}
            </span>
            {(rows.data.total > pageSize || page > 0) && (
              <>
                <Button size="sm" disabled={!page} onClick={() => move(page - 1)}>
                  {t("Previous")}
                </Button>
                <Button
                  size="sm"
                  disabled={(page + 1) * pageSize >= rows.data.total}
                  onClick={() => move(page + 1)}
                >
                  {t("Next")}
                </Button>
              </>
            )}
          </div>
        )}
        {rows.error ? (
          <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
        ) : (
          <Load
            query={rows}
            isEmpty={(r) => !r.rows?.length}
            empty={
              <Empty
                title={
                  page
                    ? t("No current records on this page.")
                    : leads
                      ? filtered
                        ? t("No leads match")
                        : t("No leads yet")
                      : filtered
                        ? t("No customers match")
                        : t("No customers yet")
                }
                action={empty && create}
              />
            }
          >
            {(r) => (
              <>
                <Directory
                  rows={r.rows ?? []}
                  leads={leads}
                  tags={filterTags}
                  sort={by}
                  onSort={(s) => {
                    setPage(0);
                    setSort(s);
                  }}
                />
                {(page + 1) * pageSize < r.total && (
                  <Button className="mt-4" onClick={() => move(page + 1)}>
                    {leads ? t("Next leads") : t("Next customers")}
                  </Button>
                )}
              </>
            )}
          </Load>
        )}
      </div>
    </Page>
  );
}
