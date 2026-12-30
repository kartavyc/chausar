import type { Object as Obj } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { saleName } from "./offer";
import { nameOf } from "./lists";
import { KINDS, showAmount } from "./parts";

// Follow the frozen document references. A matching name, an arbitrary link or a different
// purchase by the same customer is never evidence for where this sale came from.
export function SaleTrail({ record }: { record: Obj }) {
  if (record.type === "payment") {
    // A split receipt has no single originating sale. Never label the whole payment with one.
    const invoices = record.fields.invoices;
    if (
      !record.fields.customer ||
      !Array.isArray(invoices) ||
      invoices.length !== 1 ||
      typeof invoices[0] !== "string"
    )
      return null;
    return <Previous record={record} id={invoices[0]} source="invoice" />;
  }
  const source =
    record.type === "invoice"
      ? "order"
      : record.type === "order"
        ? "offer"
        : record.type === "offer"
          ? "opportunity"
          : null;
  const id = source && record.fields[source];
  if (!source || typeof id !== "string") return null;
  return <Previous key={id} record={record} id={id} source={source} />;
}

function Previous({
  record,
  id,
  source,
}: {
  record: Obj;
  id: string;
  source: "invoice" | "order" | "offer" | "opportunity";
}) {
  const q = useOp("objects.get", { id }, { topics: ["money", "objects", "devices", "privacy"] });
  const o = q.data;
  if (q.isLoading) return null;
  if (
    q.error ||
    !o ||
    o.id !== id ||
    o.workspace_id !== record.workspace_id ||
    o.type !== source ||
    o.archived ||
    o.merged_into ||
    !record.fields.customer ||
    o.fields.customer !== record.fields.customer
  )
    return <p className="text-sm text-fg2">{t("The original sale could not be verified.")}</p>;
  const sale = source === "opportunity";
  const label = sale ? t("Sales opportunity") : KINDS[source]?.();
  return (
    <>
      <button
        type="button"
        className="text-left text-sm underline decoration-line-strong underline-offset-4 wrap-anywhere hover:decoration-fg"
        onClick={() => openPanel(sale ? "entry" : source === "invoice" ? "invoice" : "doc", o.id)}
      >
        {label} · <bdi>{sale ? saleName(o) : String(o.fields.number ?? t("Agreed"))}</bdi>
      </button>
      {!sale && <SaleTrail record={o} />}
    </>
  );
}

export function OrderInvoices({ order }: { order: Obj }) {
  const canRead = useMay("objects.query");
  const q = useOp(
    "objects.query",
    {
      type: "invoice",
      where: [
        { field: "order", op: "eq", value: order.id },
        { field: "customer", op: "eq", value: order.fields.customer },
        { field: "state", op: "in", value: ["draft", "issued", "part_paid", "paid"] },
      ],
      limit: 100,
    },
    { enabled: canRead, topics: ["money", "objects", "privacy", "devices"] },
  );
  if (!canRead) return null;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <>
      {q.data?.rows?.map((inv) => (
        <Button size="sm" key={inv.id} onClick={() => openPanel("invoice", inv.id)}>
          {nameOf(inv, "invoice")} ·{" "}
          {inv.state === "draft"
            ? showAmount(inv, "total")
            : t("Left to pay {left}", { left: showAmount(inv, "balance") })}
        </Button>
      ))}
      {q.data && q.data.total > 100 && <p>{t("Showing {n} of {total}", { n: 100, total: q.data.total })}</p>}
    </>
  );
}
