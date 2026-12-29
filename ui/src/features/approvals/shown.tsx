/**
 * What a person reads before saying yes (`facts.shown`), the same on every screen that asks: the
 * approvals list, a request opened on the phone or from a notification, a card in chat, Home. The
 * yes is tied to exactly this (`facts.bound`), so nothing here is paraphrased or left out: long text
 * is shortened with a way to open all of it, and what hides in text is shown as the engine marked it.
 * Labels and warnings are the engine's words and are translated; what leaves is shown as it is.
 * Lines the asker wrote (`written`: the input in words) stand apart under their own heading, with caller-chosen
 * labels quoted verbatim. Browser reasons stay here even when we can offer a translation.
 */
import { useId, useState } from "react";
import type { Shown, ShownChange } from "@/contracts";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { Button, StateIcon, cx } from "@/kit";
import { browserAgentLine, intentTranslation, reviewText } from "./review-words";

const isBig = (text: string) => text.length > 420 || text.split("\n").length > 7;

/** Past this many lines the list scrolls inside the card, so a long "all of it" list stays whole. */
export const SCROLLS_AFTER = 12;

export function ShownList({ shown, all, tool }: { shown: Shown[]; all?: boolean; tool?: string }) {
  const long = shown.length > SCROLLS_AFTER;
  const own = shown.filter((s) => !s.written);
  const written = shown.filter((s) => s.written);
  // Several of these lists can stand in one window, so the heading's id is this list's own.
  const heading = useId();
  return (
    <div
      className={cx("flex flex-col gap-2", long && "max-h-[60vh] overflow-y-auto overscroll-contain pr-1")}
      role={long ? "group" : undefined}
      tabIndex={long ? 0 : undefined}
      aria-label={long ? t("Everything this covers, {n} lines", { n: shown.length }) : undefined}
      data-scrolls={long ? "" : undefined}
    >
      {own.length > 0 && (
        <dl className="flex flex-col gap-2">
          {own.map((s, i) => (
            <ShownItem key={`${s.label}-${i}`} item={s} all={all} tool={tool} />
          ))}
        </dl>
      )}
      {written.length > 0 && (
        <div role="group" aria-labelledby={heading} data-written="" className="flex flex-col gap-2">
          <p
            id={heading}
            className={cx("text-sm text-fg2", own.length > 0 && "mt-1 border-t border-line pt-2")}
          >
            {t("As written by whoever asks, not read by Chausar from your records")}
          </p>
          <dl className="flex flex-col gap-2">
            {written.map((s, i) => (
              <ShownItem key={`w-${s.label}-${i}`} item={s} all={all} tool={tool} />
            ))}
          </dl>
        </div>
      )}
    </div>
  );
}

export function ShownItem({ item: s, all, tool }: { item: Shown; all?: boolean; tool?: string }) {
  const text = reviewText(s, tool);
  const translation = intentTranslation(s, tool);
  const label = s.written && !browserAgentLine(s, tool) ? s.label : engine(s.label);
  const big = isBig(s.display ?? s.text);
  const [open, setOpen] = useState(Boolean(all));
  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,28%)_minmax(0,1fr)] @max-[19rem]/approval:grid-cols-1 gap-x-3 wrap-anywhere">
      <dt className="text-sm leading-5 text-fg2">{s.written ? `“${label}”` : label}</dt>
      <dd className="min-w-0">
        {s.before != null && (
          <p className="whitespace-pre-wrap wrap-anywhere text-mute line-through">{s.before}</p>
        )}
        <p className={cx("whitespace-pre-wrap wrap-anywhere", big && !all && !open && "line-clamp-6")}>
          {translation ?? text}
        </p>
        {translation && (
          <details className="mt-1 text-sm text-fg2">
            <summary className="cursor-pointer">{t("Original message")}</summary>
            <p className="whitespace-pre-wrap wrap-anywhere">{text}</p>
          </details>
        )}
        {big && !all && (
          <Button
            kind="ghost"
            size="sm"
            className="-ml-2.5 mt-1"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? t("Show less") : t("Show all of it")}
          </Button>
        )}
        {s.warning && (
          <p className="mt-1.5 flex items-start gap-1.5 text-sm">
            <StateIcon tone="needs" /> {engine(s.warning)}
          </p>
        )}
      </dd>
    </div>
  );
}

// shown::diff appends the first 12 characters of a digest. Preserve the
// original rows in the disclosure, including any duplicate-looking versions.
const versionSuffix = / \[(?:[0-9a-f]{12}|sha256:[0-9a-f]{5})\]$/;

/** What changed since the person opened it, from what to what. */
export function ChangedList({ changes, payment }: { changes: ShownChange[]; payment?: Shown[] | null }) {
  // Only the engine's visible checkout lines qualify. Don't infer a total,
  // suppress altered form fields or translate text supplied by the shop.
  const quote = payment?.find((s) => !s.written && s.label === "The page says" && s.digest);
  const current = quote?.display ?? quote?.text;
  const version = quote?.digest?.slice(0, 12);
  const changed = changes.find(
    (c) => version && c.label === quote?.label && c.after === current + " [" + version + "]",
  );
  const earlier = changed?.before?.replace(versionSuffix, "");
  if (!changed || !earlier || !current || earlier === current) return <Differences changes={changes} />;
  const rest = changes.filter((change) => {
    if (change === changed) return false;
    if (!change.before || !change.after || !versionSuffix.test(change.before)) return true;
    const before = change.before.replace(versionSuffix, "");
    const after = change.after.replace(versionSuffix, "");
    // Retain changed fields, hidden text and any other checkout changes.
    // Only collapse the same notice and the same pair of quoted lines.
    if (change.label === "Before the press") return before !== after;
    if (change.label !== "Page text") return true;
    return !(
      before.startsWith(earlier + "\n") &&
      after.startsWith(current + "\n") &&
      before.slice(earlier.length) === after.slice(current.length)
    );
  });
  return (
    <>
      <dl
        aria-label={t("Checkout comparison")}
        className="mt-3 grid grid-cols-2 gap-4 @max-[24rem]/approval:grid-cols-1"
      >
        <div className="min-w-0">
          <dt className="text-sm text-fg2">{t("Earlier on this page")}</dt>
          <dd className="nums mt-1 whitespace-pre-wrap wrap-anywhere text-fg2" dir="auto">
            {earlier}
          </dd>
        </div>
        <div className="min-w-0">
          <dt className="text-sm text-fg2">{t("The page now shows")}</dt>
          <dd className="nums mt-1 font-semibold whitespace-pre-wrap wrap-anywhere text-fg" dir="auto">
            {current}
          </dd>
        </div>
      </dl>
      <Differences changes={rest} />
      <details className="mt-2 text-sm text-fg2">
        <summary className="cursor-pointer">{t("Checkout version details")}</summary>
        <Differences changes={changes} />
      </details>
    </>
  );
}

function Differences({ changes }: { changes: ShownChange[] }) {
  if (!changes.length) return null;
  return (
    <dl className="mt-2 grid grid-cols-[minmax(0,28%)_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm">
      {changes.map((c, i) => (
        <div key={`${c.label}-${i}`} className="contents">
          <dt className="text-mute">{engine(c.label)}</dt>
          <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere">
            {c.before != null && <span className="text-mute line-through">{c.before}</span>}
            {c.before != null && c.after != null && " "}
            {c.after != null && <span>{c.label === "The agent says" ? c.after : engine(c.after)}</span>}
          </dd>
        </div>
      ))}
    </dl>
  );
}
