import { t } from "@/i18n";
import { Button } from "@/kit";
import { linesAt, reviewStops, type ReviewLine } from "./review-lines";
import { stamp } from "./word-sequence";

export type Corrections = {
  caption?: (index: number) => void;
  title?: (line?: Extract<ReviewLine, { kind: "title" }>) => void;
};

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
    <div className="flex min-w-0 flex-wrap items-center gap-2 [&_button[aria-pressed=true]]:bg-selected [&_button[aria-pressed=true]]:border-fg">
      <Button size="sm" aria-pressed={at === 0} onClick={() => seek(0)}>
        {t("First frame")}
      </Button>
      {first != null && first > 0 && (
        <Button size="sm" aria-pressed={at === first} onClick={() => seek(first)}>
          {t("First words")}
        </Button>
      )}
      {next != null && (
        <Button size="sm" aria-pressed={index >= 0} onClick={() => seek(next)}>
          {index >= 0 && numbers.length > 1 ? t("Next number") : t("Check numbers")}
          {numbers.length > 1 && (
            <span aria-hidden className="nums text-xs text-fg2">
              {index >= 0 ? index + 1 + " / " : ""}
              {numbers.length}
            </span>
          )}
        </Button>
      )}
      <Button size="sm" aria-pressed={at === ending} onClick={() => seek(ending)}>
        {t("Ending")}
      </Button>
    </div>
  );
}

const correctionStyle = "max-w-full h-auto! min-h-7 whitespace-normal! py-1 wrap-anywhere";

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
  const visible = linesAt(lines, at);
  return (
    <div className="grid min-w-0 gap-2 text-sm">
      {visible.map((line, i) => (
        <div key={i} className="flex min-w-0 flex-wrap items-center gap-2">
          <div className="min-w-0 flex-1 basis-36">
            <p className="nums text-xs text-fg2 wrap-anywhere">
              {line.kind === "title" ? t("Title text") : burn ? t("On video") : t("Separate SRT")} ·{" "}
              {stamp(line.start_ms)} – {stamp(line.end_ms)}
            </p>
            <p className="whitespace-pre-wrap wrap-anywhere font-medium" dir="auto">
              {line.text}
            </p>
          </div>
          {line.kind === "caption" && edit?.caption && (
            <Button size="sm" className={correctionStyle} onClick={() => edit.caption?.(line.index)}>
              {t("Fix this caption")}
            </Button>
          )}
          {line.kind === "title" && line.clip.id && edit?.title && (
            <Button size="sm" className={correctionStyle} onClick={() => edit.title?.(line)}>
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
