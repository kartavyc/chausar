import { useEffect, useMemo, useRef, useState } from "react";
import type { Asset, Cue, Render } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Spinner } from "@/kit";
import { useCan } from "@/shell/role";
import { Player, useAssetFile } from "./assets";
import { TOPICS } from "./common";
import { matchesSidecar, reviewLines } from "./review-lines";
import { Moments, Wording } from "./review-moments";
import type { Timeline } from "./video-time";
import { stamp } from "./word-sequence";

/** Playback uses the completed asset, never reconstructed project frames. */
export function ExportPlayback({ r, asset, sidecar }: { r: Render; asset: Asset; sidecar?: string }) {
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
  const [at, move] = useState(0);
  useEffect(() => {
    const video = player.current;
    if (!video || !total) return;
    const tick = () => move(Math.min(total - 1, Math.round(video.currentTime * 1000)));
    video.addEventListener("timeupdate", tick);
    video.addEventListener("seeked", tick);
    return () => {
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
    <div className="grid min-w-0 gap-3">
      <p className="text-sm wrap-anywhere" dir="auto">
        {asset.name} · <span className="nums">{asset.sha256.slice(0, 12)}</span>
      </p>
      <div className="overflow-hidden rounded-lg bg-inner [&_video]:max-h-[35vh]">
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
          <p className="nums text-xs text-fg2">
            {stamp(at)} / {stamp(total)}
          </p>
          <Moments lines={lines} total={total} at={at} seek={seek} />
          {tl && (
            <>
              <p className="text-xs text-fg2">
                {t("Saved wording for version {n}", { n: r.project_version })}
              </p>
              <Wording lines={lines} at={at} burn={!!tl.captions?.burn_in} />
            </>
          )}
        </>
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
    <p role="status" className="text-sm text-fg2">
      {t("The SRT file matches the saved words and times.")}
    </p>
  ) : (
    <p role="alert" className="text-sm">
      {t("Could not match the SRT file. Check it before sharing.")}
    </p>
  );
}
