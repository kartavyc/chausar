/** Review a particular version and size without restoring it or queuing a file. */
import { useEffect, useState } from "react";
import type { ContentProject, FrameImage, Render } from "@/contracts";
import { asError, useAction, useCall, useOp, useSignal, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, Spinner, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Download, Player } from "./assets";
import { TOPICS } from "./common";
import { finish, type Timeline, useMedia } from "./video-time";
import { stamp } from "./word-sequence";

export function ExportReview({
  id,
  version,
  preset,
  historical = false,
}: {
  id: string;
  version: number;
  preset?: string;
  historical?: boolean;
}) {
  const [open, set] = useState(false);
  const can = useCan();
  if (!can("content.frame") || !can("content.project_get")) return null;
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => set(true)}>
        {historical ? t("Preview version {n}", { n: version }) : t("Check framing")}
      </Button>
      {open && <Review id={id} version={version} preset={preset} close={() => set(false)} />}
    </>
  );
}

function Review({
  id,
  version,
  preset,
  close,
}: {
  id: string;
  version: number;
  preset?: string;
  close: () => void;
}) {
  const can = useCan();
  const project = useOp("content.project_get", { id, version }, { topics: TOPICS });
  const render = useAction("content.render", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Making the file"), tone: "done" });
      close();
    },
  });
  return (
    <Dialog
      open
      title={t("Version {n}", { n: version })}
      onOpenChange={(open) => !open && !render.isPending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={render.isPending} onClick={close}>
            {t("Close")}
          </Button>
          {can("content.render") && project.data && !project.error && (
            <Button
              kind="primary"
              busy={render.isPending}
              onClick={() => render.mutate({ project_id: id, version, preset, format: "mp4" })}
            >
              {t("Export version {n}", { n: version })}
            </Button>
          )}
        </>
      }
    >
      <Load query={project}>{(p) => <Frames p={p} preset={preset} />}</Load>
      {render.error && <ErrorNote error={render.error} />}
    </Dialog>
  );
}

function Frames({ p, preset }: { p: ContentProject; preset?: string }) {
  const tl = p.body as Timeline;
  const clips = tl.tracks.flatMap((track) => track.clips);
  const media = useMedia(clips.flatMap((c) => (c.asset_id ? [c.asset_id] : [])));
  const cues = tl.captions?.cues ?? [];
  const total = Math.max(1, ...clips.map((c) => finish(c, media)), ...cues.map((q) => q.end_ms));
  const [cursor, seek] = useState(0);
  const at = Math.min(cursor, total - 1);
  const [result, set] = useState<{ at: number; frame?: FrameImage; error?: unknown }>();
  const call = useCall();
  useEffect(() => {
    const ctl = new AbortController();
    const timer = setTimeout(() => {
      call("content.frame", { project_id: p.id, version: p.version, preset, at_ms: at }, ctl.signal).then(
        (frame) => !ctl.signal.aborted && set({ at, frame }),
        (error) => !ctl.signal.aborted && set({ at, error }),
      );
    }, 150);
    return () => {
      clearTimeout(timer);
      ctl.abort();
    };
  }, [call, p.id, p.version, preset, at]);
  const current = result?.at === at ? result : undefined;
  const frame = current?.frame;
  const cue = cues.find((q) => q.start_ms <= at && at < q.end_ms);
  return (
    <div className="grid min-w-0 gap-3">
      <p className="truncate text-sm font-medium">{p.title}</p>
      <div className="flex h-[42vh] items-center justify-center rounded-lg bg-inner">
        {frame ? (
          <img
            className="size-full object-contain"
            alt={t("The video at {at}", { at: stamp(at) })}
            src={"data:image/png;base64," + frame.png_base64}
          />
        ) : current?.error != null ? (
          <ErrorNote error={asError(current.error)} />
        ) : (
          <Spinner label={t("Preparing playback")} />
        )}
      </div>
      <div className="flex flex-wrap justify-between gap-1 text-sm nums">
        <span>
          {stamp(at)} / {stamp(total)}
        </span>
        {frame && (
          <span>
            {frame.width} × {frame.height} px
          </span>
        )}
      </div>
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
      {!!cues.length && (
        <p className="text-sm whitespace-pre-wrap wrap-anywhere">
          {tl.captions?.burn_in ? t("On video") : t("Separate SRT")} · {cue?.text ?? t("No caption here")}
        </p>
      )}
    </div>
  );
}

export function RenderProgress({ r }: { r: Render }) {
  const ws = useWorkspace().id;
  const [pct, set] = useState(r.progress);
  useSignal(r.id, (s) => {
    if (s.workspace_id !== ws || s.kind !== "progress") return;
    const value = (s.data as { progress?: number })?.progress;
    if (typeof value === "number" && value >= 0 && value <= 100) set(value);
  });
  return <span className="nums">{Math.max(r.progress, pct)}%</span>;
}

export function VideoFiles({ r }: { r: Render }) {
  const can = useCan();
  const [open, set] = useState(false);
  const id = r.asset_id!;
  const q = useOp("content.asset_get", { id }, { topics: TOPICS, enabled: open });
  const info = r.info as {
    captions_asset_id?: string;
    file_stem?: string;
    file_duration_ms?: number;
    width?: number;
    height?: number;
  } | null;
  if (!can("content.asset_link")) return null;
  // Several exports can reuse identical subtitle bytes in the library.
  // Keep matching filenames for the pair selected by the editor.
  const stem = info?.file_stem?.replace(/[\\/:*?"<>|]/g, "_");
  return (
    <div className="flex flex-wrap items-center gap-1">
      {info?.file_duration_ms && (
        <span className="text-xs nums text-fg2">
          {info.width} × {info.height} px · {stamp(info.file_duration_ms)}
        </span>
      )}
      {can("content.asset_get") && (
        <Button size="sm" kind="ghost" onClick={() => set(true)}>
          {t("Watch video")}
        </Button>
      )}
      <Download id={id} name={stem ? stem + ".mp4" : undefined} label={t("Download MP4")} />
      {info?.captions_asset_id && (
        <Download
          id={info.captions_asset_id}
          name={stem ? stem + ".srt" : undefined}
          label={t("Download SRT")}
        />
      )}
      {open && (
        <Dialog open title={t("Version {n}", { n: r.project_version })} onOpenChange={set}>
          <Load query={q}>{({ asset }) => <Player key={asset.id} asset={asset} />}</Load>
        </Dialog>
      )}
    </div>
  );
}
