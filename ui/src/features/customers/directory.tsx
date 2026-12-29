import { ArrowDown, ArrowUp } from "lucide-react";
import type { Object as Obj, Sort } from "@/contracts";
import { t, tn } from "@/i18n";
import { ErrorNote, StateLabel, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { placeOf } from "../records/kinds";
import { Totals, useBalances } from "./balances";
import { LEAD_STATES, WORDS, leadSource, phone, tagNames } from "./words";

const text = (o: Obj, k: string) => (typeof o.fields[k] === "string" ? (o.fields[k] as string) : "");

/** Bounded pages let names and amounts wrap at their real height, even when
 * the details pane leaves the directory much narrower than the window. */
export function Directory({
  rows,
  leads,
  tags,
  sort,
  onSort,
}: {
  rows: Obj[];
  leads: boolean;
  tags: boolean;
  sort: Sort;
  onSort: (sort: Sort) => void;
}) {
  const { visible, amounts, error, retry } = useBalances(!leads);
  const location = leads ? "company" : "city";
  const extra = leads ? "source" : "since";
  const hasLocation = rows.some((o) => text(o, location));
  const hasExtra = rows.some((o) => text(o, extra));
  const hasContact = rows.some((o) => text(o, "phone") || text(o, "email"));
  function heading(field: string, title: string, className?: string) {
    const active = sort.field === field;
    const asc = active && sort.dir === "asc";
    const Arrow = asc ? ArrowUp : ArrowDown;
    return (
      <th
        scope="col"
        className={className}
        aria-sort={active ? (asc ? "ascending" : "descending") : undefined}
      >
        <button
          type="button"
          className="inline-flex items-center gap-1 rounded-sm py-2 hover:text-fg"
          onClick={() => onSort({ field, dir: asc ? "desc" : "asc" })}
        >
          {title}
          {active && <Arrow size={13} aria-hidden />}
        </button>
      </th>
    );
  }
  return (
    <div className="@container">
      {error && <ErrorNote error={error} onRetry={retry} />}
      <table
        aria-label={leads ? t("Leads") : t("Customers")}
        className="w-full table-fixed text-left wrap-anywhere"
      >
        <thead className="sticky top-0 z-10 bg-bg text-sm text-fg2">
          <tr className="border-b border-line-strong [&>th]:font-medium">
            {heading("name", t("Name"))}
            {hasContact && (
              <th scope="col" className="hidden w-[26%] @min-[38rem]:table-cell">
                {t("Contact")}
              </th>
            )}
            {hasLocation &&
              heading(location, leads ? t("Company") : t("City"), "hidden w-[14%] @min-[51rem]:table-cell")}
            {hasExtra &&
              heading(extra, leads ? t("Source") : t("Since"), "hidden w-[15%] @min-[51rem]:table-cell")}
            <th scope="col" className="w-[40%] text-right @min-[38rem]:w-[25%] @min-[51rem]:w-[19%]">
              {visible ? t("Still owed") : t("Status")}
            </th>
          </tr>
        </thead>
        <tbody
          onKeyDown={(event) => {
            if (event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
            const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
            if (!step) return;
            const current = (event.target as HTMLElement).closest("tr");
            const next = current && event.currentTarget.rows[current.sectionRowIndex + step];
            if (next) {
              event.preventDefault();
              next.querySelector("button")?.focus();
            }
          }}
        >
          {rows.map((o) => {
            const name = o.title || t("Untitled");
            const place = text(o, location);
            const contact = [phone(text(o, "phone")), text(o, "email")].filter(Boolean);
            const detail = leads
              ? leadSource(o.fields.source)
              : text(o, "since") &&
                date(Date.parse(text(o, "since") + "T00:00:00Z"), { year: true, timeZone: "UTC" });
            const balance = amounts?.get(o.id);
            const late = balance?.invoices[0]?.days_late;
            const open = () => openPanel(placeOf(o), o.id);
            return (
              <tr
                key={o.id}
                className="scroll-mt-12 cursor-pointer border-b border-line align-top hover:bg-hover focus-within:bg-hover [&>td]:py-3"
                onClick={(e) => {
                  if (!(e.target as HTMLElement).closest("button") && !window.getSelection()?.toString()) {
                    e.currentTarget.querySelector("button")?.focus({ preventScroll: true });
                    open();
                  }
                }}
              >
                <td className="pr-3">
                  <button
                    type="button"
                    className="max-w-full scroll-mt-12 rounded-sm text-left font-medium hover:underline wrap-anywhere"
                    onClick={open}
                  >
                    <bdi>{name}</bdi>
                    <span className="sr-only">
                      {[place, ...contact]
                        .filter(Boolean)
                        .map((x) => " · " + x)
                        .join("")}
                    </span>
                  </button>
                  {place && <div className="text-sm text-fg2 @min-[51rem]:hidden">{place}</div>}
                  {contact.map((value, i) => (
                    <div key={i} className="text-sm text-fg2 @min-[38rem]:hidden">
                      <bdi>{value}</bdi>
                    </div>
                  ))}
                  {tags && <div className="text-sm text-mute">{tagNames(o.fields.tags).join(", ")}</div>}
                </td>
                {hasContact && (
                  <td className="hidden pr-3 text-sm text-fg2 @min-[38rem]:table-cell">
                    {contact.map((value, i) => (
                      <bdi key={i} className="block">
                        {value}
                      </bdi>
                    ))}
                  </td>
                )}
                {hasLocation && (
                  <td className="hidden pr-2 text-sm text-fg2 @min-[51rem]:table-cell">{place}</td>
                )}
                {hasExtra && (
                  <td className="hidden pr-2 text-sm text-fg2 @min-[51rem]:table-cell">{detail}</td>
                )}
                <td className="text-right text-sm [&_span]:whitespace-normal">
                  {visible &&
                    (balance ? (
                      <Totals balance={balance} />
                    ) : (
                      <span className="block text-mute">
                        {error ? (
                          t("Unavailable")
                        ) : amounts ? (
                          <span title={t("No open invoice balance")}>{t("None")}</span>
                        ) : (
                          "…"
                        )}
                      </span>
                    ))}
                  {late != null && late > 0 && (
                    <div className="text-wait-strong">
                      {balance && balance.invoices.length > 1 && (
                        <span className="block">{t("Oldest invoice")}</span>
                      )}
                      {tn(late, "1 day overdue", "{n} days overdue")}
                    </div>
                  )}
                  {o.state && <StateLabel state={o.state} words={leads ? LEAD_STATES : WORDS} />}
                  {leads && <div className="text-fg2 @min-[51rem]:hidden">{detail}</div>}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
