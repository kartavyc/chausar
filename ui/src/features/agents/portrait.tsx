import { ImagePlus, RotateCcw } from "lucide-react";
import { useEffect, useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { type Agent, asError, useAction, useCall, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, avatarColours, confirm, cx, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { agentName } from "./names";
import { PortraitGeneration } from "./portrait-generation";
import { Face } from "./use-agents";
import {
  type Crop,
  centre,
  clamp,
  drawCrop,
  localPicture,
  localPictureLimit,
  saveCrop,
  span,
} from "./portrait-pixels";

export function Appearance({ a, change }: { a: Agent; change: (color: string | null) => void }) {
  const may = useMay("agents.set_portrait");
  const has = useHas("agents.set_portrait");
  const workspace = useWorkspace().id;
  if (a.workspace_id !== workspace) return null;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <Face agent={a} size={56} />
        {may && has && <PictureButtons key={a.id} a={a} />}
      </div>
      <Colours key={a.id + a.avatar?.color} a={a} change={change} />
    </div>
  );
}

function Colours({ a, change }: { a: Agent; change: (color: string | null) => void }) {
  const chosen = a.avatar?.color?.toLowerCase();
  const initial = chosen ?? "#92532b";
  const [custom, setCustom] = useState(initial);
  return (
    <div className="flex flex-wrap items-center gap-2" role="group" aria-label={t("Colour")}>
      <span className="me-1 text-sm text-fg2">
        {a.portrait ? t("Colour without a picture") : t("Colour")}
      </span>
      {[{ hex: "", name: "Plain" }, ...avatarColours].map(({ hex, name }) => (
        <button
          key={hex}
          type="button"
          aria-label={t(name)}
          title={t(name)}
          aria-pressed={(chosen ?? "") === hex}
          className={cx(
            "grid size-8 place-items-center rounded-full border-2 p-1 hover:border-field",
            (chosen ?? "") === hex ? "border-fg" : "border-transparent",
          )}
          onClick={() => change(hex || null)}
        >
          <span
            className={cx("size-full rounded-full", !hex && "border border-field bg-wash")}
            style={{ backgroundColor: hex || undefined }}
          />
        </button>
      ))}
      <label className="flex items-center gap-1.5 text-sm">
        <input
          type="color"
          value={custom}
          className="size-8 cursor-pointer rounded-md border border-line bg-surface p-0.5"
          onChange={(e) => setCustom(e.currentTarget.value)}
        />
        {t("Custom colour")}
      </label>
      <span className="text-xs text-mute">{custom.toUpperCase()}</span>
      {custom !== initial && (
        <Button size="sm" onClick={() => change(custom)}>
          {t("Use colour")}
        </Button>
      )}
    </div>
  );
}

export function PictureButtons({ a, generation = true }: { a: Agent; generation?: boolean }) {
  const file = useRef<HTMLInputElement>(null);
  const choose = useRef<HTMLButtonElement>(null);
  const ticket = useRef(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<"large" | "invalid">();
  const [choice, setChoice] = useState<{ bitmap: ImageBitmap; previous: string } | null>(null);
  const remove = useAction("agents.set_portrait");
  const latest = a.portrait ?? "";
  useEffect(
    () => () => {
      ticket.current++;
    },
    [],
  );
  useEffect(() => () => choice?.bitmap.close(), [choice]);
  async function pick(image: File) {
    const i = ++ticket.current;
    setLoading(true);
    setError(undefined);
    const bitmap = await localPicture(image).catch(() => null);
    if (i !== ticket.current) {
      bitmap?.close();
      return;
    }
    setLoading(false);
    if (bitmap) setChoice({ bitmap, previous: latest });
    else setError(image.size > localPictureLimit ? "large" : "invalid");
  }
  async function clear() {
    const i = ticket.current;
    if (
      (await confirm({
        title: t("Remove this picture?"),
        about: t("The original icon or initials will appear for everyone in this workspace."),
        action: t("Remove picture"),
      })) &&
      ticket.current === i
    )
      remove.mutate({ id: a.id, previous: latest, rgba: null });
  }
  return (
    <div className="min-w-0 flex-1 space-y-1">
      <input
        type="file"
        ref={file}
        hidden
        accept="image/jpeg,image/png,image/webp"
        onChange={(e) => {
          const image = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (image) void pick(image);
        }}
      />
      <div className="flex flex-wrap gap-2">
        <Button
          ref={choose}
          icon={ImagePlus}
          size="sm"
          busy={loading}
          disabled={remove.isPending}
          onClick={() => file.current?.click()}
        >
          {a.portrait ? t("Replace picture") : t("Choose picture")}
        </Button>
        {generation && <PortraitGeneration agent={a} />}
        {a.portrait && (
          <Button
            kind="ghost"
            size="sm"
            disabled={loading}
            busy={remove.isPending}
            onClick={() => void clear()}
          >
            {t("Remove picture")}
          </Button>
        )}
      </div>
      <p className="text-xs text-mute">
        {t("PNG, JPEG or WebP up to 12 MB. Your crop is saved as a still picture.")}
      </p>
      {error && (
        <p role="alert" className="text-sm text-fail">
          {error === "large"
            ? t("This file is too large. Choose a picture up to 12 MB.")
            : t("Choose a readable picture up to 24 megapixels and 8,192 pixels per side.")}
        </p>
      )}
      {choice && (
        <CropPicture
          a={a}
          previous={choice.previous}
          bitmap={choice.bitmap}
          close={() => setChoice(null)}
          returnTo={choose}
        />
      )}
    </div>
  );
}

export function CropPicture({
  a,
  previous,
  bitmap,
  close,
  beforeSave,
  returnTo,
}: {
  a: Agent;
  previous: string;
  bitmap: ImageBitmap;
  close: () => void;
  beforeSave?: (signal: AbortSignal) => Promise<void>;
  returnTo?: RefObject<HTMLButtonElement | null>;
}) {
  const [crop, setCrop] = useState(centre);
  const [empty, setEmpty] = useState(false);
  const [busy, pending] = useState(false);
  const [error, fail] = useState<ReturnType<typeof asError>>();
  const call = useCall();
  const saving = useRef<AbortController>(undefined);
  useLayoutEffect(() => () => saving.current?.abort(), [call]);
  const changed = previous !== (a.portrait ?? "");
  const drag = useRef<{ crop: Crop; x: number; y: number; id: number } | null>(null);
  const room = span(bitmap, crop.zoom);
  // The dialog mounts its contents after the parent. Draw when each canvas
  // actually appears, including the very first preview before any slider moves.
  const paint = useCallback(
    (canvas: HTMLCanvasElement | null) => {
      const ctx = canvas?.getContext("2d");
      if (ctx) drawCrop(ctx, bitmap, crop);
    },
    [bitmap, crop],
  );
  function adjust(next: Crop) {
    if (saving.current) return;
    setEmpty(false);
    setCrop(next);
  }
  async function submit() {
    if (saving.current || changed) return;
    const attempt = new AbortController();
    saving.current = attempt;
    pending(true);
    fail(undefined);
    try {
      const rgba = saveCrop(bitmap, crop);
      if (!rgba) {
        setEmpty(true);
        return;
      }
      await beforeSave?.(attempt.signal);
      attempt.signal.throwIfAborted();
      await call("agents.set_portrait", { id: a.id, previous, rgba }, attempt.signal);
      if (!attempt.signal.aborted) {
        close();
        toast(t("Picture saved"));
      }
    } catch (issue) {
      if (!attempt.signal.aborted) fail(asError(issue));
    } finally {
      if (saving.current === attempt) saving.current = undefined;
      if (!attempt.signal.aborted) pending(false);
    }
  }
  return (
    <Dialog
      open
      title={t("Crop picture")}
      width="md"
      returnTo={returnTo}
      about={t("Only the crop goes to this workspace. Everyone here can see it.")}
      onOpenChange={(v) => {
        if (!v && !saving.current) close();
      }}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={busy} disabled={changed || empty} onClick={() => void submit()}>
            {t("Save picture")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-center gap-5 rounded-xl bg-wash p-4">
          <canvas
            ref={paint}
            width={384}
            height={384}
            aria-label={t("Picture crop")}
            role="img"
            className="size-48 max-w-full touch-none cursor-grab rounded-[28%] bg-surface shadow-sm active:cursor-grabbing"
            onPointerDown={(e) => {
              if (saving.current) return;
              e.currentTarget.setPointerCapture(e.pointerId);
              drag.current = { crop, x: e.clientX, y: e.clientY, id: e.pointerId };
            }}
            onLostPointerCapture={() => {
              drag.current = null;
            }}
            onPointerMove={(e) => {
              const p = drag.current;
              if (!p || p.id !== e.pointerId) return;
              const per = (room.size * 100) / e.currentTarget.clientWidth;
              adjust({
                ...p.crop,
                x: room.x ? clamp(p.crop.x - ((e.clientX - p.x) * per) / room.x) : 50,
                y: room.y ? clamp(p.crop.y - ((e.clientY - p.y) * per) / room.y) : 50,
              });
            }}
          />
          <div className="min-w-0 max-w-44 space-y-2">
            <p className="text-xs text-mute">{t("In chat")}</p>
            <div className="flex items-center gap-2 rounded-xl bg-surface px-3 py-2 shadow-sm">
              <canvas
                ref={paint}
                aria-hidden
                width={96}
                height={96}
                className="size-7 shrink-0 rounded-[28%]"
              />
              <strong className="truncate text-sm">{agentName(a)}</strong>
            </div>
            <Button size="sm" kind="ghost" icon={RotateCcw} disabled={busy} onClick={() => adjust(centre)}>
              {t("Reset crop")}
            </Button>
          </div>
        </div>
        <p className="text-sm text-mute">
          {t("Drag the picture or use the sliders. Zoom in for more room to move.")}
        </p>
        {(["zoom", "x", "y"] as const).map((key) => (
          <label key={key} className="flex items-center gap-3 text-sm">
            <span className="w-20">
              {key === "zoom" ? t("Zoom") : key === "x" ? t("Horizontal") : t("Vertical")}
            </span>
            <input
              type="range"
              className="h-6 min-w-0 flex-1 accent-money"
              min={key === "zoom" ? 100 : 0}
              max={key === "zoom" ? 400 : 100}
              value={crop[key]}
              disabled={busy || (key !== "zoom" && !room[key])}
              onChange={(e) => adjust({ ...crop, [key]: e.currentTarget.valueAsNumber })}
            />
            <span aria-hidden className="w-11 text-end tabular-nums">
              {crop[key]}%
            </span>
          </label>
        ))}
        {changed && (
          <p role="alert" className="text-sm text-fail">
            {t("This picture changed. Cancel and check the new picture before replacing it.")}
          </p>
        )}
        {empty && (
          <p role="alert" className="text-sm text-fail">
            {t("This crop is transparent. Move to a visible part of the picture.")}
          </p>
        )}
        {error && !changed && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
