import {
  ArrowUpRight,
  Highlighter,
  MapPin,
  PenLine,
  Redo2,
  Square,
  SquareDashedBottom,
  Trash2,
  Undo2,
  ZoomIn,
  ZoomOut,
  Hand,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ContentProject, FrameImage, PictureMark, PictureStep, PictureTool } from "@/contracts";
import { asError, useAction, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, Select, Waiting, confirm, toast } from "@/kit";
import { MarkCanvas, placed } from "./mark-canvas";
import { Download } from "./assets";

const tools = {
  arrow: { label: "Arrow", icon: ArrowUpRight },
  box: { label: "Box", icon: Square },
  highlight: { label: "Highlight", icon: Highlighter },
  cover: { label: "Cover", icon: SquareDashedBottom },
  pin: { label: "Numbered pin", icon: MapPin },
};

type Revision = { id: string; version: number; source: string; steps: PictureStep[] };
type Frame = { marks: PictureMark[]; index: number };
const none: PictureMark[] = [];

function useFrame({ id, version }: Revision, marks: PictureMark[], enabled = true) {
  const call = useCall();
  const [again, bump] = useState(0);
  const [last, set] = useState<{
    call: typeof call;
    marks: PictureMark[];
    image?: FrameImage;
    error?: unknown;
  }>();
  useEffect(() => {
    if (!enabled) return;
    const c = new AbortController();
    call("content.picture_preview", { id, version, marks }, c.signal).then(
      (image) => {
        if (!c.signal.aborted) set({ call, marks, image });
      },
      (error) => {
        if (!c.signal.aborted) set({ call, marks, error });
      },
    );
    return () => c.abort();
  }, [call, id, version, enabled, marks, again]);
  return {
    result: last?.call === call && last.marks === marks ? last : undefined,
    retry: () => {
      set(undefined);
      bump((v) => v + 1);
    },
  };
}

export function MarkUp({
  project,
  source,
  steps,
  busy,
}: {
  project: ContentProject;
  source: string;
  steps: PictureStep[];
  busy: boolean;
}) {
  const [revision, open] = useState<Revision>();
  const [latest, show] = useState<{ version: number; asset: string }>();
  return (
    <>
      <Button
        icon={PenLine}
        size="sm"
        disabled={busy}
        onClick={() => open({ id: project.id, version: project.version, source, steps })}
      >
        {t("Mark up")}
      </Button>
      {latest && latest.version === project.version && <Download id={latest.asset} />}
      {revision && (
        <Editor
          revision={revision}
          conflict={revision.version !== project.version}
          close={() => open(undefined)}
          saved={show}
        />
      )}
    </>
  );
}

function Editor({
  revision,
  conflict,
  close,
  saved,
}: {
  revision: Revision;
  conflict: boolean;
  close: () => void;
  saved: (v: { version: number; asset: string }) => void;
}) {
  const last = revision.steps.at(-1);
  const original = last && "op" in last && last.op === "markup" ? last.marks : none;
  const prefix = original === none ? revision.steps : revision.steps.slice(0, -1);
  const limit = 32 - prefix.reduce((n, s) => n + ("op" in s && s.op === "markup" ? s.marks.length : 0), 0);
  const [zoom, setZoom] = useState(1);
  const [hand, pan] = useState(false);
  const board = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const layer = board.current;
    if (layer) {
      layer.scrollTo(
        (layer.scrollWidth - layer.clientWidth) / 2,
        (layer.scrollHeight - layer.clientHeight) / 2,
      );
    }
  }, [zoom]);
  const [tool, choose] = useState<PictureTool>("arrow");
  const [history, set] = useState<{ past: Frame[]; now: Frame; future: Frame[] }>({
    past: [],
    now: { marks: original, index: original.length - 1 },
    future: [],
  });
  const [checking, check] = useState(false);
  const { past, now, future } = history;
  const { index, marks } = now;
  const selected = marks[index];
  const dirty = JSON.stringify(marks) !== JSON.stringify(original);
  const base = useFrame(revision, none);
  const preview = useFrame(revision, marks, checking);
  const frame = checking ? preview : base;
  const save = useAction("content.image_edit", {
    quiet: true,
    onSuccess: (r) => {
      if (r.asset) saved({ version: r.project.version, asset: r.asset.id });
      toast({ title: t("Saved, and a new picture is in the library"), tone: "done" });
      close();
    },
  });
  const ok = !!frame.result?.image && !conflict && !save.isPending;
  const saveNow = () => {
    if (!dirty || !ok) return;
    const ops: PictureStep[] = marks.length ? [...prefix, { op: "markup", marks }] : prefix;
    save.mutate({
      asset_id: revision.source,
      project_id: revision.id,
      version: revision.version,
      ops,
      export: "png",
    });
  };
  function apply(next: Frame) {
    if (next.marks.length > limit || !ok || checking) return;
    set({ past: [...past.slice(-49), now], now: next, future: [] });
  }
  const select = (n: number) => set((h) => ({ ...h, now: { ...h.now, index: n } }));
  const undo = () =>
    past.length && set({ past: past.slice(0, -1), now: past.at(-1)!, future: [now, ...future] });
  const redo = () => future.length && set({ past: [...past, now], now: future[0]!, future: future.slice(1) });
  function commit(n: number, m: PictureMark) {
    if (JSON.stringify(marks[n]) === JSON.stringify(m)) {
      select(n);
      return;
    }
    const copy = marks.slice();
    copy[n] = m;
    apply({ marks: copy, index: n });
  }
  const remove = () => {
    if (selected)
      apply({ marks: marks.filter((_, i) => i !== index), index: Math.min(index, marks.length - 2) });
  };

  const labels = marks.map((m, i) => ({
    value: String(i),
    label:
      m.kind === "pin"
        ? t("Pin {n}", { n: marks.slice(0, i + 1).filter((v) => v.kind === "pin").length })
        : i + 1 + " · " + t(tools[m.kind].label),
  }));
  return (
    <Dialog
      width="lg"
      open
      title={t("Mark up a picture")}
      onOpenChange={async (open) => {
        if (open || save.isPending) return;
        if (
          !dirty ||
          (await confirm({
            title: t("Discard these marks?"),
            about: t("The saved picture will stay as it was."),
            action: t("Discard"),
          }))
        )
          close();
      }}
      actions={
        <>
          <p className="mr-auto max-w-xs text-xs text-fg2 narrow:max-w-none">
            {t("Only the PNG hides covered areas. The project keeps the original and notes.")}
          </p>
          <Button size="sm" disabled={!checking && !ok} onClick={() => check((v) => !v)}>
            {checking ? t("Back to marks") : t("Check the PNG")}
          </Button>
          <Button size="sm" kind="primary" busy={save.isPending} disabled={!ok || !dirty} onClick={saveNow}>
            {t("Save and make PNG")}
          </Button>
        </>
      }
    >
      <div
        className="space-y-3"
        role="group"
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || (!e.ctrlKey && !e.metaKey) || e.altKey) return;
          if (e.key.toLowerCase() === "s") {
            e.preventDefault();
            saveNow();
          }
          if (e.key.toLowerCase() === "z" && !checking && ok && !(e.target instanceof HTMLInputElement)) {
            e.preventDefault();
            if (e.shiftKey) redo();
            else undo();
          }
        }}
      >
        {!checking && (
          <div className="flex flex-wrap items-center gap-1">
            {(Object.keys(tools) as PictureTool[]).map((k) => (
              <Button
                key={k}
                kind={k === tool ? "plain" : "ghost"}
                size="sm"
                icon={tools[k].icon}
                aria-pressed={k === tool}
                onClick={() => {
                  pan(false);
                  choose(k);
                }}
              >
                {t(tools[k].label)}
              </Button>
            ))}
            <div className="ml-auto flex gap-1">
              <IconButton
                label={t("Zoom out")}
                icon={ZoomOut}
                onClick={() => {
                  setZoom(zoom - 1);
                  if (zoom === 2) pan(false);
                }}
                disabled={zoom === 1}
              />
              <IconButton
                label={t("Zoom in")}
                icon={ZoomIn}
                onClick={() => setZoom(zoom + 1)}
                disabled={zoom >= 4}
              />
              <IconButton
                label={t("Pan picture")}
                icon={Hand}
                onClick={() => pan(!hand)}
                pressed={hand}
                disabled={zoom === 1}
              />

              <IconButton label={t("Undo")} icon={Undo2} onClick={undo} disabled={!past.length || !ok} />
              <IconButton label={t("Redo")} icon={Redo2} onClick={redo} disabled={!future.length || !ok} />
            </div>
          </div>
        )}
        <div className="rounded-md border border-line bg-inner px-2 py-3">
          <div
            ref={board}
            role="group"
            aria-label={t("Picture view")}
            className={
              "max-h-[39vh] overflow-auto " +
              (hand && !checking
                ? "touch-none cursor-grab active:cursor-grabbing [&>svg]:pointer-events-none"
                : "")
            }
            onPointerDown={(e) => {
              if (!hand || checking || !e.isPrimary || e.button !== 0) return;
              const layer = e.currentTarget;
              layer.setPointerCapture(e.pointerId);
              drag.current = { x: e.clientX, y: e.clientY, left: layer.scrollLeft, top: layer.scrollTop };
            }}
            onPointerMove={(e) => {
              if (!drag.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
              const { left, top, x, y } = drag.current;
              e.currentTarget.scrollTo(left + x - e.clientX, top + y - e.clientY);
            }}
            onLostPointerCapture={() => {
              drag.current = null;
            }}
          >
            {frame.result?.image ? (
              checking ? (
                <img
                  src={"data:image/png;base64," + frame.result.image.png_base64}
                  alt={t("PNG preview")}
                  className="mx-auto max-h-[39vh] max-w-full object-contain"
                />
              ) : (
                <MarkCanvas
                  image={frame.result.image}
                  zoom={zoom}
                  marks={marks}
                  index={index}
                  select={select}
                  tool={tool}
                  commit={commit}
                  limit={limit}
                  remove={remove}
                />
              )
            ) : frame.result?.error ? (
              <ErrorNote error={asError(frame.result.error)} onRetry={frame.retry} />
            ) : (
              <Waiting />
            )}
          </div>
        </div>
        {!checking && (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                disabled={marks.length >= limit || !ok}
                onClick={() => commit(marks.length, placed(tool))}
              >
                {t("Add in centre")}
              </Button>
              {selected && (
                <>
                  <Select
                    className="max-w-44"
                    label={t("Selected mark")}
                    value={String(index)}
                    options={labels}
                    onChange={(v) => select(Number(v))}
                  />
                  <IconButton label={t("Remove mark")} icon={Trash2} disabled={!ok} onClick={remove} />
                </>
              )}
              {selected?.kind === "pin" && (
                <Field label={t("Project note")} className="min-w-44 flex-1">
                  <Input
                    maxLength={240}
                    value={selected.note ?? ""}
                    disabled={!ok}
                    onChange={(e) => commit(index, { ...selected, note: e.target.value })}
                  />
                </Field>
              )}
            </div>
            <p className="text-sm text-fg2">
              {hand
                ? t("Drag to pan. Choose a drawing tool to mark the picture.")
                : marks.length >= limit
                  ? t("Remove a mark before adding another.")
                  : t(
                      "Drag to draw or move. Use the handles to resize. On the picture, use arrow keys to move and Shift with arrows to resize.",
                    )}
            </p>
          </>
        )}
        {conflict && <p role="alert">{t("A newer version is available. Reopen the picture to edit it.")}</p>}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
