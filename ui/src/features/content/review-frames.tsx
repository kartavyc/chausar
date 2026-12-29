import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Asset, ContentProject, FrameImage } from "@/contracts";
import { type EngineError, opQuery, useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Spinner } from "@/kit";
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

export function Frames({
  p,
  preset,
  edit,
  busy,
}: {
  p: ContentProject;
  preset?: string;
  edit?: Corrections;
  busy: boolean;
}) {
  const [compare, toggle] = useState(false);
  const prior = useOp(
    "content.project_get",
    { id: p.id, version: p.version - 1 },
    { enabled: compare, topics: TOPICS },
  );
  const previous =
    compare &&
    !prior.error &&
    prior.data?.id === p.id &&
    prior.data.version === p.version - 1 &&
    prior.data.kind === "video"
      ? prior.data
      : undefined;
  const media = useMedia([...mediaIds(p), ...(previous ? mediaIds(previous) : [])]);
  const after = readCut(p, media);
  const before = previous ? readCut(previous, media) : undefined;
  const total = Math.max(after.total, before?.total ?? 0);
  const [cursor, seek] = useState(0);
  const at = Math.min(cursor, total - 1);
  const lines = before
    ? [...after.lines, ...before.lines].sort((a, b) => a.start_ms - b.start_ms)
    : after.lines;
  return (
    <div className="grid min-w-0 gap-3">
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
        <p dir="auto" className="min-w-0 flex-1 basis-36 truncate font-medium" title={p.title}>
          {p.title}
        </p>
        {p.version > 1 && (
          <Button
            size="sm"
            aria-pressed={compare}
            onClick={() => {
              seek(Math.min(at, after.total - 1));
              toggle(!compare);
            }}
          >
            {compare ? t("Show one version") : t("Compare with version {n}", { n: p.version - 1 })}
          </Button>
        )}
      </div>
      {compare && prior.error && <ErrorNote error={prior.error} onRetry={() => void prior.refetch()} />}
      {compare && prior.isPending && <Spinner label={t("Preparing playback")} />}
      <div className={before ? "grid min-w-0 grid-cols-2 items-start gap-3" : "min-w-0"}>
        {before && <Frame key={before.p.version} cut={before} at={at} preset={preset} media={media} paired />}
        <Frame
          key={p.version}
          cut={after}
          at={at}
          preset={preset}
          media={media}
          paired={!!before}
          edit={busy ? undefined : edit}
        />
      </div>
      <Field label={t("Moment")} hint={stamp(at) + " / " + stamp(total)}>
        <input
          aria-label={t("Moment")}
          aria-valuetext={stamp(at)}
          type="range"
          className="w-full accent-current"
          min={0}
          max={total - 1}
          step={1}
          value={at}
          onChange={(e) => seek(e.currentTarget.valueAsNumber)}
        />
      </Field>
      <Moments lines={lines} total={total} at={at} seek={seek} />
    </div>
  );
}

function Frame({
  cut,
  at,
  preset,
  media,
  paired,
  edit,
}: {
  cut: Cut;
  at: number;
  preset?: string;
  media: Map<string, Asset>;
  paired: boolean;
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
  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex min-w-0 flex-wrap items-baseline justify-between gap-x-2 text-xs text-fg2 nums">
        {paired && <strong className="text-fg">{t("Version {n}", { n: p.version })}</strong>}
        {frame && (
          <span className={paired ? "narrow:hidden" : undefined}>
            {frame.width} × {frame.height} px
          </span>
        )}
        {paired && <span>{stamp(total)}</span>}
      </div>
      <div className="flex h-[clamp(10rem,30vh,22rem)] items-center justify-center overflow-auto rounded-lg bg-inner">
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
      {!!sources.length && (
        <p className="truncate text-xs text-fg2" dir="auto" title={sources.join(" · ")}>
          {sources.join(" · ")}
        </p>
      )}
      {!ended && <Wording lines={lines} at={at} burn={!!tl.captions?.burn_in} edit={edit} />}
    </div>
  );
}
