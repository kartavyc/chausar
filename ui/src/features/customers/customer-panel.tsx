import type { Object as Obj } from "@/contracts";
import { useState } from "react";
import { useOp } from "@/engine";
import { WriteOffer } from "../money/offer";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, IconButton, List, Load, Menu, Row, StateLabel, date, money } from "@/kit";
import { MoreHorizontal } from "lucide-react";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { amountOf } from "../money/parts";
import { WORDS as MONEY } from "../money/words";
import { CustomerBalance } from "./balances";
import { LastFollowUp } from "./last-follow-up";
import { CustomerRecords } from "./customer-records";
import { CustomerEdit } from "./customer-edit";
import { Brief } from "./brief";
import { ForgetDialog } from "./forget-dialog";
import { ExportDialog, exportLabel } from "@/features/privacy/export-dialog";
import { RecordActions } from "./record-actions";
import { WORDS, phone, tagNames } from "./words";
import { useMay, useOwner } from "@/shell/role";

const text = (o: Obj, k: string) => (typeof o.fields[k] === "string" ? (o.fields[k] as string) : null);

/** One customer, their current work, contact details and invoices. */
export default function CustomerPanel({ id }: PanelProps) {
  const owner = useOwner();
  const canRead = useMay("objects.get");
  const canQuery = useMay("objects.query");
  const canAct = useMay("objects.act");
  const c = useOp(
    "objects.get",
    { id, links: owner },
    { enabled: canRead, topics: ["links", "devices", "privacy"] },
  );
  const [forgetting, setForgetting] = useState(false);
  const [exporting, setExporting] = useState(false);
  // Forgetting a person for good is the owner's alone.
  const mayForget = useMay("privacy.forget");
  const mayExport = useMay("privacy.export");
  const customer =
    canRead &&
    c.data?.id === id &&
    c.data.type === "customer" &&
    !c.data.archived &&
    !c.data.merged_into &&
    !c.error
      ? c.data
      : undefined;
  const name = customer?.title ?? t("Customer");
  const subject = (c.data && text(c.data, "email")) || (c.data && text(c.data, "phone")) || id;
  return (
    <Panel
      title={t("Customer")}
      tabTitle={customer?.title}
      actions={
        customer &&
        (mayExport || mayForget) && (
          <Menu
            label={t("More")}
            trigger={<IconButton icon={MoreHorizontal} label={t("More")} />}
            items={[
              ...(mayExport ? [{ label: exportLabel(), onSelect: () => setExporting(true) }] : []),
              ...(mayForget ? [{ label: t("Forget this person"), onSelect: () => setForgetting(true) }] : []),
            ]}
          />
        )
      }
    >
      {customer && mayExport && exporting && (
        <ExportDialog
          subject={subject}
          name={name}
          onClose={() => setExporting(false)}
          onForget={mayForget ? () => (setExporting(false), setForgetting(true)) : undefined}
        />
      )}
      {customer && mayForget && forgetting && (
        <ForgetDialog subject={subject} name={name} onClose={() => setForgetting(false)} />
      )}
      {!canRead ? (
        <p>{t("Customer unavailable")}</p>
      ) : c.error ? (
        <ErrorNote error={c.error} onRetry={() => void c.refetch()} />
      ) : (
        <Load query={c}>
          {(o) =>
            !customer ? (
              <p className="text-mute">{t("Customer unavailable")}</p>
            ) : (
              <div className="flex flex-col gap-5">
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <h3 className="text-lg font-semibold wrap-anywhere">
                      <bdi>{name}</bdi>
                    </h3>
                    {o.state && <StateLabel state={o.state} words={WORDS} />}
                  </div>
                  <Facts
                    rows={[
                      [t("Phone"), phone(text(o, "phone") ?? "")],
                      [t("Email"), text(o, "email")],
                      [t("City"), [text(o, "city"), text(o, "region")].filter(Boolean).join(", ")],
                    ]}
                  />
                </div>
                <div className="space-y-2 border-y border-line py-3 empty:hidden">
                  <CustomerBalance id={o.id} />
                  <LastFollowUp id={o.id} />
                </div>
                <Brief key={o.workspace_id + o.id} customer={o} />
                <WriteOffer record={o} />
                {owner && (
                  <div className="flex flex-wrap gap-2">
                    <CustomerEdit key={o.id} customer={o} />
                    <Button size="sm" onClick={() => openPanel("entry", o.id)}>
                      {t("Customer record and sources")}
                    </Button>
                  </div>
                )}
                {canAct && <RecordActions o={o} />}
                <Facts
                  rows={[
                    [t("Address"), text(o, "address")],
                    [t("GSTIN"), text(o, "tax_id")],
                    [
                      t("Since"),
                      text(o, "since") && date(Date.parse(`${text(o, "since")}T00:00:00`), { year: true }),
                    ],
                    [t("Tags"), owner && tagNames(o.fields.tags).join(", ")],
                    [t("Notes"), text(o, "notes")],
                  ]}
                />
                {canQuery && <Invoices key={o.id} customer={o.id} />}
                {owner && <CustomerRecords key={`customer-records:${o.id}`} customer={o} />}
              </div>
            )
          }
        </Load>
      )}
    </Panel>
  );
}

function Invoices({ customer }: { customer: string }) {
  const q = useOp(
    "objects.query",
    {
      type: "invoice",
      where: [{ field: "customer", op: "eq", value: customer }],
      sort: [{ field: "updated_at", dir: "desc" }],
      limit: 50,
    },
    { topics: ["money", "devices", "privacy"] },
  );
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <section>
      <h3 className="mb-1 font-semibold">{t("Invoices")}</h3>
      <Load query={q} isEmpty={(r) => !r.rows?.length} empty={<p className="text-mute">{t("None yet")}</p>}>
        {(r) => (
          <List>
            {(r.rows ?? []).map((i) => {
              const total = amountOf(i, "total");
              return (
                <Row
                  key={i.id}
                  stack
                  title={i.state === "draft" ? t("Draft invoice") : i.title}
                  meta={
                    <>
                      {i.state && <StateLabel state={i.state} words={MONEY} />}
                      <span className="nums">
                        {total ? t("Total {amount}", { amount: money(total) }) : ""}
                      </span>
                    </>
                  }
                  onOpen={() => openPanel("invoice", i.id)}
                />
              );
            })}
          </List>
        )}
      </Load>
    </section>
  );
}
