/** The bank statement: bring a file in, see what matched what, and settle the rest by hand. */
import { type ChangeEvent, useState } from "react";
import type { BankLine, ImportResult, Mapping } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  ErrorNote,
  Field,
  Load,
  Section,
  Segmented,
  Select,
  StateLabel,
  Table,
  Textarea,
  date,
  money,
} from "@/kit";
import { useMay } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { CATEGORIES } from "./expense-dialog";
import { WORDS } from "./words";

const day = (v: string) => date(Date.parse(`${v}T00:00:00`));
const FIELDS: [keyof Mapping, () => string][] = [
  ["date", () => t("Date")],
  ["description", () => t("What it says")],
  ["amount", () => t("Amount")],
  ["mark", () => t("Dr or Cr, beside the amount")],
  ["credit", () => t("Money in")],
  ["debit", () => t("Money out")],
  ["reference", () => t("Reference")],
];

export function Bank() {
  const [state, setState] = useState<"unmatched" | "matched" | "ignored" | "all">("unmatched");
  const [importing, setImporting] = useState(false);
  const [matching, setMatching] = useState<BankLine | null>(null);
  const may = useMay("money.bank_import");
  const lines = useOp("money.bank_lines", state === "all" ? {} : { state }, {
    keep: true,
    topics: ["money", "objects"],
  });
  const ignore = useAction("money.bank_ignore");
  return (
    <Section title={t("Bank statement")}>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <Segmented
          label={t("Show lines")}
          value={state}
          onChange={setState}
          options={[
            { value: "unmatched", label: t("Not matched") },
            { value: "matched", label: t("Matched") },
            { value: "ignored", label: t("Set aside") },
            { value: "all", label: t("All") },
          ]}
        />
        <Button
          kind="primary"
          size="sm"
          why={!may && t("Only people who manage money can do this")}
          onClick={() => setImporting(true)}
        >
          {t("Bring in a statement")}
        </Button>
      </div>
      <Load
        query={lines}
        isEmpty={(l) => l.length === 0}
        empty={
          <Empty title={t("No statement lines here")}>
            {t(
              "Bring in the file your bank gives you, as a CSV. Lines are matched to invoices for you to confirm; nothing is recorded until you do.",
            )}
          </Empty>
        }
      >
        {(rows) => (
          <Table
            label={t("Bank statement lines")}
            rows={rows}
            id={(r) => r.id}
            className="max-h-[32rem]"
            onOpen={(r) => (r.payment_id ? openPanel("doc", r.payment_id) : setMatching(r))}
            columns={[
              { id: "date", title: t("Date"), cell: (r) => day(r.on_date), sort: (r) => r.on_date },
              { id: "what", title: t("What it says"), cell: (r) => r.description },
              {
                id: "state",
                title: t("State"),
                cell: (r) => <StateLabel state={r.state} words={WORDS} />,
                hide: "narrow",
              },
              {
                id: "amount",
                title: t("Amount"),
                align: "right",
                cell: (r) => money({ minor: r.amount_minor, currency: r.currency }),
                sort: (r) => r.amount_minor,
              },
              {
                id: "set",
                title: "",
                cell: (r) =>
                  r.state === "matched" ? null : (
                    <Button
                      size="sm"
                      kind="ghost"
                      onClick={(e) => {
                        e.stopPropagation();
                        ignore.mutate({ line: r.id, restore: r.state === "ignored" });
                      }}
                    >
                      {r.state === "ignored" ? t("Bring back") : t("Set aside")}
                    </Button>
                  ),
                width: "7rem",
                hide: "narrow",
              },
            ]}
          />
        )}
      </Load>
      {importing && <Import close={() => setImporting(false)} />}
      {matching && <Match line={matching} close={() => setMatching(null)} />}
    </Section>
  );
}

function Import({ close }: { close: () => void }) {
  const [csv, setCsv] = useState("");
  const [mapping, setMapping] = useState<Mapping | null>(null);
  const [seen, setSeen] = useState<ImportResult | null>(null);
  const look = useAction("money.bank_import", {
    quiet: true,
    onSuccess: (r) => {
      setSeen(r);
      setMapping(r.mapping);
    },
  });
  const bring = useAction("money.bank_import", { quiet: true, onSuccess: (r) => setSeen(r) });
  const done = bring.isSuccess && bring.data;
  const read = (e: ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    if (f)
      void f.text().then((x) => {
        setCsv(x);
        setSeen(null);
        look.mutate({ csv: x, preview: true });
      });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Bring in a bank statement")}
      about={t("Lines already brought in are skipped, so it is safe to bring the same file twice.")}
      width="lg"
      actions={
        done ? (
          <Button kind="primary" onClick={close}>
            {t("Done")}
          </Button>
        ) : (
          <>
            <Button onClick={close}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              busy={bring.isPending}
              why={(!seen || seen.lines.length === 0) && t("Look at the file first")}
              onClick={() => bring.mutate({ csv, mapping })}
            >
              {t("Bring in {n} lines", { n: seen?.lines.length ?? 0 })}
            </Button>
          </>
        )
      }
    >
      <div className="flex flex-col gap-4">
        {!done && (
          <>
            <Field label={t("The statement file")} hint={t("A CSV, as your bank gives it.")}>
              <input
                type="file"
                accept=".csv,text/csv"
                aria-label={t("The statement file")}
                onChange={read}
                className="text-sm"
              />
            </Field>
            <Field label={t("Or paste it here")} optional>
              <Textarea
                rows={4}
                value={csv}
                onChange={(e) => {
                  setCsv(e.target.value);
                  setSeen(null);
                }}
              />
            </Field>
            <Button
              size="sm"
              className="self-start"
              busy={look.isPending}
              why={!csv.trim() && t("Choose a file or paste it first")}
              onClick={() => look.mutate({ csv, preview: true })}
            >
              {t("Look at it")}
            </Button>
          </>
        )}
        {look.error && <ErrorNote error={look.error} />}
        {bring.error && <ErrorNote error={bring.error} />}
        {done && seen && (
          <p role="status">
            {t("{added} lines brought in. {already} were there already.", {
              added: seen.added,
              already: seen.already_there,
            })}
          </p>
        )}
        {!done && seen && mapping && (
          <>
            <p className="text-fg2">{t("We read these columns like this. If one is wrong, change it.")}</p>
            <div className="grid grid-cols-2 gap-3">
              {FIELDS.map(([key, label]) => (
                <Field key={key} label={label()} optional={key !== "date" && key !== "description"}>
                  <Select
                    value={mapping[key] == null ? "-" : String(mapping[key])}
                    onChange={(v) => {
                      const next = { ...mapping, [key]: v === "-" ? null : Number(v) };
                      setMapping(next);
                      look.mutate({ csv, mapping: next, preview: true });
                    }}
                    options={[
                      { value: "-", label: t("Not in the file") },
                      ...seen.headers.map((h, i) => ({ value: String(i), label: h })),
                    ]}
                  />
                </Field>
              ))}
            </div>
            {seen.problems.length > 0 && (
              <ul className="list-disc pl-5 text-fg2">
                {seen.problems.slice(0, 5).map((p) => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            )}
            <p>{t("{n} lines will come in. The first few:", { n: seen.lines.length })}</p>
            <ul className="divide-y divide-line border-y border-line">
              {seen.lines.slice(0, 6).map((l, i) => (
                <li key={i} className="flex justify-between gap-3 py-1.5">
                  <span className="min-w-0 truncate">
                    {l.on_date} · {l.description}
                  </span>
                  <span className="nums shrink-0">
                    {l.amount_minor < 0 ? t("Out") : t("In")}{" "}
                    {money({ minor: Math.abs(l.amount_minor), currency: l.currency })}
                  </span>
                </li>
              ))}
            </ul>
            <p className="text-sm text-mute">
              {t("A row marked Dr is money going out. A row marked Cr is money coming in.")}
            </p>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** One line: the invoices it may be paying, or what the cost was, for the person to confirm. */
function Match({ line, close }: { line: BankLine; close: () => void }) {
  const incoming = line.amount_minor > 0;
  const suggest = useOp("money.bank_suggest", { line: line.id }, { enabled: incoming });
  const confirmIt = useAction("money.bank_confirm", { quiet: true, onSuccess: close });
  const setAside = useAction("money.bank_ignore", { onSuccess: close });
  const [category, setCategory] = useState("other");
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={incoming ? t("Which invoice is this for?") : t("Record this as a cost")}
      about={`${day(line.on_date)} · ${line.description} · ${money({ minor: line.amount_minor, currency: line.currency })}`}
      width="md"
      actions={
        <>
          <Button busy={setAside.isPending} onClick={() => setAside.mutate({ line: line.id })}>
            {t("Set this line aside")}
          </Button>
          <Button onClick={close}>{t("Not now")}</Button>
        </>
      }
    >
      {incoming ? (
        <Load
          query={suggest}
          isEmpty={(s) => s.length === 0}
          empty={
            <Empty title={t("No invoice looks like this")}>
              {t("Record the payment from the invoice itself, then set this line aside.")}
            </Empty>
          }
        >
          {(list) => (
            <ul className="divide-y divide-line border-y border-line">
              {list.map((s) => (
                <li key={s.invoice} className="flex items-center justify-between gap-3 py-2">
                  <span className="min-w-0">
                    {s.number ?? t("An invoice")}
                    <span className="block text-sm text-mute">
                      {t("Left to pay {left}", {
                        left: money({ minor: s.balance_minor, currency: line.currency }),
                      })}
                      {" · "}
                      {s.reasons.join(" ")}
                    </span>
                  </span>
                  <Button
                    size="sm"
                    busy={confirmIt.isPending}
                    onClick={() => confirmIt.mutate({ line: line.id, invoice: s.invoice })}
                  >
                    {t("This one")}
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </Load>
      ) : (
        <div className="flex flex-col gap-3">
          <Field label={t("Kind of cost")}>
            <Select value={category} onChange={setCategory} options={CATEGORIES()} />
          </Field>
          <Button
            kind="primary"
            className="self-start"
            busy={confirmIt.isPending}
            onClick={() => confirmIt.mutate({ line: line.id, category })}
          >
            {t("Record the cost")}
          </Button>
        </div>
      )}
      {confirmIt.error && <ErrorNote error={confirmIt.error} className="mt-3" />}
    </Dialog>
  );
}
