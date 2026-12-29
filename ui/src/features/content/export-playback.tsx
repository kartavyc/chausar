import { CircleCheck, Play, Pause } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Asset, Cue, Render } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Spinner } from "@/kit";
import { useCan } from "@/shell/role";
import { Player, useAssetFile } from "./assets";
import { TOPICS } from "./common";
import { matchesSidecar, reviewLines } from "./review-lines";
import { Moments, Wording } from "./review-moments";
import type { Timeline } from "./video-time";
import { stamp } from "./word-sequence";

export type VideoInfo = {
  captions_asset_id?: string;
  file_stem?: string;
  file_duration_ms?: number;
  width?: number;
  height?: number;
};

/** Playback uses the completed asset, never reconstructed project frames. */
export function ExportPlayback({ r, asset, info }: { r: Render; asset: Asset; info: VideoInfo | null }) {
  const sidecar = info?.captions_asset_id;
  const can = useCan();
  const project = useOp(
    "content.project_get",
    { id: r.project_id, version: r.project_version },
    { enabled: can("content.project_get"), topics: TOPICS },
  );
  const p = project.data;
  const tl =
    can("content.project_get") &&
    !project.error &&
    p?.kind === "video" &&
    p.id === r.project_id &&
    p.version === r.project_version
      ? (p.body as Timeline)
      : undefined;
  const lines = useMemo(() => (tl ? reviewLines(tl, new Map()) : []), [tl]);
  const player = useRef<HTMLVideoElement>(null);
  const [total, duration] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [failed, setFailed] = useState(false);
  const [at, move] = useState(0);
  useEffect(() => {
    const video = player.current;
    if (!video || !total) return;
    const tick = () => move(Math.min(total - 1, Math.round(video.currentTime * 1000)));
    const sync = () => {
      setPlaying(!video.paused);
      if (!video.paused) setFailed(false);
    };
    sync();
    video.addEventListener("play", sync);
    video.addEventListener("pause", sync);
    video.addEventListener("timeupdate", tick);
    video.addEventListener("seeked", tick);
    return () => {
      video.removeEventListener("play", sync);
      video.removeEventListener("pause", sync);
      video.removeEventListener("timeupdate", tick);
      video.removeEventListener("seeked", tick);
    };
  }, [total]);
  function seek(ms: number) {
    const video = player.current;
    if (!video) return;
    video.pause();
    video.currentTime = ms / 1000;
    move(ms);
  }
  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex min-w-0 flex-wrap items-baseline justify-between gap-x-2">
        <p className="min-w-0 flex-1 basis-40 truncate font-medium" dir="auto" title={asset.name}>
          {asset.name}
        </p>
        <span className="nums text-xs text-fg2">
          {info?.width && info.height ? (
            <>
              {info.width} × {info.height} px ·{" "}
            </>
          ) : null}
          {asset.sha256.slice(0, 12)}
        </span>
      </div>
      <div className="overflow-hidden rounded-lg bg-inner [&_video]:block [&_video]:max-h-[clamp(10rem,calc(80dvh-24rem),22rem)] narrow:[&_video]:max-h-[30dvh]">
        <Player
          asset={asset}
          videoRef={player}
          onReady={() => {
            const seconds = player.current?.duration;
            if (seconds && Number.isFinite(seconds)) duration(Math.round(seconds * 1000));
          }}
        />
      </div>
      {total > 0 && (
        <>
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 narrow:grid narrow:grid-cols-1">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Button
                size="sm"
                icon={playing ? Pause : Play}
                onClick={() => {
                  const video = player.current;
                  if (!video) return;
                  if (!video.paused) video.pause();
                  else
                    void video.play().catch((e) => {
                      if (e.name !== "AbortError") setFailed(true);
                    });
                }}
              >
                {playing ? t("Pause") : t("Play video")}
              </Button>
              <span className="nums text-xs text-fg2">
                {stamp(at)} / {stamp(total)}
              </span>
            </div>
            <Moments lines={lines} total={total} at={at} seek={seek} />
          </div>
          {failed && (
            <p role="alert">{t("Could not play the video. Try the player controls or download the MP4.")}</p>
          )}
          {tl && lines.length > 0 && (
            <section
              aria-label={t("Saved wording for version {n}", { n: r.project_version })}
              className="border-t border-line pt-2"
            >
              <Wording lines={lines} at={at} burn={!!tl.captions?.burn_in} />
            </section>
          )}
        </>
      )}
      {can("content.project_get") && project.error && (
        <ErrorNote error={project.error} onRetry={() => void project.refetch()} />
      )}
      {tl?.captions?.cues.length && !tl.captions.burn_in ? (
        sidecar ? (
          <Sidecar key={sidecar} id={sidecar} cues={tl.captions.cues} />
        ) : (
          <p role="alert">{t("No subtitle file is attached to this export.")}</p>
        )
      ) : null}
    </div>
  );
}

function Sidecar({ id, cues }: { id: string; cues: Cue[] }) {
  const file = useAssetFile();
  const [read] = useState(() => file);
  const [result, checked] = useState<{ cues: Cue[]; match: boolean }>();
  const match = result?.cues === cues ? result.match : undefined;
  useEffect(() => {
    const ctl = new AbortController();
    async function check() {
      try {
        const blob = await read(id, false, ctl.signal);
        if (blob.size > 16 * 1024 * 1024) throw new Error();
        const data = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(
          await blob.arrayBuffer(),
        );
        if (!ctl.signal.aborted) checked({ cues, match: matchesSidecar(cues, data) });
      } catch {
        if (!ctl.signal.aborted) checked({ cues, match: false });
      }
    }
    void check();
    return () => ctl.abort();
  }, [id, cues, read]);
  if (match == null) return <Spinner label={t("Checking caption times…")} />;
  return match ? (
    <div role="status" className="flex items-start gap-1.5 text-sm text-fg2">
      <CircleCheck aria-hidden size={16} className="mt-0.5 shrink-0" />
      <div>
        <p>{t("The SRT file matches the saved words and times.")}</p>
        <p>{t("Download both files to keep the captions with the video.")}</p>
      </div>
    </div>
  ) : (
    <p role="alert" className="text-sm">
      {t("Could not match the SRT file. Check it before sharing.")}
    </p>
  );
}
