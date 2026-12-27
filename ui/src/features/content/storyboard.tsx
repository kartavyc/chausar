import { SpokenText } from "@/features/chat/spoken-text";
/**
 * A campaign's storyboard, one shot at a time: what it shows, the words on screen, its picture and
 * how long it lasts. A change is saved as a new version of the campaign, without drafting the
 * whole plan again.
 */
import { useState } from "react";
import type { ContentProject } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Section, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Pick, ThumbOf } from "./common";

export type Shot = {
  id: string;
  description: string;
  text?: string | null;
  asset_id?: string | null;
  seconds?: number | null;
};

export function Storyboard({ p, shots }: { p: ContentProject; shots: Shot[] }) {
  const can = useCan();
  const [open, setOpen] = useState<Shot | null>(null);
  const may = can("content.project_save");
  return (
    <Section title={t("Storyboard")}>
      <ol className="flex flex-col gap-3">
        {shots.map((s, n) => (
          <li key={s.id} className="flex items-start gap-3">
            {s.asset_id ? (
              <ThumbOf id={s.asset_id} small />
            ) : (
              <div className="size-10 shrink-0 rounded-md bg-inner" />
            )}
            <div className="min-w-0 flex-1 text-sm">
              <p>
                <span className="nums text-mute">{n + 1}. </span>
                {s.description}
              </p>
              {s.text && <p className="text-fg2">{t("On screen: {text}", { text: s.text })}</p>}
              {s.seconds ? <p className="nums text-mute">{t("{n} seconds", { n: s.seconds })}</p> : null}
            </div>
            {may && (
              <Button
                size="sm"
                kind="ghost"
                aria-label={t("Change shot {n}", { n: n + 1 })}
                onClick={() => setOpen(s)}
              >
                {t("Change")}
              </Button>
            )}
          </li>
        ))}
      </ol>
      <p className="mt-3 text-sm text-mute">
        {t("Videos already made keep their shots. To use a changed shot there, change the video itself.")}
      </p>
      {open && (
        <ShotForm
          p={p}
          shot={open}
          n={shots.findIndex((x) => x.id === open.id) + 1}
          onClose={() => setOpen(null)}
        />
      )}
    </Section>
  );
}

function ShotForm({
  p,
  shot,
  n,
  onClose,
}: {
  p: ContentProject;
  shot: Shot;
  n: number;
  onClose: () => void;
}) {
  const [description, setDescription] = useState(shot.description);
  const [text, setText] = useState(shot.text ?? "");
  const [seconds, setSeconds] = useState(shot.seconds ? String(shot.seconds) : "");
  const [picture, setPicture] = useState<string[]>(shot.asset_id ? [shot.asset_id] : []);
  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Saved as a new version"), tone: "done" });
      onClose();
    },
  });
  const secs = Number(seconds);
  const why = !description.trim()
    ? t("Say what the shot shows first")
    : seconds !== "" && !(secs > 0 && secs <= 60) && t("Seconds must be between 1 and 60");
  const [base] = useState(p);
  const body = (base.body ?? {}) as { storyboard?: Shot[] };
  const next: Shot = {
    ...shot,
    description: description.trim(),
    text: text.trim() || null,
    asset_id: picture[0] ?? null,
    seconds: seconds === "" ? null : secs,
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Shot {n}", { n })}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={why}
            onClick={() =>
              save.mutate({
                id: base.id,
                version: base.version,
                body: {
                  ...body,
                  storyboard: (body.storyboard ?? []).map((x) => (x.id === shot.id ? next : x)),
                },
                note: t("Shot {n} changed", { n }),
              })
            }
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("What it shows")}>
          <SpokenText value={description} write={setDescription} />
        </Field>
        <Field label={t("Words on screen")}>
          <SpokenText single value={text} write={setText} />
        </Field>
        <Field label={t("Seconds")}>
          <Input
            type="number"
            min={1}
            max={60}
            value={seconds}
            onChange={(e) => setSeconds(e.target.value)}
          />
        </Field>
        <Pick one label={t("Picture")} chosen={picture} onChange={setPicture} />
        <Pick one kind="video" label={t("Video")} chosen={picture} onChange={setPicture} />
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
