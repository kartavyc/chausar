import { type FormEvent, useId, useState } from "react";
import type { Object as Obj, Treatment } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { CustomerPick, LinesEditor, emptyRow, offerRows, rowsReady, toLines } from "./parts";

type Selection = { customer: string; opportunity?: string; version?: number };

export function eligible(o: Obj, customer: string, workspace: string) {
  return (
    o.type === "opportunity" &&
    o.workspace_id === workspace &&
    !o.archived &&
    !o.merged_into &&
    (o.state === "open" || o.state === "proposal") &&
    o.fields.customer === customer
  );
}

// Only identifiers and the reviewed revision travel with the page. Never put names, prices or notes in history.
export function offerPath({ customer, opportunity, version }: Selection) {
  const q = new URLSearchParams({ tab: "offers", offerFor: customer });
  if (opportunity) {
    q.set("opportunity", opportunity);
    if (version != null) q.set("revision", String(version));
  }
  return "/money?" + q;
}

export function WriteOffer({ record }: { record: Obj }) {
  const can = useCan();
  if (
    !can("money.offer_save") ||
    !can("objects.query") ||
    !can("objects.get") ||
    record.archived ||
    record.merged_into
  )
    return null;
  const customer = record.type === "customer" ? record.id : record.fields.customer;
  if (typeof customer !== "string" || !customer)
    return (
      <p className="text-sm text-fg2">
        {t("Choose a customer on this opportunity before writing an offer.")}
      </p>
    );
  if (record.type !== "customer" && !eligible(record, customer, record.workspace_id))
    return (
      <p className="text-sm text-fg2">
        {t("This opportunity is closed. Start a separate offer from the customer record.")}
      </p>
    );
  const selection =
    record.type === "customer" ? { customer } : { customer, opportunity: record.id, version: record.version };
  return (
    <Button size="sm" onClick={() => go(offerPath(selection))}>
      {t("Write an offer")}
    </Button>
  );
}

export function OfferForm({
  query,
  draft,
  close,
}: {
  query?: URLSearchParams;
  draft?: Obj;
  close: () => void;
}) {
  const form = useId();
  const can = useCan();
  const workspace = useWorkspace();
  const currency = String(draft?.fields.currency ?? workspace.currency);
  const [edit, setEdit] = useState<Selection>(() => ({
    customer: String(draft?.fields.customer ?? ""),
    opportunity: typeof draft?.fields.opportunity === "string" ? draft.fields.opportunity : undefined,
  }));
  const selection = query
    ? {
        customer: query.get("offerFor") ?? "",
        opportunity: query.get("opportunity") || undefined,
        version: Number(query.get("revision")),
      }
    : edit;
  const change = (next: Selection) => (query ? go(offerPath(next), { replace: true }) : setEdit(next));
  const { customer, opportunity, version } = selection;
  const [rows, setRows] = useState(() => (draft ? offerRows(draft) : [emptyRow()]));
  const [adding, setAdding] = useState(false);
  const [until, setUntil] = useState(String(draft?.fields.valid_until ?? ""));
  const topics = ["objects", "privacy", "devices"];
  const permitted = can("money.offer_save") && can("objects.get") && can("objects.query");
  const buyer = useOp("objects.get", { id: customer }, { enabled: permitted && !!customer, topics });
  const party = !permitted || buyer.error ? undefined : buyer.data;
  const validBuyer =
    party &&
    party.workspace_id === workspace.id &&
    party.id === customer &&
    !party.archived &&
    !party.merged_into &&
    ["customer", "person", "organisation", "lead"].includes(party.type);
  const choices = useOp(
    "objects.query",
    {
      type: "opportunity",
      where: [
        { field: "customer", op: "eq", value: customer },
        { field: "state", op: "in", value: ["open", "proposal"] },
      ],
      sort: [{ field: "updated_at", dir: "desc" }],
      limit: 1000,
    },
    { enabled: permitted && !!validBuyer, topics },
  );
  // A record opened directly may be outside the picker page. Recheck its exact ID and buyer.
  const selected = useOp(
    "objects.get",
    { id: opportunity ?? "" },
    { enabled: permitted && !!validBuyer && !!opportunity, topics },
  );
  const sale = selected.error ? undefined : selected.data;
  const current = sale && sale.id === opportunity && eligible(sale, customer, workspace.id);
  const stale = opportunity && (!current || (version != null && sale.version !== version));
  const options = (choices.error ? [] : (choices.data?.rows ?? [])).filter((o) =>
    eligible(o, customer, workspace.id),
  );
  if (current && !options.some((o) => o.id === sale.id)) options.unshift(sale);
  const save = useAction("money.offer_save", { quiet: true });
  const checking = buyer.isLoading || selected.isLoading || (!opportunity && choices.isLoading);
  const missing =
    (!permitted && t("Only people who manage money can do this")) ||
    (!customer && t("Choose a customer first")) ||
    (checking && t("Checking the customer and opportunity")) ||
    (!validBuyer && t("Customer unavailable")) ||
    (stale && t("This opportunity changed or is unavailable. Choose again or continue without it.")) ||
    (!rowsReady(rows) && t("Fill in every line: what, how many and the price")) ||
    false;
  function submit(e: FormEvent) {
    e.preventDefault();
    if (missing || save.isPending || adding) return;
    const treatment = draft?.fields.tax_treatment as Treatment | undefined;
    const input = {
      id: draft?.id,
      version: draft?.version,
      customer,
      opportunity,
      opportunity_version: current ? sale.version : undefined,
      clear_opportunity: !!draft?.fields.opportunity && !opportunity,
      currency,
      lines: toLines(rows),
      valid_until: until || null,
      terms: draft?.fields.terms as string | undefined,
      tax_treatment: treatment === "none" ? undefined : treatment,
    };
    save.mutate(input, {
      onSuccess: (result) => {
        close();
        if (!draft) openPanel("doc", result.id);
      },
    });
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !save.isPending && close()}
      title={draft ? t("Correct the offer") : t("Write an offer")}
      about={t("A priced proposal. It is not sent from here: mark it sent when you have sent it.")}
      width="lg"
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" type="submit" form={form} busy={save.isPending} why={missing}>
            {t("Save offer")}
          </Button>
        </>
      }
    >
      <form id={form} onSubmit={submit} className="flex flex-col gap-4">
        {!permitted ? (
          <p role="status">{t("Only people who manage money can do this")}</p>
        ) : !customer ? (
          <Field label={t("Customer")}>
            <CustomerPick value={null} onChange={(id) => change({ customer: id })} />
          </Field>
        ) : (
          <div className="flex flex-wrap items-center justify-between gap-2">
            {buyer.isLoading ? (
              <Waiting rows={1} />
            ) : validBuyer ? (
              <p>
                {t("Customer")} · <bdi>{party.title}</bdi>
              </p>
            ) : (
              <p role="alert">{t("Customer unavailable")}</p>
            )}
            {!draft && (
              <Button size="sm" onClick={() => change({ customer: "" })}>
                {t("Choose another customer")}
              </Button>
            )}
          </div>
        )}
        {buyer.error && <ErrorNote error={buyer.error} onRetry={() => void buyer.refetch()} />}
        {validBuyer && (
          <>
            {choices.error && <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />}
            {checking ? (
              <Waiting rows={1} />
            ) : (
              <>
                <Field
                  label={t("Sales opportunity")}
                  optional
                  error={
                    stale
                      ? t("This opportunity changed or is unavailable. Choose again or continue without it.")
                      : undefined
                  }
                  hint={
                    !opportunity && !options.length && !choices.error
                      ? t("No open opportunities for this customer. You can save the offer without one.")
                      : undefined
                  }
                >
                  <Select
                    value={stale ? null : (opportunity ?? "none")}
                    onChange={(id) => {
                      const o = options.find((row) => row.id === id);
                      if (id === "none") change({ customer });
                      else if (o) change({ customer, opportunity: o.id, version: o.version });
                    }}
                    options={[
                      { value: "none", label: t("Continue without an opportunity") },
                      ...options.map((o) => ({ value: o.id, label: saleName(o) })),
                    ]}
                  />
                </Field>
                {!opportunity && can("objects.create") && !choices.error && (
                  <Button size="sm" className="self-start" onClick={() => setAdding(true)}>
                    {t("Add a sales opportunity")}
                  </Button>
                )}
                {choices.data && choices.data.total > options.length && (
                  <p>{t("Showing {n} of {total}", { n: options.length, total: choices.data.total })}</p>
                )}
              </>
            )}
          </>
        )}
        <LinesEditor rows={rows} onChange={setRows} currency={currency} />
        <Field label={t("Good until")} optional>
          <Input type="date" value={until} onChange={(e) => setUntil(e.target.value)} />
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </form>
      {adding && validBuyer && can("objects.create") && (
        <AddOpportunity
          key={customer}
          buyer={party}
          close={() => setAdding(false)}
          added={(o) => {
            setAdding(false);
            change({ customer, opportunity: o.id, version: o.version });
          }}
        />
      )}
    </Dialog>
  );
}

export function saleName(o: Obj) {
  return typeof o.fields.source === "string" && o.fields.source ? o.title + " · " + o.fields.source : o.title;
}

// An opportunity is an independent customer record. The owner explicitly saves it before using it.
function AddOpportunity({ buyer, close, added }: { buyer: Obj; close: () => void; added: (o: Obj) => void }) {
  const [title, setTitle] = useState("");
  const [source, setSource] = useState("");
  const add = useAction("objects.create", { quiet: true });
  const form = useId();
  return (
    <Dialog
      open
      title={t("Add a sales opportunity")}
      about={t("This saves a separate record for {name}, even if you cancel the offer.", {
        name: buyer.title,
      })}
      onOpenChange={(open) => !open && !add.isPending && close()}
      actions={
        <>
          <Button onClick={close} disabled={add.isPending}>
            {t("Cancel")}
          </Button>
          <Button type="submit" form={form} kind="primary" disabled={!title.trim()} busy={add.isPending}>
            {t("Save and select")}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (title.trim() && !add.isPending)
            add.mutate(
              {
                type: "opportunity",
                fields: { title: title.trim(), customer: buyer.id, source: source.trim() || undefined },
              },
              { onSuccess: added },
            );
        }}
      >
        <Field label={t("What did they ask for?")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label={t("How did they find you?")} optional>
          <Input value={source} onChange={(e) => setSource(e.target.value)} />
        </Field>
        {add.error && <ErrorNote error={add.error} />}
      </form>
    </Dialog>
  );
}
