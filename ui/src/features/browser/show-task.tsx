import { useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { BrowserTabPicker } from "./beside";
import type { RecordingLesson } from "./lesson-recording";
import { LiveTab } from "./live";

/** Stay in the original composer until the owner decides what to do with the lesson. */
export default function ShowTask({
  choose,
  back,
}: {
  choose: (lesson: RecordingLesson) => void;
  back: () => void;
}) {
  const [tab, select] = useState<string>();
  if (!tab) return <BrowserTabPicker teaching current={null} done={(id) => (id ? select(id) : back())} />;
  return (
    <Dialog
      open
      width="lg"
      title={t("Show a task in the browser")}
      about={t(
        "Actions on this page are real. Use sample data and stop before submitting anything. Only the types of steps go into your lesson.",
      )}
      onOpenChange={(open) => {
        if (!open) back();
      }}
      actions={<Button onClick={() => select(undefined)}>{t("Choose another tab")}</Button>}
    >
      <div className="h-[56dvh] min-h-72 overflow-hidden rounded-lg border border-line">
        <LiveTab id={tab} compact inChat={choose} />
      </div>
    </Dialog>
  );
}
