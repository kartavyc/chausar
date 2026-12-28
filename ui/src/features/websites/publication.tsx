/** The selected version can be different from the latest build and the one visitors see.
 * Hold the exact review until the owner acts. Do not put addresses in the query cache. */
import { Check, Copy, Globe, Laptop, Link2, Unlink } from "lucide-react";
import { useState } from "react";
import type { SiteEdition, SitePublication, SitePublishReview, VersionSummary } from "@/contracts";
import { asError, type EngineError, useAction, useCall, useCurrentServer, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Input, Load, Section, bytes, confirm, toast, when } from "@/kit";
import { useOwner } from "@/shell/role";
import { TOPICS, hostingOf } from "./types";

function audience(local: boolean) {
  return local
    ? t(
        "This address works only on this computer while Chausar runs. No sign-in is needed. To share elsewhere, hand over a zip or publish on a Chausar others can reach.",
      )
    : t("Anyone who can reach this Chausar and has the link can see the website without signing in.");
}

function Address({ siteId, revision, live }: { siteId: string; revision: string; live: SiteEdition }) {
  const server = useCurrentServer();
  const call = useCall();
  const [copy, setCopy] = useState<"ready" | "busy" | "done">("ready");
  const [manual, setManual] = useState("");
  const [error, setError] = useState<EngineError | null>(null);
  const offline = useAction("sites.unpublish", {
    quiet: true,
    onSuccess: () => toast(t("Website taken offline.")),
  });
  const id = { site_id: siteId, revision };
  async function copyLink() {
    setCopy("busy");
    setError(null);
    setManual("");
    try {
      const { path } = await call("sites.publication_link", id);
      const value = server.url + path;
      try {
        await navigator.clipboard.writeText(value);
        setCopy("done");
      } catch {
        setManual(value);
        setCopy("ready");
      }
    } catch (e) {
      setError(asError(e));
      setCopy("ready");
    }
  }
  return (
    <>
      <div className="flex flex-wrap gap-2">
        {live.available && (
          <Button size="sm" icon={copy === "done" ? Check : Copy} busy={copy === "busy"} onClick={copyLink}>
            {copy === "done" ? t("Link copied") : t("Copy link")}
          </Button>
        )}
        <Button
          size="sm"
          kind="ghost"
          icon={Unlink}
          busy={offline.isPending}
          onClick={async () => {
            const yes = await confirm({
              title: t("Take version {n} offline?", { n: live.n }),
              about: t("The link will stop working. Your files and versions stay here."),
              action: t("Take offline"),
            });
            if (yes) offline.mutate(id);
          }}
        >
          {t("Take offline")}
        </Button>
      </div>
      {live.available && manual && (
        <label className="block text-sm text-fg2">
          {t("Select the address and copy it.")}
          <Input
            readOnly
            className="mt-1 min-w-0 font-mono"
            value={manual}
            onFocus={(e) => e.currentTarget.select()}
          />
        </label>
      )}
      {error && <ErrorNote error={error} />}
      {offline.error && <ErrorNote error={offline.error} />}
    </>
  );
}

/** What is published from this Chausar and the space left. Measured numbers, not an allowance. */
function Capacity({ publication }: { publication?: SitePublication }) {
  const hosting = publication && hostingOf(publication);
  if (!hosting) return null;
  return (
    <div className="flex flex-col gap-1 border-t border-line pt-3 text-sm text-fg2">
      <p>
        {t("Published websites on this Chausar: {n} ({size})", {
          n: hosting.sites,
          size: bytes(hosting.bytes),
        })}
      </p>
      {hosting.disk_free != null && <p>{t("Free disk space: {size}", { size: bytes(hosting.disk_free) })}</p>}
      {!hosting.room && (
        <p role="status" className="text-fg">
          {t(
            "Free some disk space before building or publishing another website. You can still take a link offline.",
          )}
        </p>
      )}
    </div>
  );
}

function Review({
  review,
  local,
  onClose,
}: {
  review: SitePublishReview;
  local: boolean;
  onClose: () => void;
}) {
  const publish = useAction("sites.publish", {
    quiet: true,
    onSuccess: onClose,
  });
  const version = useOp("sites.version", { site_id: review.input.site_id, n: review.n }, { topics: TOPICS });
  const replacing = review.replaces != null;
  const versionMatches =
    version.data?.id === review.input.version_id && version.data.content === review.input.content;
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !publish.isPending) onClose();
      }}
      title={t("Publish version {n}?", { n: review.n })}
      about={audience(local)}
      actions={
        <>
          <Button disabled={publish.isPending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            icon={Link2}
            busy={publish.isPending}
            disabled={!versionMatches || !!publish.error}
            onClick={() => publish.mutate(review.input)}
          >
            {replacing ? t("Replace link") : t("Publish website")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="rounded-lg border border-line p-4">
          <p className="font-medium wrap-anywhere">{review.business}</p>
          <p className="text-sm text-fg2">
            {t("{n} pages with contact links and no enquiry form.", { n: review.pages })}
          </p>
        </div>
        <p>
          {replacing
            ? t("The link to version {n} will stop working immediately.", { n: review.replaces! })
            : t("The link stays on until you replace it or take it offline. Later edits stay private.")}
        </p>
        <Load query={version}>
          {(v) =>
            !versionMatches ? (
              <p role="alert">{t("This version changed. Close and review it again.")}</p>
            ) : review.warnings > 0 ? (
              <details>
                <summary className="cursor-pointer font-medium">
                  {t("Things to check ({n})", { n: review.warnings })}
                </summary>
                <ul className="mt-2 list-disc pl-5 text-sm text-fg2">
                  {v.findings.map((f, i) => (
                    <li key={i}>{said(f.problem)}</li>
                  ))}
                </ul>
              </details>
            ) : null
          }
        </Load>
        {publish.error && <ErrorNote error={publish.error} />}
      </div>
    </Dialog>
  );
}

export function Publication({
  siteId,
  selected,
  onShow,
  onChecks,
}: {
  siteId: string;
  selected?: VersionSummary | null;
  onShow: (n: number) => void;
  onChecks: () => void;
}) {
  const server = useCurrentServer();
  const owner = useOwner();
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname);
  const Device = local ? Laptop : Globe;
  const q = useOp("sites.publication", { site_id: siteId }, { topics: TOPICS });
  const [review, setReview] = useState<SitePublishReview | null>(null);
  const look = useAction("sites.publish_preview", { quiet: true, onSuccess: setReview });
  const build = useAction("sites.build", {
    quiet: true,
    onSuccess: (out) => {
      const { version } = out;
      onShow(version.n);
      if (version.blocking) onChecks();
    },
  });
  return (
    <Section title={t("Website link")}>
      <Load query={q}>
        {({ live, revision }) => (
          <div className="flex flex-col gap-3 rounded-xl border border-line p-4">
            <div className="flex items-center gap-2">
              <Device size={18} className="shrink-0 text-fg2" aria-hidden />
              <p className="font-medium" role="status">
                {live
                  ? live.available
                    ? t("Version {n} published", { n: live.n })
                    : t("Version {n} unavailable", { n: live.n })
                  : t("No published version")}
              </p>
              {live && <span className="ml-auto text-sm text-fg2">{when(live.published_at)}</span>}
            </div>
            <p className="text-sm text-fg2">
              {live && !live.available
                ? t(
                    "Check the pictures and their permissions. Take the link offline to keep it off even after a fix.",
                  )
                : audience(local)}
            </p>
            {live && owner && <Address key={revision} siteId={siteId} revision={revision} live={live} />}
            {owner && (
              <>
                <div className="flex flex-col gap-2 border-t border-line pt-3">
                  {selected?.links_only && !selected.blocking && (
                    <Button
                      kind={live?.version_id === selected.id ? "plain" : "primary"}
                      size="sm"
                      icon={Link2}
                      busy={look.isPending}
                      onClick={() => look.mutate({ site_id: siteId, version_id: selected.id })}
                    >
                      {live?.version_id === selected.id
                        ? t("Review a new link")
                        : t("Review version {n}", { n: selected.n })}
                    </Button>
                  )}
                  {selected?.links_only && selected.blocking > 0 && (
                    <p className="text-sm text-fg2">{t("Fix the checks before publishing this version.")}</p>
                  )}
                  <p className="text-sm text-fg2">
                    {t(
                      "Build from your current draft with contact links instead of a form. Your draft stays as it is.",
                    )}
                  </p>
                  <Button
                    size="sm"
                    className="self-start"
                    busy={build.isPending}
                    onClick={() => {
                      look.reset();
                      build.mutate({ site_id: siteId, links_only: true });
                    }}
                  >
                    {t("Build for link")}
                  </Button>
                </div>
                <Capacity publication={q.data} />
                {look.error && <ErrorNote error={look.error} />}
                {build.error && <ErrorNote error={build.error} />}
                {review && <Review review={review} local={local} onClose={() => setReview(null)} />}
              </>
            )}
          </div>
        )}
      </Load>
    </Section>
  );
}
