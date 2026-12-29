/** The bank statement: bring a file in, see what matched what, and settle the rest by hand. */
import { type ChangeEvent, useState } from "react";
import type { BankLine as StatementLine, ImportResult, Mapping } from "@/contracts";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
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
import { useOwner } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { BankReversalHistory } from "./bank-history";
import { BankMatch, statementSource } from "./bank-match";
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

export function Bank({ panel = false }: { panel?: boolean }) {
  const { id: server } = useCurrentServer();
  const { id: workspace } = useWorkspace();
  return <BankStatement panel={panel} key={JSON.stringify([server, workspace])} />;
}

function BankStatement({ panel }: { panel: boolean }) {
  const [state, setState] = useState<"unmatched" | "matched" | "ignored" | "all">("unmatched");
  const [importing, setImporting] = useState(false);
  const [matching, setMatching] = useState<StatementLine | null>(null);
  const [history, setHistory] = useState<string | null>(null);
  const owner = useOwner();
  const hasHistory = useHas("activity.states");
  const lines = useOp("money.bank_lines", state === "all" ? {} : { state }, {
    topics: ["money", "objects", "privacy"],
  });
  const historyLine = owner && hasHistory && !lines.error && lines.data?.find((line) => line.id === history);
  const ignore = useAction("money.bank_ignore");
  if (lines.error) return <ErrorNote error={lines.error} onRetry={() => void lines.refetch()} />;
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
            { value: "ignored", label: language() === "hi" ? t("Already set aside") : t("Set aside") },
            { value: "all", label: t("All") },
          ]}
        />
        <Button
          kind={panel || matching || importing ? "plain" : "primary"}
          size="sm"
          why={!owner && t("Only the owner can import a statement.")}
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
            {t("Import a CSV to review receipts and match payments to invoices.")}
          </Empty>
        }
      >
        {(rows) => (
          <Table
            label={t("Bank statement lines")}
            rows={rows}
            id={(r) => r.id}
            className="max-h-[32rem] [&_td]:whitespace-normal [&_td]:wrap-anywhere [&_td_button]:whitespace-normal [&_td_button]:text-left [&_td_button]:h-auto [&_td_button]:py-1"
            onOpen={(r) =>
              r.payment_id ? openPanel("doc", r.payment_id) : r.state === "unmatched" && setMatching(r)
            }
            columns={[
              {
                id: "date",
                title: t("Date"),
                cell: (r) => (
                  <>
                    {day(r.on_date)}
                    <span className="hidden narrow:block">{r.description}</span>
                  </>
                ),
                sort: (r) => r.on_date,
              },
              { id: "what", title: t("What it says"), cell: (r) => r.description, hide: "narrow" },
              { id: "source", title: t("Statement source"), cell: statementSource, hide: "narrow" },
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
              ...(owner && hasHistory
                ? [
                    {
                      id: "history",
                      title: "",
                      cell: (r: StatementLine) =>
                        r.amount_minor > 0 && (
                          <Button size="sm" kind="ghost" onClick={() => setHistory(r.id)}>
                            {t("Reversal history")}
                          </Button>
                        ),
                    },
                  ]
                : []),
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
                filled: (r) => r.state !== "matched",
              },
            ]}
          />
        )}
      </Load>
      {importing && <Import close={() => setImporting(false)} />}
      {matching && <BankMatch line={matching} close={() => setMatching(null)} />}
      {historyLine && <BankReversalHistory line={historyLine} close={() => setHistory(null)} />}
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
            <Field label={t("The statement file")} hint={t("Owner-supplied CSV")}>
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
