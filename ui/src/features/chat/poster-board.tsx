import { use, useState } from "react";
import { Check, PencilLine, Quote } from "lucide-react";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { Canvas } from "@/features/content/canvas";
import type { Poster, PosterLink } from "./business-data";
import { AddQuote } from "./quote-context";

type Props = { options: Poster[]; link: Omit<PosterLink, "index">; review?: (link: PosterLink) => void };
export default function PosterBoard({ options, link, review }: Props) {
  const [index, select] = useState(0);
  const current = options[index]!;
  const add = use(AddQuote);
  return (
    <div className="@container">
      <div
        className="grid gap-3"
        style={{ gridTemplateColumns: "repeat(" + options.length + ",minmax(0,1fr))" }}
      >
        {options.map(({ headline, subline, template }, i) => (
          <div
            key={template}
            className={cx(
              "relative mx-auto w-full max-w-72 min-w-0 self-start rounded-lg p-1.5 has-[img]:[&_button]:after:absolute",
              index === i ? "ring-2 ring-accent-text" : "ring-1 ring-line hover:bg-hover",
            )}
          >
            <div className="flex aspect-[4/5] w-full items-center justify-center bg-inner">
              <Canvas
                body={{ template, preset: "instagram_portrait", slots: { headline, subline } }}
                title={headline}
              />
            </div>
            <button
              type="button"
              onClick={() => select(i)}
              aria-pressed={i === index}
              aria-label={t("Choose design {n}", { n: i + 1 })}
              className="mt-1.5 flex w-full justify-center items-center gap-1 rounded-md py-1 text-sm font-medium after:inset-0 after:rounded-lg focus-visible:after:outline-2 focus-visible:after:outline-focus"
            >
              {i === index && <Check size={15} aria-hidden />}
              <span>{i + 1}</span>
            </button>
          </div>
        ))}
      </div>
      <div className="mt-4 mb-3 space-y-1 wrap-anywhere" aria-live="polite">
        <p className="font-semibold" dir="auto">
          {current.headline}
        </p>
        {current.subline && (
          <p className="text-sm text-fg2" dir="auto">
            {current.subline}
          </p>
        )}
      </div>
      <div className="flex flex-wrap gap-2">
        {review && (
          <Button kind="primary" size="sm" icon={PencilLine} onClick={() => review({ ...link, index })}>
            {t("Edit this design")}
          </Button>
        )}
        {add && (
          <Button
            size="sm"
            icon={Quote}
            onClick={() => add([current.headline, current.subline].filter(Boolean).join("\n"))}
          >
            {t("Quote this copy")}
          </Button>
        )}
      </div>
    </div>
  );
}
