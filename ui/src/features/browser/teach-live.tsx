import { GraduationCap } from "lucide-react";
import { useState } from "react";
import { t, tn } from "@/i18n";
import { Button } from "@/kit";
import { useOwner } from "@/shell/role";
import { limit, site, type Action, type LessonStep } from "./lesson";
import { Lesson } from "./teach";
import type { RecordingLesson } from "./lesson-recording";

type Capture = { steps: LessonStep[]; pending: number; missed: boolean; more: boolean };

// Keep just the action category. No callback closes over an input event.
// Successful operations retain the order in which the owner performed them.
export function useTeaching(url: string, inChat?: (lesson: RecordingLesson) => void) {
  const owner = useOwner();
  const [record, set] = useState<Capture>();
  const [review, open] = useState(false);
  const start = () =>
    set({
      steps: [{ action: "open", site: inChat ? undefined : site(url) }],
      pending: 0,
      missed: false,
      more: false,
    });
  const note = (kind: Action, action: Promise<unknown>) => {
    if (!record || review || record.steps.length >= limit) {
      // The page still receives the owner's action after collection ends.
      void action.catch(() => {});
      if (record && !review) set((r) => (r ? { ...r, more: true } : r));
      return;
    }
    const row = { action: kind };
    set((r) => {
      if (!r) return r;
      const same = (kind === "input" || kind === "scroll") && r.steps.at(-1)?.action === kind;
      return { ...r, steps: same ? r.steps : [...r.steps, row], pending: r.pending + 1 };
    });
    const finish = (ok: boolean) =>
      set((r) =>
        !r
          ? r
          : {
              ...r,
              pending: r.pending - 1,
              missed: r.missed || !ok,
              steps: ok ? r.steps : r.steps.filter((s) => s !== row),
            },
      );
    void action.then(
      () => finish(true),
      () => finish(false),
    );
  };
  const controls =
    owner &&
    (record ? (
      <Button
        kind="primary"
        disabled={record.pending > 0}
        onClick={() => {
          if (inChat) inChat({ steps: record.steps, more: record.more });
          else open(true);
        }}
      >
        {tn(record.steps.length, "Review one step", "Review {n} steps")}
      </Button>
    ) : (
      <Button icon={GraduationCap} onClick={start}>
        {t("Teach this task")}
      </Button>
    ));
  return {
    active: !!record,
    note,
    controls,
    notice: record && (
      <div className="flex flex-wrap items-center gap-2 border-b border-line bg-inner px-3 py-2">
        <span className="min-w-0 flex-1 basis-52 text-sm">
          {t(
            "Teaching records action types on this tab until review. No entered text or page labels. Leaving discards unsaved steps.",
          )}
          {record.missed && " " + t("Some actions failed. Check your steps.")}
          {record.more && " " + t("The step limit has been reached.")}
        </span>
        <Button size="sm" disabled={record.pending > 0} onClick={() => set(undefined)}>
          {t("Discard steps")}
        </Button>
        {review && (
          <Lesson
            steps={record.steps}
            more={record.more}
            close={() => {
              open(false);
              set(undefined);
            }}
          />
        )}
      </div>
    ),
  };
}
