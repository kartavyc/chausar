import { Download } from "lucide-react";
import { useEffect, useState } from "react";
import type { Object as Obj, Query } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, Load, Page, SearchField, Segmented, StateLabel, Table, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { FollowUps } from "./brief";
import { AddCustomer } from "./add-customer";
import { WORDS, phone } from "./words";
import { useOwner } from "@/shell/role";
import { Link, useQueryValue } from "@/shell/router";

const text = (o: Obj, k: string) => (typeof o.fields[k] === "string" ? (o.fields[k] as string) : "");

export default function CustomersScreen() {
  const owner = useOwner();
  const [q, setQ] = useQueryValue("q");
  const [state, setState] = useQueryValue("state");
  const [open] = useQueryValue("open");
  const [typed, setTyped] = useState(q ?? "");
  // Search as the person types, a moment after they stop.
  useEffect(() => {
    const h = setTimeout(() => setQ(typed || null), 200);
    return () => clearTimeout(h);
  }, [typed, setQ]);
  useEffect(() => {
    if (open) openPanel("customer", open);
  }, [open]);
  const query: Query = {
    type: "customer",
    search: q || null,
    where: state ? [{ field: "state", op: "eq", value: state }] : [],
    sort: [{ field: "name", dir: "asc" }],
    limit: 1000,
  };
  const rows = useOp("objects.query", query, { keep: true });
  const exp = useAction("objects.export", {
    onSuccess: (x) => {
      const url = URL.createObjectURL(new Blob([x.csv], { type: "text/csv" }));
      Object.assign(document.createElement("a"), { href: url, download: x.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  return (
    <Page
      title={t("Customers")}
      width="full"
      actions={
        <>
          <AddCustomer />
          <Button icon={Download} busy={exp.isPending} onClick={() => exp.mutate({ ...query, limit: null })}>
            {t("Export")}
          </Button>
        </>
      }
      tools={
        <>
          <SearchField
            value={typed}
            onChange={setTyped}
            placeholder={t("Search customers")}
            className="w-72"
          />
          <Segmented
            label={t("Show")}
            value={state ?? "all"}
            onChange={(v) => setState(v === "all" ? null : v)}
            options={[
              { value: "all", label: t("All") },
              { value: "active", label: t("Active") },
              { value: "paused", label: t("Paused") },
              { value: "churned", label: t("Gone") },
            ]}
          />
          {owner && (
            <Button asChild size="sm">
              <Link to="/records?type=lead">{t("Leads")}</Link>
            </Button>
          )}
          {rows.data && (
            <span className="ml-auto text-sm text-mute">
              {tn(rows.data.total, "1 customer", "{n} customers")}
            </span>
          )}
        </>
      }
    >
      {!q && !state && <FollowUps />}
      <Load
        query={rows}
        isEmpty={(r) => !r.rows?.length}
        empty={
          <Empty title={q || state ? t("No customers match") : t("No customers yet")}>
            {q || state
              ? undefined
              : t("Customers appear here as you add them, import a file or win a deal.")}
          </Empty>
        }
      >
        {(r) => (
          <Table
            label={t("Customers")}
            rows={r.rows ?? []}
            id={(o) => o.id}
            className="max-h-[calc(100dvh-10rem)]"
            onOpen={(o) => openPanel("customer", o.id)}
            columns={[
              { id: "name", title: t("Name"), cell: (o) => o.title, sort: (o) => o.title },
              {
                id: "city",
                title: t("City"),
                width: "14%",
                cell: (o) => text(o, "city"),
                sort: (o) => text(o, "city"),
                filled: (o) => text(o, "city"),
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
                id: "since",
                title: t("Since"),
                width: "14%",
                cell: (o) =>
                  text(o, "since") ? date(Date.parse(`${text(o, "since")}T00:00:00`), { year: true }) : "",
                sort: (o) => text(o, "since"),
                filled: (o) => text(o, "since"),
                hide: "narrow",
              },
              {
                id: "state",
                title: t("State"),
                width: "7rem",
                cell: (o) => o.state && <StateLabel state={o.state} words={WORDS} />,
              },
            ]}
          />
        )}
      </Load>
    </Page>
  );
}
