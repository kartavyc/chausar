/** One unsaved layer or photo move. Only a current, rendered edit can be applied. */
import { Copy, ImagePlus, Move, Type } from "lucide-react";
import { useEffect, useState } from "react";
import type { Asset, Clip, ContentProject, FrameAt } from "@/contracts";
import { asError, useAction, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Spinner, confirm } from "@/kit";
import { LogoControls, PhotoControls, TitleControls, titleStyle } from "./video-style";
import { type Edit, type Timeline, type Track, finish, secs, useMedia } from "./video-time";

type Kind = "text" | "overlay" | "video";
export type Effect = {
  scope: string;
  key: string;
  kind: Kind;
  at: number;
  track?: Track;
  source?: Clip;
  duplicate?: boolean;
  opening?: boolean;
};
export function EffectTools({
  tl,
  media,
  at,
  chosen,
  open,
}: {
  tl: Timeline;
  media: Map<string, Asset>;
  at: number;
  chosen?: Clip;
  open: (kind: Kind, track?: Track, source?: Clip, duplicate?: boolean) => void;
}) {
  const selected = chosen && tl.tracks.find((tr) => tr.clips.includes(chosen));
  const layer = selected?.kind === "text" || selected?.kind === "overlay" ? selected.kind : null;
  const pictures = tl.tracks.filter((tr) => tr.kind === "video").flatMap((tr) => tr.clips);
  const photo =
    selected?.kind === "video"
      ? chosen
      : pictures.findLast((c) => (c.start_ms ?? 0) <= at && at < finish(c, media));
  return (
    <div className="flex flex-wrap gap-2 border-t border-line pt-3">
      {layer && chosen?.id && (
        <>
          <Button
            size="sm"
            kind="primary"
            icon={layer === "text" ? Type : ImagePlus}
            onClick={() => open(layer, selected, chosen)}
          >
            {layer === "text" ? t("Edit title card") : t("Edit logo")}
          </Button>
          <Button size="sm" icon={Copy} onClick={() => open(layer, selected, chosen, true)}>
            {t("Duplicate layer")}
          </Button>
        </>
      )}
      {photo?.id && media.get(photo.asset_id ?? "")?.kind === "image" && (
        <Button
          size="sm"
          icon={Move}
          onClick={() =>
            open(
              "video",
              tl.tracks.find((tr) => tr.clips.includes(photo)),
              photo,
            )
          }
        >
          {t("Photo motion")}
        </Button>
      )}
      <Button size="sm" icon={Type} onClick={() => open("text")}>
        {t("Add title card")}
      </Button>
      <Button size="sm" icon={ImagePlus} onClick={() => open("overlay")}>
        {t("Add logo")}
      </Button>
    </div>
  );
}

function initial(effect: Effect, total: number): Clip {
  const { source, duplicate, at, kind } = effect;
  if (source && !duplicate) return source;
  const cursor = source ? (source.start_ms ?? 0) + (source.duration_ms ?? 3000) : at;
  const duration = Math.min(total, source?.duration_ms ?? (kind === "text" ? 3000 : total));
  const start = cursor >= total - 100 ? Math.max(0, total - duration) : cursor;
  return {
    ...(source ??
      (kind === "text"
        ? { text: "", style: titleStyle, rect: { x: 0.07, y: effect.opening ? 0.1 : 0.69, w: 0.86, h: 0.2 } }
        : {})),
    id: crypto.randomUUID(),
    start_ms: start,
    duration_ms: Math.min(duration, total - start),
  };
}

export function useProof(request: FrameAt | null) {
  const call = useCall();
  const key = request ? JSON.stringify(request) : "";
  const [proof, show] = useState<{ key: string; image?: string; error?: unknown }>();
  useEffect(() => {
    if (!key) return;
    const ctl = new AbortController();
    const timer = setTimeout(() => {
      call("content.frame", JSON.parse(key), ctl.signal).then(
        (frame) => {
          if (ctl.signal.aborted) return;
          if (!frame.proposed) show({ key, error: new Error(t("Update Chausar to preview edits.")) });
          else show({ key, image: "data:image/png;base64," + frame.png_base64 });
        },
        (error) => {
          if (!ctl.signal.aborted) show({ key, error });
        },
      );
    }, 260);
    return () => {
      clearTimeout(timer);
      ctl.abort();
    };
  }, [call, key]);
  return proof?.key === key ? proof : undefined;
}

export function EffectEditor({
  p,
  total,
  effect,
  stale,
  close,
  saved,
}: {
  p: ContentProject;
  total: number;
  effect: Effect;
  stale: boolean;
  close: () => void;
  saved: (id: string, at: number, result: ContentProject, fromVersion: number) => void;
}) {
  const tl = p.body as Timeline;
  const { kind, source, track, duplicate } = effect;
  const replace = !!source && !duplicate;
  const [original] = useState(() => initial(effect, total));
  const [c, set] = useState(original);
  const [start, setStart] = useState(() => String((c.start_ms ?? 0) / 1000));
  const [duration, setDuration] = useState(() => String((c.duration_ms ?? 5000) / 1000));
  const [position, scrub] = useState(() =>
    kind === "video" && c.transition ? Math.floor(c.transition.ms / 2) : 0,
  );
  const from = Math.round(Number(start) * 1000);
  const span = Math.round(Number(duration) * 1000);
  const offset = Math.max(0, Math.min(position, span - 1));
  const at = from + offset;
  const photo = kind === "video";
  let candidate = photo ? c : { ...c, start_ms: from, duration_ms: span };
  const logo = useMedia(kind === "overlay" && c.asset_id ? [c.asset_id] : []).get(c.asset_id ?? "");
  // Anchor the visible image rather than a padded square when switching artwork.
  if (
    logo?.width &&
    logo.height &&
    candidate.rect &&
    (!source || source.asset_id !== c.asset_id || source.rect !== c.rect)
  ) {
    const box = candidate.rect;
    const aspect = (logo.width * tl.height) / (logo.height * tl.width);
    const h = Math.min(0.44, box.w / aspect);
    const w = Math.min(box.w, h * aspect);
    candidate = {
      ...candidate,
      rect: { x: box.x < 0.1 ? 0.05 : 0.95 - w, y: box.y < 0.1 ? 0.05 : 0.95 - h, w, h },
    };
  }
  const id = c.id!;
  const edits: Edit[] = [];
  if (replace) edits.push({ edit: "delete", clip_id: id, ripple: false });
  const reusable = tl.tracks.find(
    (tr) =>
      tr.kind === kind &&
      !tr.muted &&
      tr.clips.every(
        (x) => (x.start_ms ?? 0) >= from + span || (x.start_ms ?? 0) + (x.duration_ms ?? 5000) <= from,
      ),
  );
  edits.push({
    edit: "add",
    track_id: replace ? track!.id : (reusable?.id ?? "layer-" + id),
    kind,
    clip: candidate,
  });
  const timing = start !== "" && from >= 0 && span > 0 && from + span <= total;
  const missing = stale
    ? t("This draft changed. Reopen the editor to use the latest version.")
    : !timing
      ? t("Keep this layer inside the video.")
      : kind === "text" && !c.text?.trim()
        ? t("Enter your title")
        : kind === "overlay" && (!c.asset_id || !logo)
          ? t("Choose a picture first")
          : null;
  const input = { project_id: p.id, version: p.version, edits };
  const preview = useProof(missing ? null : { ...input, at_ms: at });
  const apply = useAction("content.timeline_edit", {
    quiet: true,
    onSuccess: (video, submitted) => {
      saved(id, at, video, submitted.version!);
    },
  });
  const title = photo
    ? t("Photo motion")
    : duplicate
      ? t("Duplicate layer")
      : kind === "text"
        ? replace
          ? t("Edit title card")
          : t("Add title card")
        : replace
          ? t("Edit logo")
          : t("Add logo");
  async function cancel() {
    if (apply.isPending) return;
    if (
      kind === "text" &&
      (c !== original || from !== (original.start_ms ?? 0) || span !== (original.duration_ms ?? 5000)) &&
      !(await confirm({
        title: t("Discard title changes?"),
        about: t("Your title has not been saved."),
        action: t("Discard changes"),
        danger: true,
      }))
    )
      return;
    close();
  }
  function change(patch: Partial<Clip>) {
    set((old) => ({ ...old, ...patch }));
  }
  return (
    <Dialog
      open
      width="lg"
      title={title}
      onOpenChange={(open) => {
        if (!open) void cancel();
      }}
      actions={
        <>
          <Button onClick={() => void cancel()} disabled={apply.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={apply.isPending}
            why={missing ?? (!preview?.image && t("Check the preview first"))}
            onClick={() => {
              if (preview?.image && !missing && !apply.isPending) apply.mutate(input);
            }}
          >
            {t("Apply to video")}
          </Button>
        </>
      }
    >
      <div className="grid items-start gap-5 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.25fr)]">
        <div className="flex min-w-0 flex-col gap-2 sm:sticky sm:top-0">
          <div
            className="grid h-[min(25vh,220px)] place-items-center rounded-xl border border-line bg-inner p-2 sm:h-[min(40vh,400px)]"
            aria-live="polite"
          >
            {missing ? (
              <p className="text-center text-sm text-fg2">{missing}</p>
            ) : preview?.error ? (
              <ErrorNote error={asError(preview.error)} />
            ) : preview?.image ? (
              <img
                alt={t("Preview before saving")}
                className="size-full min-h-0 object-contain"
                src={preview.image}
              />
            ) : (
              <Spinner label={t("Preparing playback")} />
            )}
          </div>
          {timing && (
            <Field label={t("Preview before saving")} hint={secs(at) + " / " + secs(total)}>
              <input
                className="w-full accent-current"
                type="range"
                aria-label={t("Preview before saving")}
                aria-valuetext={secs(at)}
                min={0}
                max={span - 1}
                step={1}
                value={offset}
                onChange={(e) => scrub(Number(e.target.value))}
              />
            </Field>
          )}
          {apply.error && <ErrorNote error={apply.error} />}
        </div>
        <div className="flex min-w-0 flex-col gap-3">
          {photo ? (
            <PhotoControls c={c} change={change} span={span} scrub={scrub} />
          ) : (
            <>
              {kind === "text" ? (
                <TitleControls c={c} change={change} />
              ) : (
                <LogoControls c={c} change={change} />
              )}
              <div className="grid grid-cols-2 gap-2 border-t border-line pt-3">
                <Field label={t("Start in seconds")}>
                  <Input
                    type="number"
                    min="0"
                    step="0.001"
                    max={total / 1000}
                    value={start}
                    onChange={(e) => setStart(e.target.value)}
                  />
                </Field>
                <Field label={t("Duration in seconds")}>
                  <Input
                    type="number"
                    min="0.001"
                    step="0.001"
                    max={total / 1000}
                    value={duration}
                    onChange={(e) => setDuration(e.target.value)}
                  />
                </Field>
              </div>
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}
