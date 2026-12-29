/** Review a particular version and size without restoring it or queuing a file. */
import { Play } from "lucide-react";
import { useState } from "react";
import type { Render } from "@/contracts";
import { useAction, useOp, useSignal, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Load, StateLabel, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Download } from "./assets";
import { TOPICS } from "./common";
import { ExportPlayback } from "./export-playback";
import { Frames } from "./review-frames";
import type { Corrections } from "./review-moments";
import { rightsHi } from "./rights-hi";
import { renderWords } from "./words";
import { stamp } from "./word-sequence";

export function ExportReview({
  id,
  version,
  preset,
  historical = false,
  editor,
}: {
  id: string;
  version: number;
  preset?: string;
  historical?: boolean;
  editor?: Corrections & { pause: () => void };
}) {
  const [open, set] = useState(false);
  const can = useCan();
  if (!can("content.frame") || !can("content.project_get")) return null;
  return (
    <>
      <Button
        size="sm"
        kind={editor ? "plain" : "ghost"}
        onClick={() => {
          editor?.pause();
          set(true);
        }}
      >
        {editor
          ? t("Review cut")
          : historical
            ? t("Preview version {n}", { n: version })
            : t("Check framing")}
      </Button>
      {open && (
        <Review
          id={id}
          version={version}
          preset={preset}
          edit={
            editor && {
              caption:
                editor.caption &&
                ((index) => {
                  set(false);
                  editor.caption?.(index);
                }),
              title:
                editor.title &&
                ((line) => {
                  set(false);
                  editor.title?.(line);
                }),
            }
          }
          close={() => set(false)}
        />
      )}
    </>
  );
}

function Review({
  id,
  version,
  preset,
  edit,
  close,
}: {
  id: string;
  version: number;
  preset?: string;
  edit?: Corrections;
  close: () => void;
}) {
  const can = useCan();
  const project = useOp("content.project_get", { id, version }, { topics: TOPICS });
  const render = useAction("content.render", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Making the file"), tone: "done" });
      if (!can("content.render_get") || !can("content.asset_link")) close();
    },
  });
  return (
    <Dialog
      open
      width="lg"
      title={t("Version {n}", { n: version })}
      onOpenChange={(open) => !open && !render.isPending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={render.isPending} onClick={close}>
            {t("Close")}
          </Button>
          {!render.data && can("content.render") && project.data && !project.error && (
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
      {render.data ? (
        <Result id={render.data.id} />
      ) : project.error ? (
        <ErrorNote error={project.error} onRetry={() => void project.refetch()} />
      ) : (
        <Load query={project}>
          {(p) => <Frames p={p} preset={preset} edit={edit} busy={render.isPending} />}
        </Load>
      )}
      {can("content.render") && (
        <p className="mt-3 text-sm text-fg2">{t("The MP4 stays in your library. Nothing is published.")}</p>
      )}
      {render.error && <ErrorNote error={render.error} />}
    </Dialog>
  );
}

function Result({ id }: { id: string }) {
  const result = useOp("content.render_get", { id }, { topics: TOPICS });
  if (result.error) return <ErrorNote error={result.error} onRetry={() => void result.refetch()} />;
  return (
    <Load query={result}>
      {(r) =>
        r.state === "done" && r.asset_id ? (
          <VideoFiles r={r} mode="inline" />
        ) : (
          <div role="status" className="flex flex-wrap items-center gap-2 text-sm">
            <StateLabel state={r.state} words={renderWords} />
            {r.state === "rendering" && <RenderProgress r={r} />}
            {r.error && (
              <p className="wrap-anywhere">{language() === "hi" ? rightsHi(said(r.error)) : r.error}</p>
            )}
            <p>{t("You can close this window. Find this export under Files made from it.")}</p>
          </div>
        )
      }
    </Load>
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

export function VideoFiles({
  r,
  mode = "row",
  pause,
}: {
  r: Render;
  mode?: "row" | "latest" | "inline";
  pause?: () => void;
}) {
  const can = useCan();
  const [open, set] = useState(false);
  const id = r.asset_id!;
  const q = useOp(
    "content.asset_get",
    { id },
    {
      topics: TOPICS,
      enabled: (open || mode === "inline") && can("content.asset_get") && can("content.asset_link"),
    },
  );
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
  const files = (
    <div className="flex flex-wrap items-center gap-2">
      {info?.file_duration_ms && (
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
  const playback =
    can("content.asset_get") &&
    (q.error ? (
      <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
    ) : (
      <Load query={q}>
        {({ asset }) => (
          <ExportPlayback key={asset.id} r={r} asset={asset} sidecar={info?.captions_asset_id} />
        )}
      </Load>
    ));
  if (mode === "inline")
    return (
      <div className="grid min-w-0 gap-3">
        {playback}
        {files}
      </div>
    );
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
      {!latest && files}
      {open && (
        <Dialog
          open
          title={t("Version {n}", { n: r.project_version })}
          onOpenChange={set}
          actions={files}
          width="lg"
        >
          {playback}
        </Dialog>
      )}
    </div>
  );
}
