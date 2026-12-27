import { Plus } from "lucide-react";
import { useMemo, useState } from "react";
import type { Figure, Money, Summary } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Chart,
  Dialog,
  Facts,
  Field,
  Load,
  Menu,
  MoneyInput,
  Page,
  Section,
  Segmented,
  money,
} from "@/kit";
import { useMay } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { GoalLine } from "../dashboards/goal";
import { Bank } from "./bank";
import { Customers } from "./customers";
import { ExpenseDialog } from "./expense-dialog";
import { Expected } from "./expected";
import { DocList, type ListKind } from "./lists";
import { type Kind, NewDocument } from "./new-document";
import { localDay } from "./parts";

/** This month, from the 1st to today, in the workspace's own dates. */
function thisMonth() {
  const d = new Date();
  const ym = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
  return { from: `${ym}-01`, to: localDay(d) };
}

type Tab = "overview" | "offers" | "orders" | "repeating" | "bank" | "expected" | "customers";
const TABS: [Tab, () => string][] = [
  ["overview", () => t("Overview")],
  ["offers", () => t("Offers")],
  ["orders", () => t("Orders")],
  ["repeating", () => t("Repeating")],
  ["bank", () => t("Bank")],
  ["expected", () => t("Expected")],
  ["customers", () => t("Customers")],
];

export default function MoneyScreen() {
  const [tab, setTab] = useQueryValue("tab");
  const [view, setView] = useQueryValue("view");
  const [making, setMaking] = useState<Kind | "expense" | null>(null);
  const manage = useMay("money.invoice_create");
  const here = (TABS.find(([k]) => k === tab)?.[0] ?? "overview") as Tab;
  return (
    <Page
      title={t("Money")}
      width="wide"
      actions={
        <Menu
          label={t("Write something new")}
          trigger={
            <Button kind="primary" icon={Plus} why={!manage && t("Only people who manage money can do this")}>
              {t("New")}
            </Button>
          }
          items={
            manage
              ? [
                  { label: t("Write an invoice"), onSelect: () => setMaking("invoice") },
                  { label: t("Write an offer"), onSelect: () => setMaking("offer") },
                  { label: t("Record an order"), onSelect: () => setMaking("order") },
                  { label: t("Set up a repeating bill"), onSelect: () => setMaking("plan") },
                  "separator",
                  { label: t("Record an expense"), onSelect: () => setMaking("expense") },
                ]
              : []
          }
        />
      }
      tools={
        <div className="overflow-x-auto">
          <Segmented
            label={t("What to look at")}
            value={here}
            onChange={(v) => setTab(v === "overview" ? null : v)}
            options={TABS.map(([value, label]) => ({ value, label: label() }))}
          />
        </div>
      }
    >
      {here === "overview" && (
        <>
          <Goal />
          <Month />
          <Owed />
          <Section
            title={t("Records")}
            aside={
              <Segmented
                label={t("Show")}
                value={view ?? "invoice"}
                onChange={(v) => setView(v === "invoice" ? null : v)}
                options={[
                  { value: "invoice", label: t("Invoices") },
                  { value: "payment", label: t("Payments") },
                  { value: "expense", label: t("Expenses") },
                ]}
              />
            }
          >
            <DocList kind={(view ?? "invoice") as ListKind} />
          </Section>
        </>
      )}
      {here === "offers" && (
        <Section title={t("Offers")}>
          <DocList kind="offer" />
        </Section>
      )}
      {here === "orders" && (
        <Section title={t("Orders")}>
          <DocList kind="order" />
        </Section>
      )}
      {here === "repeating" && <Repeating />}
      {here === "bank" && <Bank />}
      {here === "expected" && <Expected />}
      {here === "customers" && <Customers />}
      {making === "expense" && <ExpenseDialog close={() => setMaking(null)} />}
      {making && making !== "expense" && <NewDocument kind={making} close={() => setMaking(null)} />}
    </Page>
  );
}

/** Bills that raise themselves each month, quarter or year: the plans, and a way to raise what is due now. */
function Repeating() {
  const run = useAction("money.recurring_run");
  const may = useMay("money.recurring_run");
  return (
    <Section
      title={t("Repeating bills")}
      aside={
        <Button
          size="sm"
          busy={run.isPending}
          why={!may && t("Only people who manage money can do this")}
          onClick={() => run.mutate({})}
        >
          {t("Raise what is due now")}
        </Button>
      }
    >
      {run.data && (
        <p role="status" className="mb-3 text-fg2">
          {run.data.invoices.length
            ? t("{n} draft invoices raised. Look them over and issue them.", { n: run.data.invoices.length })
            : t("Nothing was due.")}
        </p>
      )}
      <DocList kind="recurring_plan" />
    </Section>
  );
}

function Goal() {
  const period = useMemo(() => thisMonth(), []);
  const goal = useOp("money.goal", period);
  const [editing, setEditing] = useState(false);
  return (
    <Section
      title={t("This month")}
      aside={
        <Button size="sm" kind="ghost" onClick={() => setEditing(true)}>
          {goal.data?.goal_minor ? t("Change goal") : t("Set a goal")}
        </Button>
      }
    >
      <Load query={goal}>{(g) => <GoalLine g={g} />}</Load>
      {editing && goal.data && (
        <GoalDialog
          current={
            goal.data.goal_minor ? { minor: goal.data.goal_minor, currency: goal.data.currency } : null
          }
          currency={goal.data.currency}
          close={() => setEditing(false)}
        />
      )}
    </Section>
  );
}

function GoalDialog({
  current,
  currency,
  close,
}: {
  current: Money | null;
  currency: string;
  close: () => void;
}) {
  const [value, setValue] = useState<Money | null>(current);
  const save = useAction("money.goal_save", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Monthly goal")}
      width="sm"
      actions={
        <Button
          kind="primary"
          busy={save.isPending}
          why={!value && t("Type an amount first")}
          onClick={() => value && save.mutate({ monthly_minor: value.minor, currency: value.currency })}
        >
          {t("Save goal")}
        </Button>
      }
    >
      <Field label={t("Money to bring in each month")} error={save.error?.message}>
        <MoneyInput value={value} onChange={setValue} currency={currency} autoFocus />
      </Field>
    </Dialog>
  );
}

/** Every currency the period used, each figure in words. */
const all = (f: Record<string, Figure>) =>
  Object.values(f)
    .filter((x) => x.minor !== 0)
    .map((x) => money(x))
    .join(", ") || "–";

/** As `all`, and no row when there is nothing. */
const some = (f: Record<string, Figure>) => (Object.values(f).some((x) => x.minor !== 0) ? all(f) : null);
/**
 * Whether earned is just what was billed less the credit notes. It is not when work of one month is
 * billed in another, and then it needs its own row, or the profit would not add up.
 */
const same = (earned: Record<string, Figure>, billed: Record<string, Figure>, back: Record<string, Figure>) =>
  [...new Set([...Object.keys(earned), ...Object.keys(billed), ...Object.keys(back)])].every(
    (k) => (earned[k]?.minor ?? 0) === (billed[k]?.minor ?? 0) - (back[k]?.minor ?? 0),
  );

function Month() {
  const period = useMemo(() => thisMonth(), []);
  const s = useOp("money.summary", period);
  return (
    <Load query={s}>
      {(x: Summary) => (
        <Facts
          className="mb-8"
          rows={[
            [t("Billed, before tax"), all(x.billed)],
            [t("Taken back by credit notes"), some(x.credited)],
            [t("Earned this month"), same(x.earned, x.billed, x.credited) ? null : all(x.earned)],
            [t("Received"), all(x.received)],
            [t("Paid back"), some(x.refunded)],
            [t("Spent"), all(x.expenses)],
            [t("Profit"), all(x.profit)],
            [t("Tax deducted by customers"), Object.keys(x.tds).length ? all(x.tds) : null],
          ]}
        />
      )}
    </Load>
  );
}

const BUCKETS: [string, string][] = [
  ["not_due", "Not yet due"],
  ["1_30", "1 to 30 days late"],
  ["31_60", "31 to 60 days late"],
  ["61_90", "61 to 90 days late"],
  ["over_90", "Over 90 days late"],
];

function Owed() {
  const owed = useOp("money.receivables", {});
  return (
    <Load query={owed}>
      {(r) => {
        const [cur, buckets] = Object.entries(r.buckets)[0] ?? [];
        if (!cur || !buckets) return null;
        const by = new Map(buckets.map((b) => [b.name, b.minor]));
        return (
          <Section title={t("Owed to you: {total}", { total: all(r.total) })}>
            <Chart
              kind="bar"
              label={t("Owed to you by how late it is")}
              labels={BUCKETS.map(([, l]) => t(l))}
              series={[{ name: t("Owed"), values: BUCKETS.map(([k]) => by.get(k) ?? 0) }]}
              format={(n) => money({ minor: n, currency: cur })}
              tick={(n) => money({ minor: n, currency: cur }, { compact: true })}
              height={180}
            />
          </Section>
        );
      }}
    </Load>
  );
}
