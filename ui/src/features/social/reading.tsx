import { useState } from "react";
import type { PostView } from "@/contracts";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Select, full, useNow } from "@/kit";
import { day, metrics, parseCount, validReading, type Metric, type Reading } from "./results";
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
export const windowName = (days: number) => (days === 1 ? t("First 24 hours") : t("First 7 days"));
export const postName = (p: PostView) => first(p.text).slice(0, 100) || p.file?.name || t("A picture");

export function ReadingDialog({
  post,
  existing,
  onSave,
  onClose,
}: {
  post: PostView;
  existing?: Reading;
  onSave: (reading: Reading | null) => boolean;
  onClose: () => void;
}) {
  const now = useNow();
  // A lookup time or a scheduled time is not a publication time.
  const initial =
    existing?.published ??
    post.said_posted_at ??
    (post.done_how === "the platform accepted it" ? post.done_at : null);
  const [published, setPublished] = useState(initial ? local(initial) : "");
  const [days, setDays] = useState<Reading["days"]>(existing?.days ?? 7);
  const [delivery, setDelivery] = useState<Reading["delivery"]>(existing?.delivery ?? "mixed");
  const [account, setAccount] = useState(existing?.account ?? post.account ?? "");
  const [format, setFormat] = useState(existing?.format ?? "");
  const [offer, setOffer] = useState(existing?.offer ?? "");
  const [source, setSource] = useState(existing?.source ?? "");
  const [tag, setTag] = useState(existing?.tag ?? "");
  const [values, setValues] = useState(() =>
    Object.fromEntries(metrics.map((k) => [k, String(existing?.counts[k] ?? "")])),
  );
  const [checked, setChecked] = useState(false);
  const changed =
    existing &&
    (published !== local(existing.published) ||
      days !== existing.days ||
      delivery !== existing.delivery ||
      account.trim() !== existing.account ||
      tag.trim() !== existing.tag);
  const [error, setError] = useState("");
  const [removing, setRemoving] = useState(false);
  const start = initial && published === local(initial) ? initial : new Date(published).getTime();
  const end = start + days * day;
  const names = metricNames();
  const deliveries = deliveryNames();
  const counts = Object.fromEntries(
    metrics.map((k) => [k, parseCount(values[k] ?? "")]),
  ) as Reading["counts"];
  const tracked = counts.enquiries !== null || counts.visits !== null;
  function save() {
    const reading: Reading = {
      published: start,
      days,
      delivery,
      counts,
      account: post.connection_id ? post.account || post.connection_id : account.trim(),
      source: source.trim(),
      format: format.trim(),
      offer: offer.trim(),
      tag: tag.trim(),
    };
    if (!removing && !validReading(reading, post, Date.now())) {
      setError(
        metrics.some((k) => Number.isNaN(counts[k]))
          ? t("Use whole numbers from zero up, or leave the count blank.")
          : tracked && !tag.trim()
            ? t("Give the post tag used to track these visits or enquiries.")
            : t(
                "Check the publication time, account, format, offer and source. Add at least one count for a complete window.",
              ),
      );
      return;
    }
    if (!onSave(removing ? null : reading))
      setError(t("This tab could not store your changes. Check browser storage and try again."));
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
      onOpenChange={(o) => !o && onClose()}
      width="lg"
      title={removing ? t("Remove these results?") : existing ? t("Edit results") : t("Add results")}
      about={[post.platform, post.client, postName(post)].filter(Boolean).join(" · ")}
      actions={
        <>
          {error && (
            <p role="alert" className="w-full text-sm text-fail">
              {error}
            </p>
          )}
          {existing && !removing && (
            <Button
              kind="ghost"
              onClick={() => {
                setError("");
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
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind={removing ? "danger" : "primary"}
            disabled={!!changed && !checked && !removing}
            onClick={save}
          >
            {removing ? t("Remove") : t("Keep in this tab")}
          </Button>
        </>
      }
    >
      {removing ? (
        <p>{t("Only the counts and notes for this post in this tab will be cleared.")}</p>
      ) : (
        <div className="@container space-y-4">
          <p className="text-sm text-fg2">
            {t(
              "Copy counts from your reports for the same period. Leave unknowns blank. Use 0 only if the report shows zero.",
            )}
          </p>
          <div className="grid gap-3 @min-[26rem]:grid-cols-2">
            <Field label={t("Published at")} hint={Intl.DateTimeFormat().resolvedOptions().timeZone}>
              <Input
                type="datetime-local"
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
              <Select
                value={String(days)}
                options={[1, 7].map((d) => ({ value: String(d), label: windowName(d) }))}
                onChange={(v) => {
                  setChecked(false);
                  setDays(v === "1" ? 1 : 7);
                }}
              />
            </Field>
            <Field label={t("Account")}>
              <Input
                readOnly={!!post.connection_id}
                value={post.connection_id ? post.account || post.connection_id : account}
                maxLength={100}
                onChange={(e) => {
                  setChecked(false);
                  setAccount(e.target.value);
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
              <Input
                placeholder={t("For example, a feed photo")}
                maxLength={100}
                value={format}
                onChange={(e) => setFormat(e.target.value)}
              />
            </Field>
            <Field label={t("Offer")}>
              <Input
                placeholder={t("For example, a uniform fitting")}
                maxLength={100}
                value={offer}
                onChange={(e) => setOffer(e.target.value)}
              />
            </Field>
          </div>
          {end > now && (
            <p role="status">{t("Still measuring. Check the report on {date}.", { date: full(end) })}</p>
          )}
          <Field
            label={t("Source of the counts")}
            hint={t("Name the reports or records. Leave out customer details.")}
          >
            <Input maxLength={100} value={source} onChange={(e) => setSource(e.target.value)} />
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
              maxLength={100}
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
