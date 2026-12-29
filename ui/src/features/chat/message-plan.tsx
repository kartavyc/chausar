import { ChevronRight, Circle, CircleDot } from "lucide-react";
import Reader, { type Components } from "react-markdown";
import { useId, useState } from "react";
import type { Part, PlanStep } from "@/engine";
import { t } from "@/i18n";
import { Progress, StateIcon, cx } from "@/kit";

/** Only parse the engine's exact numbered format. Other snapshots are shown verbatim. */
export function proposalLines(text: string) {
  const lines = text.split("\n");
  const steps = lines.slice(1, -1);
  if (
    lines[0] === "Start with this plan?" &&
    lines.at(-1) === "After your yes it may do anything it is allowed to do, not only these steps." &&
    steps.length &&
    steps.every((line, index) => line.startsWith(index + 1 + ". "))
  )
    return steps;
}

export function repeatsPlan(steps: PlanStep[], parts: Part[]) {
  const snapshot = steps.map((s, i) => i + 1 + ". " + s.text).join("\n");
  return parts.some(
    (part) =>
      part.type === "question" &&
      part.id.startsWith("pln") &&
      proposalLines(part.text)?.join("\n") === snapshot,
  );
}

// A proposal cannot create a link, load a picture or imitate a host control. Preserve the
// destination next to the label, including parentheses and reference links parsed by Markdown.
const inline: Components = {
  a: ({ children, href }) => (
    <>
      {children}
      {href && href !== children && (
        <>
          {" "}
          <bdi dir="ltr" className="text-sm text-fg2">
            ({href})
          </bdi>
        </>
      )}
    </>
  ),
  img: ({ alt, src }) => (
    <>
      [{alt || t("Image")}]
      {typeof src === "string" && src && (
        <>
          {" "}
          <bdi dir="ltr" className="text-sm text-fg2">
            ({src})
          </bdi>
        </>
      )}
    </>
  ),
  code: ({ children }) => <code className="rounded-sm bg-hover px-1 font-mono text-sm">{children}</code>,
};

export function PlanWords({ text }: { text: string }) {
  return (
    <div className="min-w-0 wrap-anywhere" dir="auto">
      <Reader
        allowedElements={["strong", "em", "code", "a", "img", "br", "p"]}
        unwrapDisallowed
        components={inline}
      >
        {text}
      </Reader>
    </div>
  );
}

/** A snapshot belongs only to this message. A run can continue with a different plan. */
export function Plan({
  steps,
  live = true,
  repeated,
}: {
  steps: PlanStep[];
  live?: boolean;
  repeated?: boolean;
}) {
  const details = useId();
  const [expanded, expand] = useState<boolean>();
  const open = expanded ?? (!repeated && steps.length <= 8);
  if (!steps.length) return null;
  const done = steps.filter((s) => s.state === "done").length;
  const active = steps.findIndex((s) => s.state === "active");
  const now = steps[active];
  const words =
    done === steps.length
      ? t("All {n} steps done", { n: done })
      : now
        ? t("Step {n} of {all}", { n: active + 1, all: steps.length })
        : t("{done} of {all} steps done", { done, all: steps.length });
  return (
    <div className="my-3 max-w-xl">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={details}
        onClick={() => expand(!open)}
        className="-ml-1.5 flex w-full flex-wrap items-center gap-x-2 gap-y-1 rounded-md px-1.5 py-1.5 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent"
      >
        <ChevronRight
          size={15}
          aria-hidden
          className={cx("shrink-0 text-mute motion-safe:transition-transform", open && "rotate-90")}
        />
        <span className="font-medium">
          {!live && done < steps.length ? t("Plan at this point") : t("Plan")}
        </span>
        <Progress value={done} of={steps.length} label={t("Plan")} className="w-24 max-w-full" />
        <span className="nums text-sm text-fg2">{words}</span>
        {now && live && !repeated && !open && (
          <bdi className="w-full pl-6 text-sm wrap-anywhere">{now.text}</bdi>
        )}
      </button>
      <div id={details} hidden={!open}>
        {open && (
          <ol className="mt-1 flex flex-col gap-1.5">
            {steps.map((s, i) => (
              <li key={i} className="flex items-start gap-2.5">
                <StateIcon
                  tone={s.state === "done" ? "done" : live && s.state === "active" ? "working" : "quiet"}
                  icon={s.state === "active" ? CircleDot : s.state === "done" ? undefined : Circle}
                  size={15}
                  className="mt-0.75"
                />
                <div
                  dir="auto"
                  className={cx(
                    "min-w-0 flex-1 text-fg2",
                    live && s.state === "active" && "font-medium text-fg",
                  )}
                >
                  <PlanWords text={s.text} />
                  {s.state === "done" && <span className="sr-only">{t("(done)")}</span>}
                  {s.state === "active" &&
                    (live ? (
                      <span className="sr-only">{t("(in progress)")}</span>
                    ) : (
                      <span className="text-xs text-mute">{t("Last active step")}</span>
                    ))}
                </div>
              </li>
            ))}
          </ol>
        )}
      </div>
    </div>
  );
}
