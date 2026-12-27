import { useState } from "react";
import type { Candidate, Object as ObjectRecord } from "@/contracts";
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
        {t("Linking an entry in the books does not verify a payment with the provider.")}
      </p>
      <Receipts id={record.id} candidate={c.id} />
    </Section>
  );
}

function Receipts({ id, candidate }: { id: string; candidate: string }) {
  const can = useCan();
  const record = useOp("objects.get", { id, links: true }, { topics: ["objects"] });
  const check = useAction("careers.payment_check", { quiet: true });
  // The engine keeps this list from the provider's own answers. Nobody can link an entry into it.
  const confirmed = (r: ObjectRecord, payment: string) =>
    !!r.links?.some((l) => l.direction === "out" && l.rel === "confirmed_payments" && l.id === payment);
  return (
    <Load query={record}>
      {(r) => (
        <div className="flex flex-col items-start gap-2">
          {r.links
            ?.filter((l) => l.direction === "out" && l.rel === "payment" && l.type === "payment")
            .map((l) => (
              <div key={l.id} className="flex flex-wrap items-center gap-2">
                <Button size="sm" onClick={() => openPanel("doc", l.id)}>
                  {l.title}
                </Button>
                <span className="text-sm text-fg2">
                  {confirmed(r, l.id) ? t("Confirmed by provider") : t("Unverified by provider")}
                </span>
                {can("careers.payment_check") && !confirmed(r, l.id) && (
                  <Button
                    size="sm"
                    kind="ghost"
                    busy={check.isPending}
                    onClick={() => check.mutate({ candidate_id: candidate, payment_id: l.id })}
                  >
                    {t("Ask the team to check")}
                  </Button>
                )}
              </div>
            ))}
          {check.error && <ErrorNote error={check.error} />}
          {check.data && <p role="status">{said(check.data.text)}</p>}
          {can("objects.link") && <LinkReceipt id={id} reload={() => void record.refetch()} />}
        </div>
      )}
    </Load>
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
