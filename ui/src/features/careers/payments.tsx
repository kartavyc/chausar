import { useState } from "react";
import type { Candidate, RecordLink } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Input, Load, Section, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { amountOf } from "../money/parts";

// The projected record has a separate id. The short reference is unique within a workspace.
export function Payments({ c }: { c: Candidate }) {
  const can = useCan();
  const enabled = can("objects.query") && can("objects.get");
  const records = useOp(
    "objects.query",
    { type: "candidate", where: [{ field: "label", op: "eq", value: c.ref }], limit: 2 },
    { enabled, topics: ["objects"] },
  );
  const record = records.data?.rows?.[0];
  if (!enabled || records.data?.total !== 1 || record?.origin !== "module:careers") return null;
  return (
    <Section title={t("Payment records")}>
      <p className="mb-2 text-sm text-fg2">
        {t("Linking an entry in the books does not verify a payment with the provider.")}{" "}
        {t("Checking never charges the customer.")}
      </p>
      <Receipts id={record.id} candidate={c.id} />
    </Section>
  );
}

function Receipts({ id, candidate }: { id: string; candidate: string }) {
  const can = useCan();
  const record = useOp("objects.get", { id, links: true }, { topics: ["objects"] });
  return (
    <Load query={record}>
      {(r) => (
        <div className="flex flex-col items-start gap-2">
          {entries(r.links ?? []).map((payment) => (
            <Payment key={payment.id} candidate={candidate} payment={payment} />
          ))}
          {can("objects.link") && <LinkReceipt id={id} reload={() => void record.refetch()} />}
        </div>
      )}
    </Load>
  );
}

// A workflow can confirm a payment before anyone links it by hand. If both links exist,
// keep the provider confirmation regardless of which one came first.
function entries(links: RecordLink[]) {
  const byId = new Map<string, RecordLink>();
  for (const link of links) {
    if (link.direction !== "out" || link.type !== "payment") continue;
    if (link.rel === "confirmed_payments" || (link.rel === "payment" && !byId.has(link.id)))
      byId.set(link.id, link);
  }
  return [...byId.values()];
}

function Payment({ candidate, payment }: { candidate: string; payment: RecordLink }) {
  const can = useCan();
  const check = useAction("careers.payment_check", { quiet: true });
  const confirmed = payment.rel === "confirmed_payments";
  return (
    <div role="group" aria-label={payment.title} className="flex flex-wrap items-center gap-2">
      <Button size="sm" onClick={() => openPanel("doc", payment.id)}>
        {payment.title}
      </Button>
      <span className="text-sm text-fg2" aria-live="polite">
        {confirmed ? t("Confirmed by provider") : t("Unverified by provider")}
      </span>
      {!confirmed && can("careers.payment_check") && (
        <Button
          size="sm"
          kind="ghost"
          busy={check.isPending}
          onClick={() => check.mutate({ candidate_id: candidate, payment_id: payment.id })}
        >
          {t("Check with provider")}
        </Button>
      )}
      {!confirmed && check.error && <ErrorNote error={check.error} />}
      {!confirmed && check.data && !check.data.confirmed && <p role="status">{said(check.data.text)}</p>}
    </div>
  );
}

function LinkReceipt({ id, reload }: { id: string; reload: () => void }) {
  const [reference, setReference] = useState("");
  const [find, setFind] = useState("");
  const result = useOp(
    "objects.query",
    { type: "payment", where: [{ field: "reference", op: "eq", value: find }], limit: 2 },
    { enabled: !!find },
  );
  const hit = result.data?.total === 1 ? result.data.rows?.[0] : null;
  const receipt = useOp(
    "objects.get",
    { id: hit?.id ?? "", links: true },
    { enabled: !!hit, topics: ["objects"] },
  );
  const link = useAction("objects.link", {
    quiet: true,
    onSuccess: () => {
      setReference("");
      setFind("");
      reload();
    },
  });
  return (
    <>
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("Payment reference")}>
          <Input
            value={reference}
            onChange={(e) => {
              setReference(e.target.value);
              setFind("");
              link.reset();
            }}
          />
        </Field>
        <Button
          size="sm"
          why={!reference.trim() && t("Enter the exact reference first")}
          onClick={() => setFind(reference.trim())}
        >
          {t("Find payment")}
        </Button>
      </div>
      {find && (
        <Load query={result}>
          {() =>
            hit ? (
              <Load query={receipt}>
                {(p) => {
                  const amount = amountOf(p, "amount");
                  if (
                    p.type !== "payment" ||
                    p.fields.reference !== find ||
                    p.archived ||
                    p.fields.customer ||
                    p.links?.some((l) => l.type === "candidate")
                  )
                    return <p>{t("Check this entry in Money. It cannot be linked here.")}</p>;
                  return (
                    <div className="flex flex-wrap items-center gap-2">
                      <Button kind="ghost" size="sm" onClick={() => openPanel("doc", p.id)}>
                        {find} · {amount && money(amount)}
                      </Button>
                      <Button
                        size="sm"
                        busy={link.isPending}
                        onClick={() => link.mutate({ from: id, rel: "payment", to: p.id })}
                      >
                        {t("Link this entry")}
                      </Button>
                    </div>
                  );
                }}
              </Load>
            ) : (
              <p>{t("No unique match. Check the reference in Money.")}</p>
            )
          }
        </Load>
      )}
      {link.error && <ErrorNote error={link.error} />}
    </>
  );
}
