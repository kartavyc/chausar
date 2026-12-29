/** Review a particular version and size without restoring it or queuing a file. */
import { Columns2, Play } from "lucide-react";
import { useRef, useState, type RefObject } from "react";
import type { Render } from "@/contracts";
import { useAction, useOp, useSignal, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Load, Spinner, StateLabel } from "@/kit";
import { useCan } from "@/shell/role";
import { Download } from "./assets";
import { TOPICS } from "./common";
import { ExportPlayback, type VideoInfo } from "./export-playback";
import { Frames } from "./review-frames";
import type { Corrections } from "./review-moments";
import { rightsHi } from "./rights-hi";
import { renderWords } from "./words";
import { stamp } from "./word-sequence";

type ReviewProps = {
  id: string;
  version: number;
  preset?: string;
  historical?: boolean;
  editor?: Corrections & { pause: () => void };
};

export function ExportReview(props: ReviewProps) {
  const review = useExportReview(props);
  return (
    <>
      {review.trigger}
      {review.dialog}
    </>
  );
}

// The editor remounts its draft player on every save. Keep the dialog and
// selected version in the session, with just the trigger inside the player.
export function useExportReview({ id, version, preset, historical, editor }: ReviewProps) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, set] = useState<number>();
  const can = useCan();
  if (!can("content.frame") || !can("content.project_get")) return { trigger: null, dialog: null };
  return {
    trigger: (
      <Button
        ref={trigger}
        size="sm"
        kind={editor ? "plain" : "ghost"}
        onClick={() => {
          editor?.pause();
          set(version);
        }}
      >
        {editor
          ? t("Review cut")
          : historical
            ? t("Preview version {n}", { n: version })
            : t("Check framing")}
      </Button>
    ),
    dialog: open != null && (
      <Review
        returnTo={trigger}
        id={id}
        version={open}
        changed={open !== version}
        preset={preset}
        edit={
          !editor || open !== version
            ? undefined
            : {
                caption:
                  editor.caption &&
                  ((index) => {
                    set(undefined);
                    editor.caption?.(index);
                  }),
                title:
                  editor.title &&
                  ((line) => {
                    set(undefined);
                    editor.title?.(line);
                  }),
              }
        }
        close={() => set(undefined)}
      />
    ),
  };
}

function Review({
  returnTo,
  id,
  version,
  changed,
  preset,
  edit,
  close,
}: {
  id: string;
  version: number;
  changed: boolean;
  returnTo: RefObject<HTMLButtonElement | null>;
  preset?: string;
  edit?: Corrections;
  close: () => void;
}) {
  const can = useCan();
  const project = useOp("content.project_get", { id, version }, { topics: TOPICS });
  const [compare, toggle] = useState(false);
  const [selected, choose] = useState(version);
  const render = useAction("content.render", { quiet: true });
  const prior = useOp(
    "content.project_get",
    { id, version: version - 1 },
    {
      enabled: compare && !render.data,
      topics: TOPICS,
    },
  );
  const previous =
    compare &&
    !prior.error &&
    prior.data?.id === id &&
    prior.data.version === version - 1 &&
    prior.data.kind === "video"
      ? prior.data
      : undefined;
  const canExport = can("content.render");
  const canTrack = can("content.render_get") && can("content.asset_link");
  const result = useOp(
    "content.render_get",
    { id: render.data?.id ?? "" },
    {
      enabled: !!render.data && canTrack,
      topics: TOPICS,
    },
  );
  const ready =
    canTrack && render.data && !result.error && result.data?.state === "done" && result.data.asset_id
      ? result.data
      : undefined;
  const viewing = render.data?.project_version ?? version;
  return (
    <Dialog
      open
      returnTo={returnTo}
      width="lg"
      title={
        previous && !render.data
          ? canExport
            ? t("Choose a version to export")
            : t("Compare versions")
          : t("Version {n}", { n: viewing })
      }
      onOpenChange={(open) => !open && !render.isPending && close()}
      actions={
        <>
          {!render.data && canExport && (
            <p className="mr-auto min-w-0 flex-1 basis-60 self-center text-xs text-fg2 narrow:basis-full">
              {t("Export saves an MP4 to your library. It does not approve or publish the video.")}
            </p>
          )}
          <Button
            kind="ghost"
            className={ready ? "mr-auto" : undefined}
            disabled={render.isPending}
            onClick={close}
          >
            {t("Close")}
          </Button>
          {ready && <Downloads r={ready} inDialog />}
          {!render.data && canExport && project.data && !project.error && (
            <Button
              kind="primary"
              busy={render.isPending}
              disabled={selected !== version && selected !== previous?.version}
              onClick={() => render.mutate({ project_id: id, version: selected, preset, format: "mp4" })}
            >
              {t("Export version {n}", { n: selected })}
            </Button>
          )}
        </>
      }
    >
      {render.data ? (
        !canTrack ? (
          <p role="status">{t("Making the file")}</p>
        ) : result.error ? (
          <ErrorNote error={result.error} onRetry={() => void result.refetch()} />
        ) : (
          <Load query={result}>{(r) => (ready ? <Playback r={ready} /> : <Progress r={r} />)}</Load>
        )
      ) : project.error ? (
        <ErrorNote error={project.error} onRetry={() => void project.refetch()} />
      ) : (
        <Load query={project}>
          {(p) => (
            <div className="grid min-w-0 gap-2">
              <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
                <p dir="auto" className="min-w-0 flex-1 truncate font-medium" title={p.title}>
                  {p.title}
                </p>
                {version > 1 && (
                  <Button
                    size="sm"
                    icon={Columns2}
                    aria-pressed={compare}
                    disabled={render.isPending}
                    onClick={() => {
                      choose(version);
                      toggle(!compare);
                    }}
                  >
                    {compare
                      ? t("Show only version {n}", { n: version })
                      : t("Compare with version {n}", { n: version - 1 })}
                  </Button>
                )}
              </div>
              {changed && (
                <p role="status">{t("A newer version is available. Reopen the review to edit it.")}</p>
              )}
              {compare && prior.error && (
                <ErrorNote error={prior.error} onRetry={() => void prior.refetch()} />
              )}
              {compare && prior.isPending && <Spinner label={t("Preparing playback")} />}
              <Frames
                p={p}
                previous={previous}
                preset={preset}
                edit={render.isPending || selected !== version ? undefined : edit}
                choice={canExport ? { selected, choose, busy: render.isPending } : undefined}
              />
            </div>
          )}
        </Load>
      )}
      {render.error && <ErrorNote error={render.error} />}
    </Dialog>
  );
}

function Progress({ r }: { r: Render }) {
  return (
    <div role="status" className="flex flex-wrap items-center gap-2 text-sm">
      <StateLabel state={r.state} words={renderWords} />
      {r.state === "rendering" && <RenderProgress r={r} />}
      {r.error && <p className="wrap-anywhere">{language() === "hi" ? rightsHi(said(r.error)) : r.error}</p>}
      <p>{t("You can close this window. Find this export under Files made from it.")}</p>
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

function fileInfo(r: Render) {
  return r.info as VideoInfo | null;
}

function Downloads({ r, inDialog = false }: { r: Render; inDialog?: boolean }) {
  const id = r.asset_id!;
  const info = fileInfo(r);
  // Several exports can reuse identical subtitle bytes in the library.
  // Keep matching filenames for the pair selected by the editor.
  const stem = info?.file_stem?.replace(/[\\/:*?"<>|]/g, "_");
  return (
    <div className={inDialog ? "contents" : "flex min-w-0 flex-wrap items-center gap-2"}>
      {!inDialog && info?.file_duration_ms && (
        <span className="text-xs nums text-fg2">
          {info.width} × {info.height} px · {stamp(info.file_duration_ms)}
        </span>
      )}
      <Download id={id} name={stem ? stem + ".mp4" : undefined} label={t("Download MP4")} />
      {info?.captions_asset_id && (
        <Download
          id={info.captions_asset_id}
          name={stem ? stem + ".srt" : undefined}
          label={t("Download SRT")}
        />
      )}
    </div>
  );
}

function Playback({ r }: { r: Render }) {
  const can = useCan();
  const q = useOp(
    "content.asset_get",
    { id: r.asset_id! },
    {
      topics: TOPICS,
      enabled: can("content.asset_get"),
    },
  );
  if (!can("content.asset_get")) return <StateLabel state={r.state} words={renderWords} />;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <Load query={q}>
      {({ asset }) => <ExportPlayback key={asset.id} r={r} asset={asset} info={fileInfo(r)} />}
    </Load>
  );
}

export function VideoFiles({
  r,
  mode = "row",
  pause,
}: {
  r: Render;
  mode?: "row" | "latest";
  pause?: () => void;
}) {
  const can = useCan();
  const [open, set] = useState(false);
  if (!can("content.asset_link")) return null;
  const latest = mode === "latest";
  return (
    <div className="flex flex-wrap items-center gap-1">
      {can("content.asset_get") && (
        <Button
          size="sm"
          kind={latest ? "plain" : "ghost"}
          icon={latest ? Play : undefined}
          onClick={() => {
            pause?.();
            set(true);
          }}
        >
          {latest ? t("Play exported video") : t("Watch video")}
        </Button>
      )}
      {!latest && <Downloads r={r} />}
      {open && (
        <Dialog
          open
          title={t("Version {n}", { n: r.project_version })}
          onOpenChange={set}
          actions={<Downloads r={r} inDialog />}
          width="lg"
        >
          <Playback r={r} />
        </Dialog>
      )}
    </div>
  );
}
