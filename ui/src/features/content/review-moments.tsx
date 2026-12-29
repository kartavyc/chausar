import { useId } from "react";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { linesAt, reviewStops, type ReviewLine } from "./review-lines";
import { stamp } from "./word-sequence";

export type Corrections = {
  caption?: (index: number) => void;
  title?: (line?: Extract<ReviewLine, { kind: "title" }>) => void;
};

const jumpStyle =
  "h-auto! min-h-8 touch:min-h-9 min-w-0 whitespace-normal! wrap-anywhere px-2! py-1 aria-pressed:bg-selected! aria-pressed:text-on-selected! aria-pressed:border-selected!";

export function Moments({
  lines,
  total,
  at,
  seek,
}: {
  lines: ReviewLine[];
  total: number;
  at: number;
  seek: (at: number) => void;
}) {
  const { first, numbers, ending } = reviewStops(lines, total);
  const next = numbers.find((ms) => ms > at) ?? numbers[0];
  const index = numbers.indexOf(at);
  return (
    <div
      role="group"
      aria-label={t("Jump to a moment")}
      className="flex min-w-0 flex-wrap gap-1.5 narrow:grid narrow:grid-cols-2"
    >
      <Button size="sm" className={jumpStyle} aria-pressed={at === 0} onClick={() => seek(0)}>
        {t("First frame")}
      </Button>
      {first != null && first > 0 && (
        <Button size="sm" className={jumpStyle} aria-pressed={at === first} onClick={() => seek(first)}>
          {t("First words")}
        </Button>
      )}
      {next != null && (
        <Button size="sm" className={jumpStyle} aria-pressed={index >= 0} onClick={() => seek(next)}>
          {index >= 0 && numbers.length > 1 ? t("Next number") : t("Check numbers")}
          {numbers.length > 1 && (
            <span className="nums text-xs">
              {index >= 0 ? index + 1 + " / " : ""}
              {numbers.length}
            </span>
          )}
        </Button>
      )}
      <Button size="sm" className={jumpStyle} aria-pressed={at === ending} onClick={() => seek(ending)}>
        {t("Ending")}
      </Button>
    </div>
  );
}

const correctionStyle =
  "max-w-full h-auto! min-h-7 touch:min-h-9 whitespace-normal! py-1 wrap-anywhere narrow:order-last";

export function Wording({
  lines,
  at,
  burn,
  edit,
}: {
  lines: ReviewLine[];
  at: number;
  burn: boolean;
  edit?: Corrections;
}) {
  const wording = useId();
  const visible = linesAt(lines, at);
  // Keep corresponding prices level on small screens. With overlapping titles
  // or captions, keep each edit next to its own text instead.
  const distinct = visible.length === 2 && visible[0]?.kind !== visible[1]?.kind;
  return (
    <div className="grid min-w-0 gap-2 text-sm narrow:gap-1">
      {!visible.length && lines.length > 0 && <p className="text-fg2">{t("No text at this moment")}</p>}
      {visible.map((line, i) => (
        <div
          key={i}
          className={cx("flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1", distinct && "narrow:contents")}
        >
          <div id={wording + "-" + i} className="min-w-0 flex-1 basis-36">
            <p className="flex flex-wrap items-baseline gap-x-2 text-xs text-fg2">
              <span>
                {line.kind === "title" ? t("Title text") : burn ? t("On video") : t("Separate SRT")}
              </span>
              <span className="nums wrap-anywhere">
                {stamp(line.start_ms)} – {stamp(line.end_ms)}
              </span>
            </p>
            <p className="whitespace-pre-wrap wrap-anywhere text-base font-medium" dir="auto">
              {line.text}
            </p>
          </div>
          {line.kind === "caption" && edit?.caption && (
            <Button
              size="sm"
              className={correctionStyle}
              aria-describedby={wording + "-" + i}
              onClick={() => edit.caption?.(line.index)}
            >
              {t("Fix this caption")}
            </Button>
          )}
          {line.kind === "title" && line.clip.id && edit?.title && (
            <Button
              size="sm"
              className={correctionStyle}
              aria-describedby={wording + "-" + i}
              onClick={() => edit.title?.(line)}
            >
              {t("Edit title card")}
            </Button>
          )}
        </div>
      ))}
      {at === 0 && !visible.some((q) => q.kind === "title") && edit?.title && (
        <div>
          <Button size="sm" className={correctionStyle} onClick={() => edit.title?.()}>
            {t("Add opening title")}
          </Button>
        </div>
      )}
    </div>
  );
}
