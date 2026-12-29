import { Download } from "lucide-react";
import { useEffect, useState } from "react";
import type { Filter, Object as Obj, Query } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, ErrorNote, Load, Page, SearchField, Segmented, StateLabel, Table, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { FollowUps } from "./brief";
import { AddCustomer } from "./add-customer";
import { LeadSourceSelect } from "./lead-source";
import { LEAD_STATES, WORDS, leadSource, phone, tagNames } from "./words";
import { useCan, useOwner } from "@/shell/role";
import { Link, useQueryValue } from "@/shell/router";
import { placeOf } from "../records/kinds";

const text = (o: Obj, k: string) => (typeof o.fields[k] === "string" ? (o.fields[k] as string) : "");

export default function CustomersScreen() {
  const owner = useOwner();
  const may = useCan();
  const [q, setQ] = useQueryValue("q");
  const [selection, setState] = useQueryValue("state");
  const [source, setSource] = useQueryValue("source");
  const [tag, setTag] = useQueryValue("tag");
  const [open] = useQueryValue("open");
  const [typed, setTyped] = useState(q ?? "");
  const [typedTag, setTypedTag] = useState(tag ?? "");
  const state = selection === "lead" && !owner ? null : selection;
  const leads = state === "lead";
  const leadType = useOp("objects.type_get", { name: "lead" }, { enabled: leads });
  const customerType = useOp("objects.type_get", { name: "customer" }, { enabled: Boolean(owner && !leads) });
  const sourceField = leadType.data?.fields.find(
    (f) => f.key === "source" && f.kind === "select" && !f.removed,
  );
  const sources = sourceField?.options ?? [];
  const filterTags =
    owner &&
    !leads &&
    customerType.data?.fields.some((f) => f.key === "tags" && f.kind === "multi_select" && !f.removed);
  const bySource = leads && source && sources.includes(source) ? source : null;
  const byTag = filterTags ? tag : null;
  // Search as the person types, a moment after they stop.
  useEffect(() => {
    if (typed === (q ?? "")) return;
    const h = setTimeout(() => setQ(typed || null), 200);
    return () => clearTimeout(h);
  }, [q, typed, setQ]);
  useEffect(() => {
    if (!filterTags || typedTag === (tag ?? "")) return;
    const h = setTimeout(() => setTag(typedTag || null), 200);
    return () => clearTimeout(h);
  }, [filterTags, tag, typedTag, setTag]);
  useEffect(() => {
    if (open) openPanel("customer", open);
  }, [open]);
  const where: Filter[] = [];
  if (state && !leads) where.push({ field: "state", op: "eq", value: state });
  if (bySource) where.push({ field: "source", op: "eq", value: bySource });
  if (byTag?.trim()) where.push({ field: "tags", op: "contains", value: byTag.trim() });
  const query: Query = {
    type: leads ? "lead" : "customer",
    search: q || null,
    where,
    sort: [{ field: "name", dir: "asc" }],
    limit: 1000,
  };
  const canRead = may("objects.query") && may("objects.get");
  const rows = useOp("objects.query", query, { enabled: canRead, topics: ["devices", "privacy"] });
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
  return (
    <Page
      title={t("Customers")}
      width="full"
      actions={
        <>
          {may("objects.create") && (
            <AddCustomer
              key={query.type}
              type={leads ? "lead" : "customer"}
              sources={sourceField?.written_by ? [] : sources}
            />
          )}
          {may("objects.export") && (
            <Button
              icon={Download}
              busy={exp.isPending}
              onClick={() => exp.mutate({ ...query, limit: null })}
            >
              {t("Export")}
            </Button>
          )}
          {leads && (
            <Button asChild>
              <Link to="/records?type=lead">{t("Lead records")}</Link>
            </Button>
          )}
        </>
      }
      tools={
        <>
          <SearchField
            value={typed}
            onChange={setTyped}
            placeholder={leads ? t("Search leads") : t("Search customers")}
            className="w-72"
          />
          <Segmented
            label={t("Show")}
            value={state ?? "all"}
            onChange={(v) => setState(v === "all" ? null : v)}
            options={[
              { value: "all", label: t("All customers") },
              { value: "active", label: t("Active") },
              { value: "paused", label: t("Paused") },
              { value: "churned", label: t("Former customers") },
              ...(owner ? [{ value: "lead", label: t("Leads") }] : []),
            ]}
          />
          {leads && sources.length > 0 && (
            <LeadSourceSelect
              label={t("Filter by source")}
              value={bySource}
              sources={sources}
              onChange={setSource}
              unset={t("All sources")}
            />
          )}
          {filterTags && (
            <SearchField
              value={typedTag}
              onChange={setTypedTag}
              placeholder={t("Filter by tag")}
              className="w-40"
            />
          )}
          {rows.data && !rows.error && (
            <span className="ml-auto text-sm text-mute">
              {leads
                ? tn(rows.data.total, "1 lead", "{n} leads")
                : tn(rows.data.total, "1 customer", "{n} customers")}
            </span>
          )}
        </>
      }
    >
      {!leads && !filtered && <FollowUps />}
      {rows.error ? (
        <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
      ) : (
        <Load
          query={rows}
          isEmpty={(r) => !r.rows?.length}
          empty={
            <Empty
              title={
                leads
                  ? filtered
                    ? t("No leads match")
                    : t("No leads yet")
                  : filtered
                    ? t("No customers match")
                    : t("No customers yet")
              }
            >
              {!leads &&
                !filtered &&
                t("Customers appear here as you add them, import a file or win a deal.")}
            </Empty>
          }
        >
          {(r) => (
            <Table
              label={leads ? t("Leads") : t("Customers")}
              rows={r.rows ?? []}
              id={(o) => o.id}
              className="max-h-[calc(100dvh-10rem)]"
              onOpen={(o) => openPanel(placeOf(o), o.id)}
              columns={[
                { id: "name", title: t("Name"), cell: (o) => o.title, sort: (o) => o.title },
                {
                  id: leads ? "company" : "city",
                  title: leads ? t("Company") : t("City"),
                  width: "14%",
                  cell: (o) => text(o, leads ? "company" : "city"),
                  sort: (o) => text(o, leads ? "company" : "city"),
                  filled: (o) => text(o, leads ? "company" : "city"),
                  hide: "narrow",
                },
                {
                  id: "email",
                  title: t("Email"),
                  width: "17%",
                  cell: (o) => text(o, "email"),
                  filled: (o) => text(o, "email"),
                  hide: "medium",
                },
                {
                  id: "phone",
                  title: t("Phone"),
                  width: "20%",
                  cell: (o) => phone(text(o, "phone")),
                  filled: (o) => text(o, "phone"),
                  hide: "medium",
                },
                {
                  id: leads ? "source" : "since",
                  title: leads ? t("Source") : t("Since"),
                  width: "14%",
                  cell: (o) =>
                    leads
                      ? leadSource(o.fields.source)
                      : text(o, "since")
                        ? date(Date.parse(`${text(o, "since")}T00:00:00`), { year: true })
                        : "",
                  sort: (o) => (leads ? leadSource(o.fields.source) : text(o, "since")),
                  filled: (o) => text(o, leads ? "source" : "since"),
                  hide: "narrow",
                },
                {
                  id: "state",
                  title: t("Status"),
                  width: "7rem",
                  cell: (o) => o.state && <StateLabel state={o.state} words={leads ? LEAD_STATES : WORDS} />,
                },
                ...(filterTags
                  ? [
                      {
                        id: "tags",
                        title: t("Tags"),
                        cell: (o: Obj) => tagNames(o.fields.tags).join(", "),
                        filled: (o: Obj) => tagNames(o.fields.tags).length > 0,
                        hide: "medium" as const,
                      },
                    ]
                  : []),
              ]}
            />
          )}
        </Load>
      )}
    </Page>
  );
}
