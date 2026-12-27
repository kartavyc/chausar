import { useEffect, useRef, useState } from "react";
import type { FrameImage, PictureStep, Rect } from "@/contracts";
import { asError, useCall } from "@/engine";
import { t } from "@/i18n";
import { LayerStack } from "./layer-stack";
import { LayerStyle } from "./layer-style";
import { Button, ErrorNote, Field, Input, Spinner, Waiting } from "@/kit";

export type Layer = Extract<PictureStep, { op: "image" | "text" | "gradient" | "shape" }>;
const full = { x: 0, y: 0, w: 1, h: 1 };
const clamp = (v: number, min: number, max: number) => Math.max(min, Math.min(max, v));
function frame(r: Rect) {
  return { left: r.x * 100 + "%", top: r.y * 100 + "%", width: r.w * 100 + "%", height: r.h * 100 + "%" };
}

/** Unsaved copy belongs only to this editor. Cancel superseded renders and never put the words in the query cache. */
export function Canvas({
  body,
  brand,
  box,
  onMove,
  title,
  layers,
  index,
  select,
  presentation,
  locked,
  onShown,
}: {
  /** Acknowledge the exact body only after the matching server preview succeeds. */
  onShown?: (body: string) => void;
  locked?: Set<Layer>;
  presentation?: "poster" | "sample" | "proof";
  layers?: Layer[];
  index?: number;
  select?: (index: number) => void;
  title?: string;
  body: unknown;
  brand?: string | null;
  box?: Rect;
  onMove?: (r: Rect) => void;
}) {
  const call = useCall();
  const small = presentation === "sample";
  const key = JSON.stringify({ body, brand_id: brand, max_edge: small ? 144 : undefined });
  const [render, set] = useState<{ call: typeof call; key: string; image: FrameImage }>();
  const [failure, fail] = useState<{ call: typeof call; key: string; error: unknown }>();
  const [retry, again] = useState(0);
  const started = useRef(false);
  const resize = useRef<{ x: number; y: number; r: Rect; w: number; h: number } | null>(null);
  const drag = useRef<{ x: number; y: number; r: Rect; w: number; h: number } | null>(null);
  useEffect(() => {
    const ctl = new AbortController();
    const timer = setTimeout(
      () => {
        started.current = true;
        call("content.design_preview", JSON.parse(key), ctl.signal).then(
          (image) => {
            if (!ctl.signal.aborted) {
              set({ call, key, image });
              fail(undefined);
            }
          },
          (error) => {
            if (!ctl.signal.aborted) fail({ call, key, error });
          },
        );
      },
      started.current ? (small ? 320 : 160) : 0,
    );
    return () => {
      clearTimeout(timer);
      ctl.abort();
    };
  }, [call, key, retry, small]);
  useEffect(() => {
    if (
      onShown &&
      render?.call === call &&
      render.key === key &&
      !(failure?.call === call && failure.key === key)
    )
      onShown(JSON.stringify(body));
  }, [call, render, key, body, onShown, failure]);
  if (small) {
    if (failure?.call === call && failure.key === key) return null;
    return render?.call === call ? (
      <img
        alt=""
        aria-busy={render.key !== key}
        draggable={false}
        className="size-full object-contain"
        src={"data:image/png;base64," + render.image.png_base64}
      />
    ) : null;
  }
  if (failure?.call === call && failure.key === key)
    return (
      <ErrorNote
        error={asError(failure.error)}
        onRetry={() => {
          fail(undefined);
          again((n) => n + 1);
        }}
      />
    );
  // Keep the last frame during typing, but never show a frame from another workspace.
  if (render?.call !== call) return <Waiting />;
  const { image } = render;
  return (
    <div
      className={
        layers?.some(({ rect: r }) => r && (r.x < 0 || r.y < 0 || r.x + r.w > 1.001 || r.y + r.h > 1.001))
          ? "relative max-w-full overflow-clip"
          : "relative max-w-full"
      }
      style={{
        width:
          presentation === "proof"
            ? `min(100%, calc(72vh * ${image.width} / ${image.height}))`
            : presentation === "poster"
              ? `min(100%, calc(var(--poster-height) * ${image.width} / ${image.height}))`
              : layers
                ? Math.min(520, (520 * image.width) / image.height)
                : Math.min(320, (370 * image.width) / image.height),
        aspectRatio: image.width + "/" + image.height,
      }}
      aria-busy={render.key !== key}
    >
      <img
        alt={title ? t("Preview of {title}", { title }) : t("Design preview")}
        draggable={false}
        className="block size-full select-none shadow-md"
        src={"data:image/png;base64," + image.png_base64}
      />
      {render.key !== key && (
        <span
          role="status"
          className="pointer-events-none absolute top-2 right-2 z-10 flex items-center gap-1.5 rounded-md bg-surface px-2 py-1 text-sm text-fg shadow-md"
        >
          <Spinner size={13} />
          {t("Updating preview")}
        </span>
      )}
      {layers?.map((layer, n) =>
        n === index ||
        locked?.has(layer) ||
        !["text", "shape", "gradient", "image"].includes(layer.op) ? null : (
          <button
            key={n}
            type="button"
            aria-label={t("Edit layer {n}", { n: n + 1 })}
            title={label(layer)}
            style={frame(layer.rect ?? full)}
            className="absolute cursor-pointer hover:outline-2 hover:outline-blue-500 focus-visible:outline-2 focus-visible:outline-blue-500"
            onClick={() => select?.(n)}
          />
        ),
      )}
      {box && onMove && (
        <>
          <button
            type="button"
            aria-label={t("Move layer")}
            title={t("Drag or use the arrow keys")}
            className="absolute touch-none cursor-move border-2 border-white outline-2 outline-blue-600 active:cursor-grabbing"
            style={frame(box)}
            onPointerDown={(e) => {
              const area = e.currentTarget.parentElement!.getBoundingClientRect();
              drag.current = { x: e.clientX, y: e.clientY, r: box, w: area.width, h: area.height };
              e.currentTarget.setPointerCapture(e.pointerId);
            }}
            onLostPointerCapture={() => {
              drag.current = null;
            }}
            onPointerMove={(e) => {
              const d = drag.current;
              if (!d || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
              onMove({
                ...d.r,
                x: clamp(d.r.x + (e.clientX - d.x) / d.w, 0, 1 - d.r.w),
                y: clamp(d.r.y + (e.clientY - d.y) / d.h, 0, 1 - d.r.h),
              });
            }}
            onKeyDown={(e) => {
              if (!["ArrowLeft", "ArrowUp", "ArrowDown", "ArrowRight"].includes(e.key)) return;
              e.preventDefault();
              const step = e.shiftKey ? 0.05 : 0.01;
              onMove({
                ...box,
                x: clamp(
                  box.x + (e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0),
                  0,
                  1 - box.w,
                ),
                y: clamp(
                  box.y + (e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0),
                  0,
                  1 - box.h,
                ),
              });
            }}
          />
          <button
            type="button"
            aria-label={t("Resize layer")}
            className="absolute size-5 -translate-x-1/2 -translate-y-1/2 touch-none cursor-nwse-resize rounded-full border-2 border-white bg-blue-600 shadow"
            style={{ left: (box.x + box.w) * 100 + "%", top: (box.y + box.h) * 100 + "%" }}
            onPointerDown={(e) => {
              const area = e.currentTarget.parentElement!.getBoundingClientRect();
              resize.current = { x: e.clientX, y: e.clientY, r: box, w: area.width, h: area.height };
              e.currentTarget.setPointerCapture(e.pointerId);
            }}
            onLostPointerCapture={() => {
              resize.current = null;
            }}
            onPointerMove={(e) => {
              const d = resize.current;
              if (!d || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
              onMove({
                ...d.r,
                w: clamp(d.r.w + (e.clientX - d.x) / d.w, 0.02, 1 - d.r.x),
                h: clamp(d.r.h + (e.clientY - d.y) / d.h, 0.02, 1 - d.r.y),
              });
            }}
            onKeyDown={(e) => {
              if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)) return;
              e.preventDefault();
              const amount = e.shiftKey ? 0.05 : 0.01;
              onMove({
                ...box,
                w: clamp(
                  box.w + (e.key === "ArrowLeft" ? -amount : e.key === "ArrowRight" ? amount : 0),
                  0.02,
                  1 - box.x,
                ),
                h: clamp(
                  box.h + (e.key === "ArrowUp" ? -amount : e.key === "ArrowDown" ? amount : 0),
                  0.02,
                  1 - box.y,
                ),
              });
            }}
          />
        </>
      )}
    </div>
  );
}

const label = (l: Layer) =>
  l.op === "text"
    ? l.text.replaceAll(/[{}]/g, "") || t("Text")
    : l.op === "image"
      ? t("Photo")
      : l.op === "shape"
        ? t("Shape")
        : t("Gradient");
export function Layers({
  steps,
  index,
  select,
  update,
  onImage,
  slots,
  locked,
  toggle,
}: {
  slots: Record<string, string>;
  locked: Set<Layer>;
  toggle: (step: Layer) => void;
  onImage: () => void;
  steps: Layer[];
  index: number;
  select: (n: number) => void;
  update: (layers: Layer[], action?: string) => void;
}) {
  const current = steps[index] && !locked.has(steps[index]) ? steps[index] : undefined;
  const put = (l: Layer) => {
    const changed = Object.keys(l).filter((k) => Reflect.get(l, k) !== Reflect.get(current ?? {}, k));
    const style =
      l.op === "text" && current?.op === "text"
        ? Object.keys(l.style ?? {}).filter(
            (k) => Reflect.get(l.style ?? {}, k) !== Reflect.get(current.style ?? {}, k),
          )
        : [];
    update(
      steps.map((s, i) => (i === index ? l : s)),
      [index, ...changed, ...style].join("-"),
    );
  };
  const add = (l: Layer) => {
    update([...steps, l]);
    select(steps.length);
  };
  const move = (from: number, to: number) => {
    const list = steps.slice();
    list.splice(to, 0, ...list.splice(from, 1));
    update(list);
    select(to);
  };
  const rect = current?.rect ?? full;
  // Offer a direct fix when a placed image can cover words. Keep the text order intact.
  const behindText =
    current?.op === "image"
      ? steps.findIndex((s, n) => {
          if (n >= index || s.op !== "text") return false;
          const r = s.rect ?? full;
          return r.x < rect.x + rect.w && rect.x < r.x + r.w && r.y < rect.y + rect.h && rect.y < r.y + r.h;
        })
      : -1;
  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="mr-auto font-medium">{t("Layers")}</h3>
        {steps.length < 64 && (
          <>
            <Button
              type="button"
              size="sm"
              onClick={() =>
                add({
                  op: "text",
                  text: t("Text"),
                  rect: { x: 0.1, y: 0.42, w: 0.8, h: 0.16 },
                  style: { colour: "auto", weight: 700, size: 70 },
                })
              }
            >
              {t("Add text")}
            </Button>
            <Button
              type="button"
              size="sm"
              onClick={() =>
                add({
                  op: "shape",
                  shape: "rect",
                  rect: { x: 0.1, y: 0.1, w: 0.3, h: 0.15 },
                  fill: "#19b783",
                })
              }
            >
              {t("Add shape")}
            </Button>
            <Button size="sm" onClick={onImage}>
              {t("Add an image")}
            </Button>
            <Button
              size="sm"
              onClick={() =>
                add({
                  op: "gradient",
                  rect: { x: 0, y: 0.5, w: 1, h: 0.5 },
                  from: "#101f3300",
                  to: "#101f33dd",
                  angle: 90,
                })
              }
            >
              {t("Add gradient")}
            </Button>
          </>
        )}
      </div>
      <LayerStack
        steps={steps}
        index={index}
        slots={slots}
        select={select}
        move={move}
        locked={locked}
        toggle={toggle}
      />
      {behindText >= 0 && (
        <Button size="sm" onClick={() => move(index, behindText)}>
          {t("Move photo behind text")}
        </Button>
      )}
      {current && (
        <>
          {current.op === "text" && !current.text.includes("{{") && (
            <Field label={t("Text")}>
              <Input value={current.text} onChange={(e) => put({ ...current, text: e.target.value })} />
            </Field>
          )}
          <div className="grid grid-cols-2 gap-3">
            {(["w", "h"] as const).map((k) => (
              <label className="text-xs" key={k}>
                {k === "w" ? t("Width") : t("Height")} · {Math.round(rect[k] * 100)}%
                <input
                  className="block w-full"
                  type="range"
                  min={2}
                  max={100}
                  value={Math.round(rect[k] * 100)}
                  onChange={(e) => {
                    const r = { ...rect, [k]: Number(e.target.value) / 100 };
                    put({ ...current, rect: { ...r, x: clamp(r.x, 0, 1 - r.w), y: clamp(r.y, 0, 1 - r.h) } });
                  }}
                />
              </label>
            ))}
            {current.op === "text" && (
              <>
                <label className="text-xs">
                  {t("Font size")} · {current.style?.size ?? 64}
                  <input
                    type="range"
                    className="block w-full"
                    min={10}
                    max={300}
                    value={current.style?.size ?? 64}
                    onChange={(e) =>
                      put({ ...current, style: { ...current.style, size: Number(e.target.value) } })
                    }
                  />
                </label>
                <label className="text-xs">
                  {t("Weight")} · {current.style?.weight ?? 400}
                  <input
                    type="range"
                    className="block w-full"
                    min={100}
                    max={900}
                    step={100}
                    value={current.style?.weight ?? 400}
                    onChange={(e) =>
                      put({ ...current, style: { ...current.style, weight: Number(e.target.value) } })
                    }
                  />
                </label>
              </>
            )}
          </div>
          <LayerStyle layer={current} put={put} />
          <div className="flex flex-wrap gap-2">
            {steps.length < 64 && (
              <Button
                size="sm"
                onClick={() =>
                  add({
                    ...current,
                    rect: {
                      ...rect,
                      x: Math.min(1 - rect.w, rect.x + 0.025),
                      y: Math.min(1 - rect.h, rect.y + 0.025),
                    },
                  })
                }
              >
                {t("Duplicate layer")}
              </Button>
            )}
            <Button
              size="sm"
              onClick={() => put({ ...current, rect: { ...rect, x: (1 - rect.w) / 2, y: (1 - rect.h) / 2 } })}
            >
              {t("Centre layer")}
            </Button>
            {index > 0 && (
              <Button type="button" size="sm" onClick={() => move(index, 0)}>
                {t("Send to back")}
              </Button>
            )}
            {index < steps.length - 1 && (
              <Button type="button" size="sm" onClick={() => move(index, steps.length - 1)}>
                {t("Bring to front")}
              </Button>
            )}
            <Button
              type="button"
              size="sm"
              onClick={() => {
                update(steps.filter((_, i) => i !== index));
                select(-1);
              }}
            >
              {t("Remove layer")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
