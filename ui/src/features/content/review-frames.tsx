import { useEffect, useId, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Asset, ContentProject, FrameImage } from "@/contracts";
import { type EngineError, opQuery, useEngine, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { cx, ErrorNote, Spinner } from "@/kit";
import { TOPICS } from "./common";
import { mediaIds } from "./video-brief";
import { finish, type Timeline, useMedia } from "./video-time";
import { reviewLines } from "./review-lines";
import { Moments, Wording, type Corrections } from "./review-moments";
import { stamp } from "./word-sequence";

function readCut(p: ContentProject, media: Map<string, Asset>) {
  const tl = p.body as Timeline;
  const clips = tl.tracks.flatMap((track) => track.clips);
  const lines = reviewLines(tl, media);
  const total = Math.max(1, ...clips.map((c) => finish(c, media)), ...lines.map((q) => q.end_ms));
  return { p, tl, lines, total };
}
type Cut = ReturnType<typeof readCut>;

type Choice = { selected: number; choose: (version: number) => void; busy: boolean };

export function Frames({
  p,
  previous,
  preset,
  edit,
  choice,
}: {
  p: ContentProject;
  previous?: ContentProject;
  preset?: string;
  edit?: Corrections;
  choice?: Choice;
}) {
  const group = useId();
  const media = useMedia([...mediaIds(p), ...(previous ? mediaIds(previous) : [])]);
  const after = readCut(p, media);
  const before = previous ? readCut(previous, media) : undefined;
  const total = Math.max(after.total, before?.total ?? 0);
  const [cursor, seek] = useState(0);
  const at = Math.min(cursor, total - 1);
  const lines = before
    ? [...after.lines, ...before.lines].sort((a, b) => a.start_ms - b.start_ms)
    : after.lines;
  const cuts = before ? [before, after] : [after];
  const time = stamp(at) + " / " + stamp(total);
  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-1 narrow:grid narrow:grid-cols-1">
        <label className="flex min-w-0 flex-1 basis-56 items-center gap-2 text-xs text-fg2 nums">
          <input
            aria-label={t("Moment")}
            aria-valuetext={time}
            type="range"
            className="h-7 w-0 min-w-0 flex-1 accent-current"
            min={0}
            max={total - 1}
            step={1}
            value={at}
            onChange={(e) => seek(e.currentTarget.valueAsNumber)}
          />
          <span>{time}</span>
        </label>
        <Moments lines={lines} total={total} at={at} seek={seek} />
      </div>
      <div className={before ? "grid min-w-0 grid-cols-2 items-start gap-3 narrow:gap-2" : "min-w-0"}>
        {cuts.map((cut) => (
          <Frame
            key={cut.p.version}
            cut={cut}
            at={at}
            preset={preset}
            media={media}
            paired={!!before}
            group={group}
            choice={before ? choice : undefined}
            edit={cut === after ? edit : undefined}
          />
        ))}
      </div>
    </div>
  );
}

function Frame({
  cut,
  at,
  preset,
  media,
  paired,
  group,
  choice,
  edit,
}: {
  cut: Cut;
  at: number;
  preset?: string;
  media: Map<string, Asset>;
  paired: boolean;
  group: string;
  choice?: Choice;
  edit?: Corrections;
}) {
  const { p, tl, lines, total } = cut;
  const [settled, set] = useState(at);
  useEffect(() => {
    const timer = setTimeout(() => set(at), 150);
    return () => clearTimeout(timer);
  }, [at]);
  const ended = at >= total;
  // Full-size PNGs can be several megabytes each. Drop scrubbed frames on seek.
  const proof = useQuery<FrameImage, EngineError>({
    ...opQuery(
      useEngine(),
      useWorkspace().id,
      "content.frame",
      { project_id: p.id, version: p.version, preset, at_ms: settled },
      TOPICS,
    ),
    enabled: !ended && at === settled,
    gcTime: 0,
  });
  const frame = !ended && at === settled && !proof.error ? proof.data : undefined;
  const sources = tl.tracks
    .filter((tr) => tr.kind === "video" || tr.kind === "overlay")
    .flatMap((tr) => tr.clips)
    .flatMap((clip) => {
      if (!clip.asset_id || (clip.start_ms ?? 0) > at || finish(clip, media) <= at) return [];
      return media.get(clip.asset_id)?.name ?? [];
    });
  const version = t("Version {n}", { n: p.version });
  return (
    <section aria-label={version} className="grid min-w-0 gap-1.5">
      {paired && (
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-1 text-xs text-fg2 nums">
          {choice ? (
            <label className="flex min-h-7 cursor-pointer items-center gap-1.5 font-medium text-fg touch:min-h-9">
              <input
                name={group}
                type="radio"
                className="size-4 accent-current"
                aria-label={t("Export version {n}", { n: p.version })}
                checked={choice.selected === p.version}
                disabled={choice.busy}
                onChange={() => choice.choose(p.version)}
              />
              {version}
            </label>
          ) : (
            <strong className="text-fg">{version}</strong>
          )}
          <span>{stamp(total)}</span>
        </div>
      )}
      <div
        className={cx(
          "flex h-[clamp(9rem,calc(80dvh-25rem),22rem)] items-center justify-center overflow-auto rounded-lg bg-inner",
          paired
            ? "narrow:h-[clamp(7rem,calc(100dvh-41rem),15rem)]"
            : "narrow:h-[clamp(9rem,calc(100dvh-34rem),18rem)]",
        )}
      >
        {ended ? (
          <p className="text-sm text-fg2">{t("End of cut")}</p>
        ) : frame ? (
          <img
            className="size-full object-contain"
            alt={t("Version {n}", { n: p.version }) + " · " + t("The video at {at}", { at: stamp(at) })}
            src={"data:image/png;base64," + frame.png_base64}
          />
        ) : at === settled && proof.error ? (
          <ErrorNote error={proof.error} onRetry={() => void proof.refetch()} />
        ) : (
          <Spinner label={t("Preparing playback")} />
        )}
      </div>
      <div className="flex min-h-4 min-w-0 items-baseline justify-between gap-x-2 text-xs text-fg2 nums">
        <span className="truncate" dir="auto" title={sources.join(" · ")}>
          {sources.join(" · ")}
        </span>
        {frame && (
          <span className={paired ? "shrink-0 narrow:hidden" : "shrink-0"}>
            {frame.width} × {frame.height} px
          </span>
        )}
      </div>
      {!ended && <Wording lines={lines} at={at} burn={!!tl.captions?.burn_in} edit={edit} />}
    </section>
  );
}
