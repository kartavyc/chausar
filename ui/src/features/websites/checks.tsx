/**
 * What the checks found in the newest version: first what stops a handover, then what is worth a
 * look. Code decided each one; the fix says what to do.
 */
import type { SiteFinding, SiteView } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Facts, List, Load, Section, StateIcon, bytes } from "@/kit";
import { TOPICS, changedSinceBuild } from "./types";

export function Checks({ v }: { v: SiteView }) {
  if (!v.latest) return <p className="text-fg2">{t("Nothing built yet. Build the site to check it.")}</p>;
  return <Found v={v} n={v.latest.n} />;
}

function Found({ v, n }: { v: SiteView; n: number }) {
  const q = useOp("sites.version", { site_id: v.site.id, n }, { topics: TOPICS });
  return (
    <Load query={q}>
      {(x) => {
        const stop = x.findings.filter((f) => f.level === "blocking");
        const look = x.findings.filter((f) => f.level !== "blocking");
        const heaviest = Math.max(0, ...x.pages.map((p) => p.weight_first));
        return (
          <>
            <p className="mb-2 font-medium">
              {stop.length
                ? t("Version {n}: {b} problems stop a handover.", { n, b: stop.length })
                : t("Version {n} passed every check that stops a handover.", { n })}
            </p>
            {changedSinceBuild(v) && (
              <p className="mb-4 text-fg2">
                {t("Something changed after this version was built. Build again to check it.")}
              </p>
            )}
            <Facts
              className="mb-8 mt-3"
              rows={[
                [t("Pages"), String(x.pages.length)],
                [t("Files"), String(x.files.length)],
                [t("Heaviest page on a phone, before scrolling"), bytes(heaviest)],
                [t("Scripts the pages need"), String(x.pages.reduce((s, p) => s + p.scripts, 0))],
              ]}
            />
            {stop.length > 0 && (
              <Section title={t("Stop a handover")} aside={String(stop.length)}>
                <Findings list={stop} />
              </Section>
            )}
            {look.length > 0 && (
              <Section title={t("Worth a look")} aside={String(look.length)}>
                <Findings list={look} />
              </Section>
            )}
          </>
        );
      }}
    </Load>
  );
}

function Findings({ list }: { list: SiteFinding[] }) {
  return (
    <List>
      {list.map((f, i) => (
        <li
          key={`${f.code}-${f.page ?? ""}-${i}`}
          className="flex gap-3 border-b border-line py-3 last:border-b-0"
        >
          <StateIcon tone={f.level === "blocking" ? "trouble" : "needs"} size={16} className="mt-0.5" />
          <div className="min-w-0 flex-1">
            <p>{said(f.problem)}</p>
            {f.fix && <p className="mt-0.5 text-sm text-fg2">{said(f.fix)}</p>}
            {f.page && <p className="mt-0.5 text-xs text-mute">{f.page}</p>}
          </div>
        </li>
      ))}
    </List>
  );
}
