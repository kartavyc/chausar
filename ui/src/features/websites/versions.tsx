/**
 * Every build of the site, what was handed over and when, and going back to an earlier version.
 * Going back builds it again as the newest version; nothing is deleted.
 */
import type { SiteView } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, List, Load, Row, Section, Tag, bytes, confirm, toast, when } from "@/kit";
import { useCan } from "@/shell/role";
import { Publication } from "./publication";
import { DownloadZip } from "./zip";
import { type HandoverRow, TOPICS, whoWrote } from "./types";

export function Versions({
  v,
  shown,
  onShow,
  onChecks,
}: {
  v: SiteView;
  shown: number | null;
  onShow: (n: number) => void;
  onChecks: () => void;
}) {
  const can = useCan();
  const publish = useHas("sites.publication");
  const versions = useOp("sites.versions", { site_id: v.site.id }, { topics: TOPICS });
  const handovers = useOp("sites.handovers", { site_id: v.site.id }, { topics: TOPICS });
  const restore = useAction("sites.restore", {
    quiet: true,
    onSuccess: (x, input) =>
      toast({
        about_key: `site:${v.site.id}`,
        title: t("Version {n} is back, built as version {m}.", { n: input.n ?? "", m: x.n }),
      }),
  });
  const hand = useAction("sites.handover", {
    quiet: true,
    onSuccess: (h) =>
      toast({
        about_key: `site:${v.site.id}`,
        title: t("Version {n} handed over to {folder}", { n: h.n, folder: h.folder ?? "" }),
      }),
  });
  return (
    <>
      {publish && v.site.state !== "archived" && (
        <Publication
          key={v.site.id}
          siteId={v.site.id}
          selected={shown === null ? v.latest : versions.data?.find((x) => x.n === shown)}
          onShow={onShow}
          onChecks={onChecks}
        />
      )}
      <Section title={t("Handed over")}>
        <Load
          query={handovers}
          isEmpty={(x) => x.length === 0}
          empty={<p className="text-fg2">{t("Not handed over yet.")}</p>}
        >
          {(x) => (
            <List>
              {(x as HandoverRow[]).map((h) => (
                <Row
                  key={h.id}
                  title={t("Version {n}", { n: h.n })}
                  sub={h.folder ?? t("Kept in Chausar")}
                  meta={`${when(h.created_at)} · ${bytes(h.zip_size)}`}
                  stack
                  showActions
                  actions={
                    h.zip_kept &&
                    can("sites.download") && <DownloadZip siteId={v.site.id} handoverId={h.id} />
                  }
                >
                  {h.changes.lines.length > 0 && (
                    <ul className="mb-2 ml-1 list-disc pl-5 text-sm text-fg2">
                      {h.changes.lines.map((l) => (
                        <li key={l}>{said(l)}</li>
                      ))}
                    </ul>
                  )}
                </Row>
              ))}
            </List>
          )}
        </Load>
      </Section>
      <Section title={t("Versions")}>
        <Load
          query={versions}
          isEmpty={(x) => x.length === 0}
          empty={<p className="text-fg2">{t("Nothing built yet.")}</p>}
        >
          {(x) => (
            <List>
              {x.map((s) => (
                <Row
                  key={s.id}
                  selected={shown === s.n}
                  title={
                    <span className="flex flex-wrap items-center gap-2">
                      {t("Version {n}", { n: s.n })}
                      {s.links_only && <Tag>{t("Contact links")}</Tag>}
                      {s.handed_over_at && <Tag>{t("Handed over")}</Tag>}
                    </span>
                  }
                  sub={[whoWrote(s.by), s.note].filter(Boolean).join(" · ")}
                  meta={
                    <span className="flex items-center gap-3">
                      <span className={s.blocking ? "text-fail" : "text-mute"}>
                        {s.blocking ? t("{n} problems", { n: s.blocking }) : t("Passed")}
                      </span>
                      <span className="text-mute">{when(s.created_at)}</span>
                    </span>
                  }
                  stack
                  showActions
                  actions={
                    <>
                      <Button size="sm" kind="ghost" onClick={() => onShow(s.n)}>
                        {t("Show")}
                      </Button>
                      {can("sites.handover") && s.blocking === 0 && (
                        <Button
                          size="sm"
                          kind="ghost"
                          busy={hand.isPending}
                          onClick={() => hand.mutate({ site_id: v.site.id, n: s.n })}
                        >
                          {t("Hand over")}
                        </Button>
                      )}
                      {can("sites.restore") && s.n !== v.latest?.n && (
                        <Button
                          size="sm"
                          kind="ghost"
                          busy={restore.isPending}
                          onClick={async () => {
                            const yes = await confirm({
                              title: t("Go back to version {n}?", { n: s.n }),
                              about: t(
                                "Its details and approved words come back and are built as a new version. Words added since are set aside, not deleted.",
                              ),
                              action: t("Go back"),
                            });
                            if (yes) restore.mutate({ site_id: v.site.id, n: s.n });
                          }}
                        >
                          {t("Go back to this")}
                        </Button>
                      )}
                    </>
                  }
                />
              ))}
            </List>
          )}
        </Load>
      </Section>
    </>
  );
}
