import { t } from "@/i18n";
import { Button } from "@/kit";
import type { compare } from "./compare";
import { deliveries, names, parts, tags, type Observation } from "./observations";

export function Review({
  comparison,
  rows,
  edit,
  remove,
}: {
  comparison: ReturnType<typeof compare>;
  rows: Observation[];
  edit: (o: Observation) => void;
  remove: (o: Observation) => void;
}) {
  const { eligible, middle, pairs, differences, signal } = comparison;
  const n = pairs.length;
  const ranked = new Map<Observation, string>();
  pairs.forEach(({ stronger, typical }, i) => {
    ranked.set(stronger, t("Stronger · pair {n}", { n: i + 1 }));
    ranked.set(typical, t("Typical · pair {n}", { n: i + 1 }));
  });
  return (
    <div className="space-y-4 wrap-anywhere">
      <section className="space-y-1">
        <h3 className="font-medium">
          {t("{strong} stronger · {typical} typical", { strong: n, typical: n })}
        </h3>
        <p className="nums text-fg2">
          {t("{eligible} eligible · {unmatched} unmatched · {excluded} excluded", {
            eligible,
            unmatched: eligible - n * 2,
            excluded: rows.length - eligible,
          })}
          {middle !== null && " · " + t("Median {count}", { count: middle })}
        </p>
        {n < 10 && (
          <p>
            {eligible < 4
              ? t("Add at least four ordinary posts in this group to start comparing.")
              : !n
                ? t("No clear pairs. Check for tied counts or posting dates more than 30 days apart.")
                : t("Small sample. Aim for ten pairs. Try a full run of 40 or more comparable posts.")}
          </p>
        )}
        <details className="text-fg2">
          <summary className="cursor-pointer">{t("How posts are matched")}</summary>
          <p>
            {t(
              "Only ordinary organic posts in this group count. We pair up to ten top-quarter posts above the median with unused posts from the middle half within 30 days. We start with the highest count, then look for the closest count to the median, nearest date and post ID.",
            )}
          </p>
        </details>
      </section>
      {!!n && (
        <section className="space-y-2 border-t border-line pt-3">
          <h3 className="font-medium">{t("What repeats")}</h3>
          <p>
            {signal
              ? t(
                  "{part} · {tag} appears in {high} of {total} stronger posts and {base} of {total} typical posts.",
                  {
                    part: t(names[signal.part]),
                    tag: t(tags[signal.part][signal.tag]!),
                    total: signal.known,
                    high: signal.stronger,
                    base: signal.typical,
                  },
                )
              : t("No label repeats more often in stronger posts yet.")}
          </p>
          {signal && signal.known < n && (
            <p className="text-fg2">
              {t("{n} pairs left out because a label was missing.", { n: n - signal.known })}
            </p>
          )}
          {!differences.length && (
            <p>{t("Edit the paired posts below to label the parts you could check.")}</p>
          )}
          {signal?.exception && (
            <p>{t("Stronger post {id} had a different label.", { id: signal.exception })}</p>
          )}
          <p className="text-fg2">
            {t("These counts cannot explain why a post did better. Views alone tell us nothing about sales.")}
          </p>
          <details>
            <summary className="cursor-pointer font-medium">{t("Compare all six parts")}</summary>
            <p className="my-2 text-fg2">
              {t("Each row shows stronger then typical. A pair counts only when both labels are known.")}
            </p>
            {parts.map((part) => {
              const labels = differences.filter((d) => d.part === part);
              return (
                <div key={part} className="border-t border-line py-2">
                  <h4 className="font-medium">
                    {t(names[part])} · {t("{n} unchecked pairs", { n: n - (labels[0]?.known ?? 0) })}
                  </h4>
                  {labels.map((d) => (
                    <div key={d.tag} className="flex justify-between gap-2">
                      <span>{t(tags[part][d.tag]!)}</span>
                      <span className="nums">
                        {d.stronger}/{d.known} · {d.typical}/{d.known}
                      </span>
                    </div>
                  ))}
                </div>
              );
            })}
          </details>
        </section>
      )}
      <details className="border-t border-line pt-3">
        <summary className="cursor-pointer font-medium">
          {t("Review posts and exclusions ({n})", { n: rows.length })}
        </summary>
        {[...ranked.keys(), ...rows.filter((o) => !ranked.has(o))].map((o) => (
          <div key={o.post} className="border-b border-line py-2">
            <div className="flex flex-wrap items-center gap-2">
              <span className="mr-auto font-medium">
                {o.post} · {o.date} · {o.count}
              </span>
              <Button size="sm" aria-label={t("Edit post {id}", { id: o.post })} onClick={() => edit(o)}>
                {t("Edit")}
              </Button>
              <Button
                size="sm"
                kind="ghost"
                aria-label={t("Remove post {id}", { id: o.post })}
                onClick={() => remove(o)}
              >
                {t("Remove")}
              </Button>
            </div>
            <p>{ranked.get(o) ?? (o.delivery === "organic" ? t("Unmatched") : t(deliveries[o.delivery]!))}</p>
            <p className="text-fg2">
              {parts.map((k) => t(names[k]) + " · " + t(tags[k][o[k]]!)).join(" / ")}
            </p>
          </div>
        ))}
      </details>
    </div>
  );
}
