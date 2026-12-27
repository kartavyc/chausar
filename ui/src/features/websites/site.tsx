/**
 * One website: the site as a visitor sees it beside its record, words and pictures, what the checks
 * found, its versions, handing it over and publishing a checked version.
 */
import { Link2 } from "lucide-react";
import { useRef, useState } from "react";
import type { Handed, SiteView } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Load, Page, Segmented, StateLabel, bytes, toast } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useQueryValue } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Checks } from "./checks";
import { Details } from "./details";
import { Pictures } from "./pictures";
import { Preview } from "./preview";
import { type Built, TOPICS, changedSinceBuild, stageWords } from "./types";
import { DownloadZip } from "./zip";
import { Versions } from "./versions";
import { Words } from "./words";

type Tab = "words" | "pictures" | "details" | "checks" | "versions";
const TABS: Tab[] = ["words", "pictures", "details", "checks", "versions"];

export default function SiteScreen({ params }: ScreenProps) {
  const id = params.id!;
  const q = useOp("sites.get", { site_id: id }, { topics: TOPICS });
  return (
    <Page
      title={q.data?.site.title ?? t("Websites")}
      lead={q.data && <StateLabel state={q.data.site.state} words={stageWords} />}
      width="full"
      flush
      up={{ to: "/websites", label: t("Websites") }}
      actions={q.data && <Actions v={q.data} />}
    >
      <Load query={q}>{(v) => <Body v={v} />}</Load>
    </Page>
  );
}

function Actions({ v }: { v: SiteView }) {
  const can = useCan();
  const [tab, setTab] = useQueryValue("view");
  const publication = useHas("sites.publication");
  const [handed, setHanded] = useState<Handed | null>(null);
  const build = useAction("sites.build", {
    quiet: true,
    onSuccess: (out) => {
      const b = out as Built;
      toast({
        about_key: `site:${v.site.id}`,
        title: b.version.blocking
          ? t("Version {n} built. {b} problems stop a handover.", { n: b.version.n, b: b.version.blocking })
          : t("Version {n} built and passed the checks.", { n: b.version.n }),
      });
      setTab(b.version.blocking ? "checks" : null);
    },
  });
  const hand = useAction("sites.handover", { quiet: true, onSuccess: setHanded });
  const fresh = changedSinceBuild(v);
  const latest = v.latest;
  return (
    <>
      {publication && v.site.state !== "archived" && tab !== "versions" && (
        <Button className="narrow:hidden" icon={Link2} kind="ghost" onClick={() => setTab("versions")}>
          {t("Website link")}
        </Button>
      )}
      {can("sites.build") && (
        <Button
          kind={fresh ? "primary" : "plain"}
          busy={build.isPending}
          onClick={() => build.mutate({ site_id: v.site.id })}
        >
          {t("Build")}
        </Button>
      )}
      {can("sites.handover") && latest && (
        <Button
          kind={fresh ? "plain" : "primary"}
          busy={hand.isPending}
          why={
            latest.blocking > 0 &&
            t("Version {n} has problems that stop a handover. See Checks.", { n: latest.n })
          }
          onClick={() => hand.mutate({ site_id: v.site.id, n: latest.n })}
        >
          {t("Hand over")}
        </Button>
      )}
      {handed && <HandedOver h={handed} siteId={v.site.id} onClose={() => setHanded(null)} />}
    </>
  );
}

/** What was made, where it is, and what changed since the last handover. */
function HandedOver({ h, siteId, onClose }: { h: Handed; siteId: string; onClose: () => void }) {
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Version {n} handed over", { n: h.n })}
      about={t("Nothing was uploaded. Give the folder or the zip to whoever puts the site online.")}
      actions={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          <DownloadZip siteId={siteId} handoverId={h.handover_id} kind="primary" />
        </>
      }
    >
      <dl className="grid grid-cols-[auto_1fr] gap-x-5 gap-y-2">
        {h.folder && (
          <>
            <dt className="text-mute">{t("Folder in Files")}</dt>
            <dd className="wrap-anywhere">{h.folder}</dd>
          </>
        )}
        <dt className="text-mute">{t("Zip")}</dt>
        <dd className="wrap-anywhere">
          {h.zip_name}, {bytes(h.zip_size)}
        </dd>
      </dl>
      <h3 className="mt-5 mb-1 font-medium">
        {h.changes.since
          ? t("Changed since version {n}", { n: h.changes.since })
          : t("The first handover of this site")}
      </h3>
      <ul className="list-disc pl-5 text-fg2">
        {h.changes.lines.map((l) => (
          <li key={l}>{said(l)}</li>
        ))}
      </ul>
      {h.warnings.length > 0 && (
        <>
          <h3 className="mt-5 mb-1 font-medium">{t("Worth telling the client")}</h3>
          <ul className="list-disc pl-5 text-fg2">
            {h.warnings.map((w) => (
              <li key={w}>{said(w)}</li>
            ))}
          </ul>
        </>
      )}
    </Dialog>
  );
}

function Body({ v }: { v: SiteView }) {
  const [view, setView] = useQueryValue("view");
  const tab: Tab = TABS.includes(view as Tab) ? (view as Tab) : "words";
  const [n, setN] = useState<number | null>(null);
  const contents = useRef<HTMLDivElement>(null);
  const show = (number: number) => {
    setN(number);
    contents.current?.scrollIntoView({ block: "start" });
    contents.current?.scrollTo({ top: 0 });
  };
  const names: Record<Tab, string> = {
    words: t("Words"),
    pictures: t("Pictures"),
    details: t("Details"),
    checks: t("Checks"),
    versions: t("Versions"),
  };
  return (
    <div className="grid h-full min-h-0 grid-cols-[minmax(0,7fr)_minmax(24rem,5fr)] narrow:flex narrow:flex-col narrow:overflow-y-auto">
      <Preview key={v.site.id + ":" + (n ?? v.latest?.n ?? "")} v={v} n={n} onLatest={() => setN(null)} />
      <section
        aria-label={t("The site's record")}
        className="flex min-h-0 flex-col border-l border-line narrow:shrink-0 narrow:border-l-0 narrow:border-t"
      >
        <div className="border-b border-line px-5 py-2 narrow:px-4">
          <Segmented
            label={t("Show")}
            value={tab}
            onChange={(x) => setView(x === "words" ? null : x)}
            options={TABS.map((x) => ({ value: x, label: names[x] }))}
          />
        </div>
        <div
          ref={contents}
          className="min-h-0 flex-1 overflow-y-auto px-5 pb-16 pt-4 narrow:overflow-visible narrow:px-4"
        >
          {tab === "words" && <Words v={v} />}
          {tab === "pictures" && <Pictures v={v} />}
          {tab === "details" && <Details v={v} />}
          {tab === "checks" && <Checks v={v} />}
          {tab === "versions" && (
            <Versions v={v} shown={n} onShow={show} onChecks={() => setView("checks")} />
          )}
        </div>
      </section>
    </div>
  );
}
