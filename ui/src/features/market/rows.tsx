import { ArrowRight, ChevronRight } from "lucide-react";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Status, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { usePlace } from "@/shell/router";
import { ours } from "./catalog-hi";
import { Mark } from "./examples";
import { packageRef } from "./index";
import { Launch } from "./launch";
import { type Listing, healthTone, healthWord, madeBy } from "./words";

export function Rows({ title, items, showAll }: { title: string; items: Listing[]; showAll?: () => void }) {
  const active = usePlace().query.get("panel");
  const available = items.every((x) => !x.installed);
  return (
    <section className="mb-7" aria-label={title}>
      <header className="mb-1 flex min-h-8 items-center gap-2">
        <h2 className="text-base font-semibold">{title}</h2>

        {showAll && (
          <Button className="ml-auto" size="sm" kind="ghost" onClick={showAll}>
            {t("View all")} <span className="nums">{items.length}</span>
            <ArrowRight size={14} aria-hidden />
          </Button>
        )}
      </header>
      <div
        className={cx(
          "grid gap-x-6",
          available && "grid-cols-[repeat(auto-fit,minmax(min(100%,22rem),1fr))]",
        )}
      >
        {(showAll ? items.slice(0, 6) : items).map((x) => {
          const own = x.identity.kind === "built_in";
          const name = ours(own, x.title);
          const ref = packageRef(x);
          const health = x.installed?.health;
          const note = health && health.state !== "working" ? said(health.words) : ours(own, x.summary);
          return (
            <div
              key={ref}
              className={cx(
                "flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 border-t border-line py-2.5 narrow:pb-3",
                active === "package:" + ref && "bg-wash",
              )}
            >
              <button
                type="button"
                className="group flex min-w-0 flex-1 basis-44 items-center gap-3 rounded-lg p-1 text-left hover:bg-hover"
                aria-label={name}
                aria-current={active === "package:" + ref || undefined}
                onClick={() => openPanel("package", ref)}
              >
                <span className="shrink-0">
                  <Mark x={x} />
                </span>
                <span className="flex min-w-0 flex-1 flex-col gap-0.5 [overflow-wrap:anywhere]">
                  <span className="font-medium">{name}</span>
                  <span className="line-clamp-2 text-sm text-fg2">{note}</span>
                  {!own && (
                    <span className="text-sm text-mute">
                      {x.source.title} · {madeBy(x)}
                    </span>
                  )}
                  {x.fits && !health && <span className="text-sm text-fg2">{said(x.fits)}</span>}
                  {x.update && (
                    <Status tone="needs">{t("Update to {version}", { version: x.update })}</Status>
                  )}
                </span>
                <ChevronRight className="shrink-0 text-mute group-hover:text-fg" aria-hidden size={16} />
              </button>
              {health && (
                <div className="flex flex-wrap items-center gap-3 narrow:ml-12">
                  <Status tone={healthTone(health)}>{healthWord(health)}</Status>
                  <Launch x={x} />
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
