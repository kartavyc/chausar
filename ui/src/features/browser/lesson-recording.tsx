import { useEffect, useState } from "react";
import { useAction, useHasAll, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, Load, Select, full } from "@/kit";
import { type LessonStep, limit, recordedStep, site } from "./lesson";

export type RecordingLesson = { steps: LessonStep[]; more: boolean };

export function LessonRecording({
  choose,
  sample,
  show,
}: {
  show?: () => void;
  choose: (lesson: RecordingLesson) => void;
  sample?: (page: "record" | "saved") => void;
}) {
  const available = useHasAll(["browser.recordings", "browser.steps"]);
  const [open, setOpen] = useState(false);
  return (
    <>
      {show && (
        <Button className="justify-self-start" onClick={show}>
          {t("Show a task in the browser")}
        </Button>
      )}
      <div className="grid gap-2 rounded-lg border border-line p-3">
        <h3 className="font-semibold">{t("Show a stock check")}</h3>
        {sample ? (
          <>
            <p className="text-sm text-fg2">
              {t(
                "Use a fictional print order. Only three choices on the sample page are recorded. Your screen, typing and other tabs stay private.",
              )}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" onClick={() => sample("record")}>
                {t("Start demonstration")}
              </Button>
              <Button size="sm" onClick={() => sample("saved")}>
                {t("Rehearse a stock check")}
              </Button>
            </div>
          </>
        ) : (
          <p className="text-sm text-fg2">
            {t("Draft skills are unavailable here. You can still type an example below.")}
          </p>
        )}
      </div>
      {available && (
        <div className="grid justify-items-start gap-2">
          <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
            {t("Use a browser recording")}
          </Button>
          {open && <RecordingPicker choose={choose} />}
        </div>
      )}
    </>
  );
}

function RecordingPicker({ choose }: { choose: (lesson: RecordingLesson) => void }) {
  const list = useOp("browser.recordings", {}, { topics: ["browser_steps", "browser_tabs"] });
  const { refetch } = list;
  // Saved steps can be added without a recording event.
  useEffect(() => void refetch({ cancelRefetch: false }), [refetch]);
  const [tab, setTab] = useState<string>();
  const [changed, setChanged] = useState(false);
  const recording = list.data?.find((r) => r.tab === tab);
  const steps = useAction("browser.steps");

  if (list.error) return <ErrorNote error={list.error} onRetry={() => void refetch()} />;
  return (
    <Load query={list} rows={1} empty={<p role="status">{t("No browser recordings in this workspace.")}</p>}>
      {(recordings) => (
        <div className="grid w-full gap-2">
          <Field label={t("Browser recording")}>
            <Select
              value={recording?.tab}
              onChange={(tab) => {
                setTab(tab);
                setChanged(false);
              }}
              disabled={list.isFetching || steps.isPending}
              options={recordings.map((r) => ({
                value: r.tab,
                label: `${site(r.first_url) ?? t("Browser recording")} · ${full(r.last_at)} · ${tn(r.steps, "1 step", "{n} steps")}`,
              }))}
            />
          </Field>
          {(changed || (tab && !recording)) && (
            <p role="status">{t("This recording has changed. Choose a recording again.")}</p>
          )}
          {recording && (
            <Button
              size="sm"
              className="justify-self-start"
              busy={steps.isPending}
              disabled={list.isFetching}
              onClick={() =>
                steps.mutate(
                  { tab: recording.tab },
                  {
                    onSuccess: (all) => {
                      if (
                        all.length !== recording.steps ||
                        all[0]?.at !== recording.first_at ||
                        all.at(-1)?.at !== recording.last_at ||
                        all.some((s) => s.tab_id !== recording.tab)
                      ) {
                        setTab(undefined);
                        setChanged(true);
                        void refetch();
                        return;
                      }
                      // The chat carries only action categories and instructions the owner writes.
                      choose({
                        steps: all.slice(0, limit).map(({ action }) => recordedStep({ action, url: "" })),
                        more: all.length > limit,
                      });
                    },
                  },
                )
              }
            >
              {t("Use these steps")}
            </Button>
          )}
        </div>
      )}
    </Load>
  );
}
