import { useMemo, useRef, useState } from "react";
import { Download, FileText, SearchCheck } from "lucide-react";
import { language, t, tn } from "@/i18n";
import { Button, Checkbox, Field, Input, Page, Waiting, count, cx } from "@/kit";
import { csv } from "@/kit/view/cells";
import { go } from "@/shell/router";
import { useDraftId } from "./draft";
import { opportunities, type SearchPage } from "./link-analysis";
import { ImportFiles, type Report } from "./link-files";

export default function LinkReview() {
  const key = useDraftId("link-review");
  return (
    <Page
      title={t("SEO link review")}
      up={{ to: "/content", label: t("Content") }}
      width="wide"
      actions={
        <Button size="sm" kind="ghost" icon={SearchCheck} onClick={() => go("/content/visibility")}>
          {t("AI answer visibility")}
        </Button>
      }
    >
      {key ? <WorkspaceReview key={key} /> : <Waiting />}
    </Page>
  );
}

type Edit = { included: boolean; anchor: string; next: string };
type Pick = ReturnType<typeof opportunities>[number];
type Change = Pick & Edit;

function WorkspaceReview() {
  const [report, show] = useState<Report>();
  const [importing, change] = useState(true);
  const [generation, increment] = useState(0);
  return (
    <>
      {importing && (
        <ImportFiles
          back={report ? () => change(false) : undefined}
          onReady={(report) => {
            show(report);
            increment((n) => n + 1);
            change(false);
          }}
        />
      )}
      {report && (
        <div hidden={importing}>
          <Plan key={generation} report={report} open={() => change(true)} />
        </div>
      )}
    </>
  );
}

function suggestion(target: string) {
  const tail = new URL(target).pathname.split("/").filter(Boolean).pop() ?? "";
  try {
    return decodeURIComponent(tail)
      .replace(/\.(?:html?|php|aspx?)$/i, "")
      .replace(/[-_]+/g, " ")
      .replace(/[\p{Cc}\p{Cf}]/gu, "")
      .trim()
      .slice(0, 120);
  } catch {
    return "";
  }
}
function evidence(crawl: boolean, navigation: boolean) {
  return !crawl
    ? t("Existing links not checked")
    : navigation
      ? t("Navigation link only")
      : t("No body link found in this crawl");
}
const rate = (page: SearchPage) =>
  page.clicks === null || !page.impressions
    ? null
    : Number(((page.clicks / page.impressions) * 100).toFixed(2));

function save(rows: Change[], crawl: boolean) {
  const plan = csv(
    [
      t("Source"),
      language() === "hi" ? t("Destination page") : t("Destination"),
      t("Link text"),
      t("Reader’s next step"),
      t("Clicks"),
      t("Impressions"),
      t("Click rate (%)"),
      t("Average position"),
      t("Evidence"),
      t("Shared words"),
    ],
    rows.map(({ source, target, anchor, next, terms, navigationOnly }) => [
      source.url,
      target.url,
      anchor.trim(),
      next.trim(),
      source.clicks,
      source.impressions,
      rate(source),
      source.position,
      evidence(crawl, navigationOnly),
      terms.join(", "),
    ]),
  );
  const href = URL.createObjectURL(new Blob([plan], { type: "text/csv;charset=utf-8" }));
  const link = Object.assign(document.createElement("a"), { href, download: "Chausar-link-plan.csv" });
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(href), 30000);
}

function Metrics({ page }: { page: SearchPage }) {
  const percent = rate(page);
  if (page.clicks === null && page.impressions === null && page.position === null)
    return <span className="text-sm text-mute">{t("No search data for this page")}</span>;
  return (
    <dl className="nums flex flex-wrap gap-x-5 gap-y-1 text-sm">
      {[
        [t("Clicks"), page.clicks === null ? "—" : count(page.clicks)],
        [t("Impressions"), page.impressions === null ? "—" : count(page.impressions)],
        [t("Click rate"), percent === null ? "—" : percent + "%"],
        [t("Average position"), page.position ?? "—"],
      ].map(([label, value]) => (
        <div key={label} className="flex items-baseline gap-1.5">
          <dt className="text-mute">{label}</dt>
          <dd className="font-medium">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Plan({ report: { site, crawl }, open }: { report: Report; open: () => void }) {
  const [target, select] = useState("");
  const [search, find] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const [query, filter] = useState("");
  const [includedOnly, limit] = useState(false);
  const [visible, more] = useState(8);
  const [edits, edit] = useState<Record<string, Edit>>({});
  const destination = site.pages.find((page) => page.url === target);
  const picks = useMemo(() => opportunities(site, target), [site, target]);
  const defaults = target ? suggestion(target) : "";
  const key = (url: string) => JSON.stringify([target, url]);
  const rows: Change[] = picks.map((pick) => ({
    ...pick,
    ...(edits[key(pick.source.url)] ?? { included: false, anchor: defaults, next: "" }),
  }));
  const chosen = rows.filter((row) => row.included);
  const needsText = chosen.some((row) => !row.anchor.trim());
  const filtered = rows.filter(
    (row) =>
      (!includedOnly || row.included) && row.source.url.toLowerCase().includes(query.trim().toLowerCase()),
  );
  // A large import should not recreate ten thousand option elements on every keystroke.
  const choices = useMemo(
    () =>
      site.pages
        .filter(({ url }) => url === target || url.toLowerCase().includes(search.trim().toLowerCase()))
        .map(({ url }) => (
          <option key={url} value={url}>
            {url}
          </option>
        )),
    [site, search, target],
  );
  return (
    <section className="@container space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className="font-semibold wrap-anywhere">{new URL(site.pages[0]!.url).host}</span>
          <span className="text-sm text-mute">{t("{n} pages", { n: count(site.pages.length) })}</span>
          <span className="text-sm text-mute">
            {crawl
              ? tn(site.links.length, "{n} link checked", "{n} links checked", {
                  n: count(site.links.length),
                })
              : t("Existing links not checked")}
          </span>
          {site.dropped > 0 && (
            <span className="text-sm text-mute">
              {tn(site.dropped, "{n} row skipped", "{n} rows skipped", { n: count(site.dropped) })}
            </span>
          )}
        </div>
        <Button onClick={open}>{t("Change files")}</Button>
      </div>
      <div className="space-y-3 rounded-xl border border-line bg-inner p-4">
        {site.pages.length > 40 && (
          <Input
            type="search"
            aria-label={t("Find a destination")}
            placeholder={t("Find a destination")}
            value={search}
            onChange={(e) => find(e.target.value)}
          />
        )}
        <label className="flex min-w-0 flex-col gap-2 font-medium">
          {t("Destination page")}
          <select
            value={target}
            aria-label={t("Destination page")}
            className="h-10 w-full min-w-0 truncate rounded-lg border border-field bg-surface px-3 text-fg focus-visible:outline-2 focus-visible:outline-focus"
            onChange={(e) => {
              select(e.target.value);
              find("");
              filter("");
              limit(false);
              more(8);
            }}
          >
            <option value="">{t("Where should readers go?")}</option>
            {choices}
          </select>
        </label>
        {destination ? (
          <Metrics page={destination} />
        ) : (
          <p className="text-sm text-fg2">
            {t(
              "Choose a page for bookings, purchases or sign-ups. Suggestions use words in page addresses and search traffic.",
            )}
          </p>
        )}
      </div>
      {destination && (
        <>
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-[14rem] flex-1 space-y-1">
              <h2 className="text-lg font-semibold">{t("Where to add a link")}</h2>
              <p className="max-w-[38rem] text-sm text-fg2">
                {t(
                  "Check the page before adding a link. Keep useful menus and choose text that explains the next step.",
                )}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <span role="status" className="text-sm">
                {t("{n} selected", { n: count(chosen.length) })}
              </span>
              <Button
                icon={Download}
                kind="primary"
                disabled={needsText || !chosen.length}
                onClick={() => save(chosen, crawl)}
              >
                {t("Download plan")}
              </Button>
            </div>
          </div>
          {needsText && (
            <div role="alert" className="flex flex-wrap items-center gap-3 text-fail">
              {t("Add link text to every selected page.")}
              <Button
                onClick={() => {
                  filter("");
                  limit(true);
                  more(Math.max(8, chosen.findIndex((row) => !row.anchor.trim()) + 1));
                  requestAnimationFrame(() =>
                    list.current?.querySelector<HTMLInputElement>('input[aria-invalid="true"]')?.focus(),
                  );
                }}
              >
                {t("Show missing text")}
              </Button>
            </div>
          )}
          {rows.length ? (
            <>
              <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                <Input
                  type="search"
                  className="min-w-0 max-w-full sm:max-w-[23rem]"
                  aria-label={t("Find a source page")}
                  placeholder={t("Find a source page")}
                  value={query}
                  onChange={(e) => {
                    filter(e.target.value);
                    more(8);
                  }}
                />
                <Checkbox
                  label={t("Selected only")}
                  checked={includedOnly}
                  onChange={(v) => {
                    limit(v);
                    more(8);
                  }}
                />
                <span className="text-sm text-mute">
                  {tn(filtered.length, "{n} suggestion", "{n} suggestions", { n: count(filtered.length) })}
                </span>
              </div>
              {rows.length === 200 && (
                <p className="text-sm text-mute">
                  {t("Showing the first 200 matches by shared words, clicks and impressions.")}
                </p>
              )}
              <div ref={list} className="space-y-3">
                {filtered
                  .slice(0, visible)
                  .map(({ source, anchor, next, included, terms, navigationOnly }) => {
                    const id = key(source.url);
                    const update = (change: Partial<Edit>) =>
                      edit((prev) => ({ ...prev, [id]: { included, anchor, next, ...change } }));
                    return (
                      <article
                        key={id}
                        className={cx(
                          "space-y-3 rounded-xl border p-4",
                          included ? "border-accent-strong bg-surface" : "border-line bg-surface",
                        )}
                      >
                        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2">
                          <h3 className="min-w-[12rem] flex-1 font-medium wrap-anywhere">
                            <FileText aria-hidden size={15} className="mr-1 inline text-mute" />
                            <bdi dir="ltr">{source.url}</bdi>
                          </h3>
                          <Checkbox
                            label={t("Include in plan")}
                            checked={included}
                            onChange={(v) => update({ included: v })}
                          />
                        </div>
                        <Metrics page={source} />
                        <div className="flex flex-wrap gap-x-4 gap-y-1 text-sm text-fg2">
                          <span className="font-medium">{evidence(crawl, navigationOnly)}</span>
                          <span className="wrap-anywhere">
                            {terms.length
                              ? t("Shared words · {words}", { words: terms.join(", ") })
                              : t("This page appears in search results.")}
                          </span>
                        </div>
                        <div className="grid gap-3 @min-[38rem]:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
                          <Field label={t("Link text")}>
                            <Input
                              value={anchor}
                              maxLength={180}
                              aria-invalid={included && !anchor.trim()}
                              onChange={(e) => update({ anchor: e.target.value })}
                            />
                          </Field>
                          <Field label={t("Reader’s next step")}>
                            <Input
                              value={next}
                              maxLength={500}
                              placeholder={t("Why would this link help here?")}
                              onChange={(e) => update({ next: e.target.value })}
                            />
                          </Field>
                        </div>
                      </article>
                    );
                  })}
                {!filtered.length && <p className="text-fg2">{t("No suggestions match these filters.")}</p>}
                {visible < filtered.length && (
                  <Button onClick={() => more((n) => n + 8)}>{t("Show more")}</Button>
                )}
              </div>
            </>
          ) : (
            <p className="text-fg2">
              {t("No matching source pages found. Try a different destination or add more related pages.")}
            </p>
          )}
        </>
      )}
      <p className="text-sm text-mute">
        {t("Download each destination’s plan before leaving. Edits stay on this screen only.")}
      </p>
    </section>
  );
}
