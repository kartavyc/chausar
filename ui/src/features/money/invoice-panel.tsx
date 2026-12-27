import { useState } from "react";
import type { Money, Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Facts,
  Field,
  Input,
  Load,
  MoneyInput,
  StateLabel,
  confirm,
  date,
  money,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { PaperCheck, PaperFile } from "./paper";
import { WORDS } from "./words";

type Line = { description: string; qty: number; unit_minor: number; total: number };
const amount = (o: Obj, k: string) => {
  const v = o.fields[k];
  return v && typeof v === "object" && "minor" in v ? (v as Money) : null;
};
const day = (v: unknown) =>
  typeof v === "string" ? date(Date.parse(`${v}T00:00:00`), { year: true }) : null;

const name = (o: Obj) => (o.state === "draft" ? t("Draft invoice") : o.title || t("Invoice"));

/** One invoice: what it says, what is left, and the next thing to do with it. */
export default function InvoicePanel({ id }: PanelProps) {
  const inv = useOp("objects.get", { id }, { topics: ["money"] });
  return (
    <Panel title={inv.data ? name(inv.data) : t("Invoice")}>
      <Load query={inv}>{(o) => <Invoice o={o} />}</Load>
    </Panel>
  );
}

function Invoice({ o }: { o: Obj }) {
  const cur = String(o.fields.currency ?? "INR");
  const m = (minor: number) => money({ minor, currency: cur });
  const lines = (Array.isArray(o.fields.lines) ? o.fields.lines : []) as Line[];
  const issue = useAction("money.invoice_issue");
  const render = useAction("money.render", {
    onSuccess: (h) => {
      const url = URL.createObjectURL(new Blob([h.html], { type: "text/html" }));
      Object.assign(document.createElement("a"), { href: url, download: h.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  const [paying, setPaying] = useState(false);
  const [crediting, setCrediting] = useState(false);
  const balance = amount(o, "balance");
  const open = o.state === "issued" || o.state === "part_paid";
  const total = amount(o, "total");
  const credited = amount(o, "credited");
  // A credit note can only take back what has not been credited yet.
  const canCredit =
    ["issued", "part_paid", "paid"].includes(o.state ?? "") &&
    total !== null &&
    total.minor > (credited?.minor ?? 0);
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-3">
        {o.state && <StateLabel state={o.state} words={WORDS} />}
        <span className="nums text-xl font-semibold">
          {amount(o, "total") ? money(amount(o, "total")!) : "–"}
        </span>
      </div>
      <div className="flex flex-wrap gap-2">
        {o.state === "draft" && (
          <Button
            kind="primary"
            busy={issue.isPending}
            onClick={async () => {
              const yes = await confirm({
                title: t("Issue this invoice?"),
                about: t(
                  "It gets its number and its figures are locked. To change it later you issue a credit note.",
                ),
                action: t("Issue"),
              });
              // The draft as it is on this screen, and no later one.
              if (yes) issue.mutate({ id: o.id, version: o.version });
            }}
          >
            {t("Issue")}
          </Button>
        )}
        {open && (
          <Button kind="primary" onClick={() => setPaying(true)}>
            {t("Record a payment")}
          </Button>
        )}
        {canCredit && <Button onClick={() => setCrediting(true)}>{t("Issue a credit note")}</Button>}
        {o.state !== "draft" && o.state !== "void" && <PaperFile id={o.id} />}
        <Button busy={render.isPending} onClick={() => render.mutate({ id: o.id })}>
          {t("Download")}
        </Button>
      </div>
      {o.state === "draft" && <PaperCheck id={o.id} />}
      <Facts
        rows={[
          [t("Issued"), day(o.fields.issue_date)],
          [t("Due"), day(o.fields.due_date)],
          [t("Paid"), amount(o, "paid") && amount(o, "paid")!.minor ? money(amount(o, "paid")!) : null],
          [t("Left to pay"), balance && open ? money(balance) : null],
          [t("Credited"), credited?.minor ? money(credited) : null],
          [t("Tax"), amount(o, "tax")?.minor ? money(amount(o, "tax")!) : null],
          [t("Why it was cancelled"), o.fields.void_reason as string | undefined],
        ]}
      />
      {lines.length > 0 && (
        <section aria-label={t("Lines")}>
          <ul className="divide-y divide-line border-y border-line">
            {lines.map((l, i) => (
              <li key={i} className="flex items-baseline justify-between gap-4 py-2">
                <span className="min-w-0 text-pretty [overflow-wrap:anywhere]">
                  {l.description}
                  <span className="nums block text-sm text-mute">
                    {l.qty} × {m(l.unit_minor)}
                  </span>
                </span>
                <span className="nums shrink-0">{m(l.total)}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {crediting && total && <Credit invoice={o.id} total={total} close={() => setCrediting(false)} />}
      {paying && balance && <Pay invoice={o.id} left={balance} close={() => setPaying(false)} />}
    </div>
  );
}

function Pay({ invoice, left, close }: { invoice: string; left: Money; close: () => void }) {
  const [value, setValue] = useState<Money | null>(left);
  const pay = useAction("money.payment_record", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Record a payment")}
      about={t("{left} is left to pay.", { left: money(left) })}
      width="sm"
      actions={
        <Button
          kind="primary"
          busy={pay.isPending}
          why={!value && t("Type an amount first")}
          onClick={() =>
            value && pay.mutate({ invoice, amount_minor: value.minor, currency: value.currency })
          }
        >
          {t("Record payment")}
        </Button>
      }
    >
      <Field label={t("Amount received")} error={pay.error?.message}>
        <MoneyInput value={value} onChange={setValue} currency={left.currency} autoFocus />
      </Field>
    </Dialog>
  );
}

/** A credit note takes back some or all of an issued invoice. It gets its own number and cannot be undone. */
function Credit({ invoice, total, close }: { invoice: string; total: Money; close: () => void }) {
  const [reason, setReason] = useState("");
  const [part, setPart] = useState<Money | null>(null);
  const credit = useAction("money.credit_note_issue", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Issue a credit note")}
      about={t("It takes money back off this invoice. It gets its own number and cannot be undone.")}
      width="sm"
      actions={
        <>
          <Button kind="plain" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={credit.isPending}
            why={!reason.trim() && t("Say why first")}
            onClick={() =>
              credit.mutate({ invoice, reason: reason.trim(), taxable_minor: part ? part.minor : null })
            }
          >
            {t("Issue credit note")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("Why")} error={credit.error?.message}>
          <Input autoFocus value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
        <Field label={t("Amount before tax")} optional hint={t("Leave empty to take back everything left.")}>
          <MoneyInput value={part} onChange={setPart} currency={total.currency} />
        </Field>
      </div>
    </Dialog>
  );
}
