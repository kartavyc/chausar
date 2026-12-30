import { ChevronDown, Plus } from "lucide-react";
import { useState } from "react";
import { useAction, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, Menu, Page, Section, Segmented, Waiting } from "@/kit";
import { useCan, useMay, useRole } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { Bank } from "./bank";
import { Customers } from "./customers";
import { ExpenseDialog } from "./expense-dialog";
import { Expected } from "./expected";
import { DocList } from "./lists";
import { type Kind, NewDocument } from "./new-document";
import { OfferForm, offerPath } from "./offer";
import { Overview } from "./overview";

const primary = ["overview", "invoice", "expense", "payment"] as const;
const more = ["offers", "orders", "repeating", "bank", "expected", "customers"] as const;
type Destination = (typeof primary)[number] | (typeof more)[number];
const names: Record<Destination, () => string> = {
  overview: () => t("Overview"),
  invoice: () => t("Invoices"),
  expense: () => t("Expenses"),
  payment: () => t("Payments"),
  offers: () => t("Offers"),
  orders: () => t("Orders"),
  repeating: () => t("Repeating"),
  bank: () => t("Bank"),
  expected: () => t("Expected"),
  customers: () => t("Customers"),
};

export default function MoneyScreen() {
  const { path, query } = usePlace();
  // Older links can have both keys. A specialist tab always took precedence.
  const extra = more.find((k) => k === query.get("tab"));
  const here = extra ?? primary.find((k) => k === query.get("view")) ?? "overview";
  const select = (next: Destination) => {
    const q = new URLSearchParams(query);
    q.delete("tab");
    q.delete("view");
    if (next !== "overview") q.set(more.some((k) => k === next) ? "tab" : "view", next);
    go(path + (q.size ? "?" + q : ""), { replace: true });
  };
  const [making, setMaking] = useState<Kind | "expense" | null>(null);
  const can = useCan();
  const role = useRole();
  const online = useStatus().state === "online";
  const available = (view: Destination) => {
    switch (view) {
      case "overview":
        return can("money.summary") && can("money.receivables") && can("objects.query");
      case "bank":
        return can("money.bank_lines");
      case "expected":
        return can("money.forecast") && can("money.recurring_revenue");
      case "customers":
        return (
          can("money.customer_economics") && can("money.profit_by_customer") && can("money.unit_economics")
        );
      default:
        return can("objects.query");
    }
  };
  const options = [
    can("money.invoice_create") && { label: t("Write an invoice"), onSelect: () => setMaking("invoice") },
    can("money.offer_save") &&
      can("objects.get") &&
      can("objects.query") && {
        label: t("Write an offer"),
        onSelect: () => go(offerPath({ customer: "" })),
      },
    can("money.order_create") && { label: t("Record an order"), onSelect: () => setMaking("order") },
    can("money.recurring_save") && { label: t("Set up a repeating bill"), onSelect: () => setMaking("plan") },
    can("money.expense_record") && { label: t("Record an expense"), onSelect: () => setMaking("expense") },
  ];
  const panel = query.has("panel");
  return (
    <Page
      title={t("Money")}
      width="wide"
      actions={
        <Menu
          label={t("Write something new")}
          trigger={
            <Button
              kind={panel || making || here === "bank" ? "plain" : "primary"}
              icon={Plus}
              why={!options.some(Boolean) && t("Only people who manage money can do this")}
            >
              {t("New")}
            </Button>
          }
          items={options}
        />
      }
      tools={
        <>
          <Segmented
            label={t("What to look at")}
            value={here}
            onChange={select}
            options={primary.map((value) => ({ value, label: names[value](), disabled: !available(value) }))}
          />
          <Menu
            label={t("More views")}
            trigger={
              <Button kind={extra ? "plain" : "ghost"} size="sm">
                {t("More views")} <ChevronDown size={14} aria-hidden />
              </Button>
            }
            items={more.map((k) => ({
              label: names[k](),
              disabled: !available(k),
              onSelect: () => select(k),
            }))}
          />
        </>
      }
    >
      {!online ? (
        <p role="status">{t("Current balances could not be verified.")}</p>
      ) : !role ? (
        <Waiting rows={2} />
      ) : !available(here) ? (
        <Empty title={t("You do not have access to this view.")} />
      ) : (
        <>
          {here === "overview" && (
            <Overview
              invoices={() => select("invoice")}
              bank={() => select("bank")}
              write={() => setMaking("invoice")}
            />
          )}
          {(here === "invoice" || here === "expense" || here === "payment") && (
            <Section
              title={names[here]()}
              aside={
                here === "payment" &&
                available("bank") && (
                  <Button size="sm" onClick={() => select("bank")}>
                    {t("Bank statement")}
                  </Button>
                )
              }
            >
              <DocList key={here} kind={here} />
            </Section>
          )}
          {(here === "offers" || here === "orders") && (
            <Section title={names[here]()}>
              <DocList key={here} kind={here === "offers" ? "offer" : "order"} />
            </Section>
          )}
          {here === "repeating" && <Repeating />}
          {here === "bank" && <Bank panel={panel} />}
          {here === "expected" && <Expected />}
          {here === "customers" && <Customers />}
        </>
      )}
      {here === "offers" && query.has("offerFor") && !panel && (
        <OfferForm query={query} close={() => go("/money?tab=offers", { replace: true })} />
      )}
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
