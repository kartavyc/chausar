import { useState } from "react";
import type { PostView } from "@/contracts";
import { asError, useOp, useWorkspace, useHas, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, full, count, useNow } from "@/kit";
import {
  businessCode,
  day,
  formats,
  sources,
  publication,
  metrics,
  parseCount,
  validReading,
  type Metric,
  type Reading,
} from "./results";
import { first, local } from "./words";

export const metricNames = () => ({
  enquiries: t("Tracked enquiries"),
  visits: t("Tagged visits"),
  saves: t("Saves"),
  shares: t("Shares"),
  replies: t("Replies"),
  reach: t("Accounts reached"),
  views: t("Post views"),
  impressions: t("Impressions"),
});
export const deliveryNames = () => ({
  organic: t("Unpaid"),
  paid: t("Paid or boosted"),
  mixed: t("Combined or unknown"),
});
export const formatNames = () => ({
  feed_photo: t("Feed photo"),
  feed_video: t("Feed video"),
  reel: t("Reel"),
  story: t("Story"),
  carousel: t("Carousel"),
  text: t("Text post"),
  short: t("Short video"),
  video: t("Video"),
});
export const sourceNames = () => ({
  analytics: t("Post analytics"),
  records: t("Business records"),
  both: t("Post analytics and business records"),
});
export const windowName = (days: number) => (days === 1 ? t("First 24 hours") : t("First 7 days"));
export const postName = (p: PostView) => first(p.text).slice(0, 100) || p.file?.name || t("A picture");

export function reported(reading: Reading, metric: Metric, ambiguous: boolean) {
  const value = reading.counts[metric];
  if (value === null) return t("Not reported");
  if (ambiguous && (metric === "enquiries" || metric === "visits")) return t("Source unclear");
  return count(value);
}

export function ReadingSummary({
  post,
  reading: r,
  checkTag,
}: {
  post: PostView;
  reading: Reading;
  checkTag: boolean;
}) {
  const names = metricNames();
  return (
    <div className="space-y-3">
      <p className="font-medium wrap-anywhere">
        {[
          r.offer,
          post.account ?? r.account,
          formatNames()[r.format],
          deliveryNames()[r.delivery],
          windowName(r.days),
        ].join(" · ")}
      </p>
      {checkTag && (
        <p role="alert" className="text-fg2">
          {t("Several posts use this tag. Visits and enquiries cannot be assigned to one post.")}
        </p>
      )}
      <dl className="nums grid grid-cols-2 gap-3 @min-[32rem]:grid-cols-4">
        {metrics.map((k) => (
          <div key={k}>
            <dt className="text-sm text-fg2">{names[k]}</dt>
            <dd className="font-medium">{reported(r, k, checkTag)}</dd>
          </div>
        ))}
      </dl>
      <div className="text-sm text-fg2 wrap-anywhere">
        <p>
          {t("Entered from {source}", { source: sourceNames()[r.source] })}
          {r.tag && " · " + t("Tag {tag}", { tag: r.tag })}
        </p>
        <p>
          {full(r.published)} → {full(r.published + r.days * day)} ·{" "}
          {Intl.DateTimeFormat().resolvedOptions().timeZone}
        </p>
        <p>
          {t(
            "You entered these figures. Chausar did not verify them or measure sales. Views and impressions can include repeats.",
          )}
        </p>
      </div>
    </div>
  );
}

/** Read just this post, even when its publication and calendar dates are in different months. */
export function SavedResults({ post }: { post: PostView }) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const ws = useWorkspace();
  const has = useHas("social.results");
  const [open, setOpen] = useState(false);
  if (!has || me.error || !me.data?.host_owner || post.workspace_id !== ws.id) return null;
  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)} className="@container">
      <summary className="cursor-pointer font-medium">{t("Saved post results")}</summary>
      {open && [1, 7].map((days) => <SavedWindow key={days} post={post} days={days} />)}
    </details>
  );
}

function SavedWindow({ post, days }: { post: PostView; days: number }) {
  const q = useOp("social.results", { id: post.id, days }, { topics: ["connections"] });
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <p role="status">{t("Loading")}</p>;
  const row = q.data[0];
  if (
    !row ||
    row.blocked ||
    row.post.id !== post.id ||
    row.post.workspace_id !== post.workspace_id ||
    row.post.seen !== post.seen ||
    row.owner_entered !== !!row.reading ||
    (row.owner_entered &&
      (!validReading(row.reading, row.post, row.saved_at ?? 0) || row.reading.days !== days))
  ) {
    return (
      <p role="alert">
        {windowName(days)} ·{" "}
        {t(
          "These results are unavailable. Check the original account and reopen the review. You can still remove saved results.",
        )}
      </p>
    );
  }
  return (
    <div className="py-3">
      {validReading(row.reading, row.post, row.saved_at ?? 0) ? (
        <ReadingSummary post={row.post} reading={row.reading} checkTag={row.ambiguous_tag} />
      ) : (
        <p>
          {windowName(days)} · {t("No saved results")}
        </p>
      )}
    </div>
  );
}

export function ReadingDialog({
  post,
  existing,
  days,
  removeOnly,
  onSave,
  onClose,
}: {
  post: PostView;
  existing?: Reading;
  days: 1 | 7;
  removeOnly: boolean;
  onSave: (reading: Reading | null) => Promise<void>;
  onClose: () => void;
}) {
  const now = useNow();
  // A lookup time or a scheduled time is not a publication time.
  const stamp = existing?.published ?? publication(post);
  const initial = stamp && Number.isFinite(new Date(stamp).getTime()) ? stamp : null;
  const [published, setPublished] = useState(initial ? local(initial) : "");
  const [delivery, setDelivery] = useState<Reading["delivery"]>(existing?.delivery ?? "mixed");
  const [account, setAccount] = useState(existing?.account ?? post.connection_id ?? "");
  const [format, setFormat] = useState(existing?.format);
  const [offer, setOffer] = useState(existing?.offer ?? "");
  const [source, setSource] = useState(existing?.source);
  const [tag, setTag] = useState(existing?.tag ?? "");
  const [values, setValues] = useState(() =>
    Object.fromEntries(metrics.map((k) => [k, String(existing?.counts[k] ?? "")])),
  );
  const [checked, setChecked] = useState(false);
  const changed =
    existing &&
    (published !== local(existing.published) ||
      format !== existing.format ||
      source !== existing.source ||
      offer !== existing.offer ||
      delivery !== existing.delivery ||
      account.trim() !== existing.account ||
      tag.trim() !== existing.tag);
  const [error, setError] = useState("");
  const [removing, setRemoving] = useState(removeOnly);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<EngineError>();
  const start = initial && published === local(initial) ? initial : new Date(published).getTime();
  const end = start + days * day;
  const names = metricNames();
  const deliveries = deliveryNames();
  const counts = Object.fromEntries(
    metrics.map((k) => [k, parseCount(values[k] ?? "")]),
  ) as Reading["counts"];
  const tracked = counts.enquiries !== null || counts.visits !== null;
  async function save() {
    setFailure(undefined);
    setError("");
    const reading =
      source && format
        ? {
            published: start,
            days,
            delivery,
            counts,
            account: account.trim(),
            source,
            format,
            offer: offer.trim(),
            tag: tag.trim(),
          }
        : null;
    if (!removing && !validReading(reading, post, Date.now())) {
      setError(
        metrics.some((k) => Number.isNaN(counts[k]))
          ? t("Use whole numbers from zero up, or leave the count blank.")
          : tracked && !tag.trim()
            ? t("Give the post tag used to track these visits or enquiries.")
            : (!post.connection_id && !!account && !businessCode(account.trim())) ||
                (!!offer && !businessCode(offer.trim())) ||
                (!!tag && !businessCode(tag.trim()))
              ? t(
                  "Use short codes starting with a letter. Use Hindi or lowercase English, dashes, underscores and up to four digits.",
                )
              : t(
                  "Check the publication time, account, format, offer and source. Add at least one count for a complete window.",
                ),
      );
      return;
    }
    setBusy(true);
    try {
      await onSave(removing ? null : reading);
    } catch (e) {
      setFailure(asError(e));
      setBusy(false);
    }
  }
  const field = (key: Metric) => (
    <Field
      key={key}
      label={names[key]}
      error={Number.isNaN(counts[key]) ? t("Enter a whole number.") : undefined}
    >
      <Input
        inputMode="numeric"
        maxLength={24}
        value={values[key]}
        onChange={(e) => {
          setError("");
          setValues({ ...values, [key]: e.target.value });
        }}
      />
    </Field>
  );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      width="lg"
      title={removing ? t("Remove these results?") : existing ? t("Edit results") : t("Add results")}
      about={[post.platform, post.client, post.account ?? existing?.account, postName(post), windowName(days)]
        .filter(Boolean)
        .join(" · ")}
      actions={
        <>
          {failure && <ErrorNote error={failure} />}
          {error && (
            <p role="alert" className="w-full text-sm text-fail">
              {error}
            </p>
          )}
          {existing && !removing && (
            <Button
              kind="ghost"
              disabled={busy}
              onClick={() => {
                setError("");
                setFailure(undefined);
                setRemoving(true);
              }}
            >
              {t("Remove results")}
            </Button>
          )}
          {changed && !removing && (
            <div className="w-full">
              <Checkbox
                checked={checked}
                onChange={setChecked}
                label={t("I checked these counts against the new details.")}
              />
            </div>
          )}
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind={removing ? "danger" : "primary"}
            disabled={!!changed && !checked && !removing}
            busy={busy}
            onClick={() => void save()}
          >
            {removing ? t("Remove") : t("Save results")}
          </Button>
        </>
      }
    >
      {removing ? (
        <p>
          {t(
            "Only your saved results for this post and period will be removed. The post will stay as it is.",
          )}
        </p>
      ) : (
        <div className="@container space-y-4">
          <p className="text-sm text-fg2">
            {t(
              "Copy counts from your reports for the same period. Leave unknowns blank. Use 0 only if the report shows zero.",
            )}
          </p>
          <p className="text-sm text-fg2">
            {t("Use business codes for accounts, offers and tags. Leave out names and contact details.")}
          </p>
          <div className="grid gap-3 @min-[26rem]:grid-cols-2">
            <Field label={t("Published at")} hint={Intl.DateTimeFormat().resolvedOptions().timeZone}>
              <Input
                type="datetime-local"
                readOnly={publication(post) != null}
                value={published}
                onChange={(e) => {
                  setChecked(false);
                  setPublished(e.target.value);
                }}
              />
            </Field>
            <Field
              label={t("Measurement window")}
              hint={Number.isFinite(end) && t("Through {date}", { date: full(end) })}
            >
              <Input readOnly value={windowName(days)} />
            </Field>
            <Field label={t("Account")}>
              <Input
                readOnly={!!post.connection_id}
                value={post.connection_id ? post.account || post.connection_id : account}
                maxLength={32}
                onChange={(e) => {
                  setChecked(false);
                  setAccount(e.target.value.toLowerCase());
                }}
              />
            </Field>
            <Field label={t("Distribution")}>
              <Select
                value={delivery}
                onChange={(v) => {
                  setChecked(false);
                  setDelivery(v);
                }}
                options={Object.entries(deliveries).map(([value, label]) => ({
                  value: value as Reading["delivery"],
                  label,
                }))}
              />
            </Field>
            <Field label={t("Placement and format")}>
              <Select
                value={format}
                options={formats.map((value) => ({ value, label: formatNames()[value] }))}
                onChange={(v) => {
                  setChecked(false);
                  setFormat(v);
                }}
              />
            </Field>
            <Field label={t("Offer")}>
              <Input
                placeholder={t("For example, fitting")}
                maxLength={32}
                value={offer}
                onChange={(e) => {
                  setChecked(false);
                  setOffer(e.target.value.toLowerCase());
                }}
              />
            </Field>
          </div>
          {end > now && (
            <p role="status">{t("Still measuring. Check the report on {date}.", { date: full(end) })}</p>
          )}
          <Field label={t("Source of the counts")}>
            <Select
              value={source}
              options={sources.map((value) => ({ value, label: sourceNames()[value] }))}
              onChange={(v) => {
                setChecked(false);
                setSource(v);
              }}
            />
          </Field>
          <div className="grid grid-cols-2 gap-3 @min-[30rem]:grid-cols-4">{metrics.map(field)}</div>
          <Field
            label={t("Unique post tag")}
            optional={!tracked}
            hint={t(
              "For visits and enquiries, use a link or form tag unique to this post. Count each customer request once. Leave uncertain sources out.",
            )}
          >
            <Input
              maxLength={32}
              value={tag}
              onChange={(e) => {
                setChecked(false);
                setTag(e.target.value);
              }}
            />
          </Field>
        </div>
      )}
    </Dialog>
  );
}
