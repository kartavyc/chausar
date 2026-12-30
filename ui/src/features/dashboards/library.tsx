import { useRef, useState } from "react";
import { ArrowUpRight, Check, ChevronsUpDown, LockKeyhole } from "lucide-react";
import type { Dashboard } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, SearchField, Time, cx, full, useNow } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { Link } from "@/shell/router";
import { DashboardMark } from "./mark";
import { reportOf } from "./report-data";
import { useOwner } from "@/shell/role";

function normalize(value: string) {
  return value.normalize("NFKC").toLowerCase();
}

// Only read the layout. Opening this list must never run all of the dashboards' queries.
export function Library({
  boards,
  current,
  close,
}: {
  boards: Dashboard[];
  current?: string;
  close?: () => void;
}) {
  const [query, setQuery] = useState("");
  const [reportsOnly, showReports] = useState(false);
  const [expanded, expand] = useState(false);
  const owner = useOwner();
  const narrow = useNarrow();
  const now = useNow();
  const terms = normalize(query.trim()).split(/\s+/);
  const reports = boards.flatMap((d) =>
    d.pages.flatMap((page) => (page.id && reportOf(page) ? [{ d, page, id: page.id }] : [])),
  );
  const only = reports.length > 0 && reportsOnly;
  const found =
    only || query.trim()
      ? reports.filter(({ d, page }) => {
          const labels = normalize([d.title, t(d.title), page.title].join(" "));
          return terms.every((word) => labels.includes(word));
        })
      : [];
  const matches = only
    ? []
    : boards.filter((d) => {
        const words = normalize(d.title + " " + t(d.title));
        return terms.every((word) => words.includes(word));
      });
  const shown = current || expanded || query.trim() ? matches : matches.slice(0, 6);
  return (
    <section className={cx("@container", !current && "mb-6")} aria-label={t("Saved dashboards")}>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        {!current && (
          <h2 className="text-lg font-semibold">
            {t("Saved dashboards")}{" "}
            <span className="ml-1 text-sm font-medium text-mute">{boards.length}</span>
          </h2>
        )}
        {!!reports.length && (
          <Button size="sm" aria-pressed={only} onClick={() => showReports(!only)}>
            {t("Reports only · {n}", { n: reports.length })}
          </Button>
        )}
        <SearchField
          autoFocus={!!current && !narrow}
          placeholder={reports.length ? t("Search dashboards and reports") : t("Search dashboard titles")}
          value={query}
          onChange={setQuery}
          className={current ? "w-full" : "w-full @md:w-64"}
        />
      </div>
      {!!found.length && (
        <div className="mb-3 grid gap-2 @xl:grid-cols-2">
          {found.map(({ d, id, page }) => (
            <Link
              key={JSON.stringify([d.id, id])}
              to={"/dashboards/" + encodeURIComponent(d.id) + "?page=" + encodeURIComponent(id)}
              onClick={() => close?.()}
              className="min-w-0 rounded-lg border border-line bg-surface px-3 py-2 wrap-anywhere hover:border-accent hover:bg-hover"
            >
              <span className="block font-medium">{page.title}</span>
              <span className="text-sm text-mute">
                {t("Dashboard · {name}", { name: t(d.title) })} · {t("Version {n}", { n: d.version })}
              </span>
            </Link>
          ))}
        </div>
      )}
      {!matches.length && !found.length && (
        <p className="py-4 text-fg2" role="status">
          {reports.length ? t("No matching titles") : t("No dashboards match this title.")}
        </p>
      )}
      <div className={cx("grid gap-3", !current && "@xl:grid-cols-2 @4xl:grid-cols-3")}>
        {shown.map((d) => {
          const cards = d.pages.flatMap((p) => p.widgets ?? []);
          const names = cards
            .slice(0, 2)
            .map((w) => t(w.title))
            .join(" · ");
          const shared = d.published && (!d.protected_until || d.protected_until > now);
          const active = d.id === current;
          return (
            <Link
              key={d.id}
              to={`/dashboards/${encodeURIComponent(d.id)}`}
              aria-current={active ? "page" : undefined}
              className={cx(
                "group flex min-w-0 flex-col gap-2 rounded-xl border border-line text-left transition-colors hover:border-accent hover:bg-hover",
                current ? "p-3" : "p-4",
                active ? "bg-accent-soft" : "bg-surface",
              )}
              onClick={
                active
                  ? (e) => {
                      e.preventDefault();
                      close?.();
                    }
                  : undefined
              }
            >
              <div className="flex items-center gap-2">
                <DashboardMark first={cards[0]} />
                <span className="min-w-0 flex-1 break-words text-base font-semibold">{t(d.title)}</span>
                {active ? (
                  <Check size={16} aria-hidden />
                ) : (
                  <ArrowUpRight
                    size={16}
                    className="shrink-0 text-mute group-hover:text-accent-text"
                    aria-hidden
                  />
                )}
              </div>
              {names && <p className="line-clamp-2 break-words text-sm text-fg2">{names}</p>}
              {(shared || d.held_by === "owner") && (
                <div className="flex flex-wrap gap-x-3 gap-y-1 text-sm text-fg2">
                  {shared && (
                    <span>
                      {d.protected_until
                        ? t("Passcode required until {date}", { date: full(d.protected_until) })
                        : t("Shared by link")}
                    </span>
                  )}
                  {d.held_by === "owner" && (
                    <span className="flex items-center gap-1">
                      <LockKeyhole size={13} aria-hidden />
                      {owner ? t("Only you change it") : t("Only the owner can change it")}
                    </span>
                  )}
                </div>
              )}
              <div className="mt-auto flex flex-wrap items-center justify-between gap-1 border-t border-line pt-2 text-sm text-mute">
                <span>
                  {[
                    cards.length === 1 ? t("1 card") : t("{n} cards", { n: cards.length }),
                    d.pages.length > 1 ? t("{n} pages", { n: d.pages.length }) : null,
                    d.schedule === "daily"
                      ? t("Daily snapshots")
                      : d.schedule === "weekly"
                        ? t("Weekly snapshots")
                        : null,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
                <Time at={d.updated_at} />
              </div>
            </Link>
          );
        })}
      </div>
      {shown.length < matches.length && (
        <Button className="mt-3" onClick={() => expand(true)}>
          {t("Show all {n} dashboards", { n: matches.length })}
        </Button>
      )}
    </section>
  );
}

export function SwitchDashboard({ current, boards }: { current: string; boards: Dashboard[] }) {
  const [open, show] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <>
      <Button ref={trigger} size="sm" icon={ChevronsUpDown} onClick={() => show(true)}>
        {t("Switch dashboard")}
      </Button>
      {open && (
        <Dialog open returnTo={trigger} onOpenChange={show} title={t("Switch dashboard")}>
          <Library boards={boards} current={current} close={() => show(false)} />
        </Dialog>
      )}
    </>
  );
}
