import { type PointerEvent, useRef, useState } from "react";
import { t } from "@/i18n";
import { Input } from "@/kit";

type Point = { x: number; y: number };
export type Rect = Point & { width: number; height: number };

/** Freeze decoded pixels at native resolution. Never fetch the page or add
 * a marker to its DOM. Neither a scroll nor a later frame can move the crop. */
export function freeze(image: HTMLImageElement | null) {
  if (
    !image?.complete ||
    !image.naturalWidth ||
    !image.naturalHeight ||
    image.naturalWidth * image.naturalHeight > 16_000_000
  )
    return;
  const copy = document.createElement("canvas");
  copy.width = image.naturalWidth;
  copy.height = image.naturalHeight;
  const ctx = copy.getContext("2d", { alpha: false });
  if (!ctx) return;
  ctx.drawImage(image, 0, 0);
  return copy;
}

/** Clip inwards so a partially selected edge pixel outside the box cannot leak. */
function point(e: PointerEvent<HTMLCanvasElement>): Point {
  const c = e.currentTarget,
    r = c.getBoundingClientRect();
  return {
    x: Math.max(0, Math.min(c.width, ((e.clientX - r.left) * c.width) / r.width)),
    y: Math.max(0, Math.min(c.height, ((e.clientY - r.top) * c.height) / r.height)),
  };
}
function bounds(a: Point, b: Point): Rect {
  const x = Math.ceil(Math.min(a.x, b.x)),
    y = Math.ceil(Math.min(a.y, b.y));
  return {
    x,
    y,
    width: Math.max(0, Math.floor(Math.max(a.x, b.x)) - x),
    height: Math.max(0, Math.floor(Math.max(a.y, b.y)) - y),
  };
}

export function Crop({
  picture,
  rect,
  change,
  review,
  previewRef,
}: {
  picture: HTMLCanvasElement;
  rect: Rect;
  change: (r: Rect) => void;
  review: boolean;
  previewRef: React.RefObject<HTMLCanvasElement | null>;
}) {
  const [drag, setDrag] = useState<number>();
  const start = useRef<Point>({ x: 0, y: 0 });
  const { x, y, width, height } = rect;
  const valid = width > 0 && height > 0;
  const fields = [
    ["x", t("Left edge"), picture.width - 1],
    ["y", t("Top edge"), picture.height - 1],
    ["width", t("Width"), picture.width - x],
    ["height", t("Height"), picture.height - y],
  ] as const;
  const edit = (key: keyof Rect, value: number) => {
    const next = { ...rect, [key]: value };
    next.width = Math.min(next.width, picture.width - next.x);
    next.height = Math.min(next.height, picture.height - next.y);
    change(next);
  };
  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex min-w-0 justify-center overflow-hidden rounded-lg border border-line bg-inner">
        {review ? (
          <canvas
            key="crop"
            aria-label={t("Selected picture")}
            width={width}
            height={height}
            className="block h-auto max-h-[34vh] w-auto max-w-full shrink-0"
            ref={(c) => {
              previewRef.current = c;
              if (c)
                c.getContext("2d", { alpha: false })?.drawImage(
                  picture,
                  x,
                  y,
                  width,
                  height,
                  0,
                  0,
                  width,
                  height,
                );
            }}
          />
        ) : (
          <canvas
            key="source"
            aria-label={t("Frozen page")}
            width={picture.width}
            height={picture.height}
            className="block h-auto max-h-[44vh] w-auto max-w-full shrink-0 cursor-crosshair touch-none select-none"
            ref={(c) => {
              const ctx = c?.getContext("2d", { alpha: false });
              if (!ctx) return;
              ctx.drawImage(picture, 0, 0);
              if (!valid) return;
              ctx.beginPath();
              ctx.rect(0, 0, picture.width, picture.height);
              ctx.rect(x, y, width, height);
              ctx.fillStyle = "rgba(0,0,0,0.46)";
              ctx.fill("evenodd");
              ctx.strokeStyle = "#2fb67c";
              ctx.lineWidth = 3;
              ctx.strokeRect(x, y, width, height);
            }}
            onPointerDown={(e) => {
              if (!e.isPrimary || e.button !== 0) return;
              e.currentTarget.setPointerCapture(e.pointerId);
              start.current = point(e);
              change(bounds(start.current, start.current));
              setDrag(e.pointerId);
            }}
            onPointerMove={(e) => {
              if (drag === e.pointerId) change(bounds(start.current, point(e)));
            }}
            onPointerUp={(e) => {
              if (drag !== e.pointerId) return;
              change(bounds(start.current, point(e)));
              setDrag(undefined);
            }}
            onLostPointerCapture={() => setDrag(undefined)}
          />
        )}
      </div>
      {!review && (
        <details>
          <summary className="w-fit cursor-pointer text-sm text-fg2">
            {t("Set the area in pixels")}{" "}
            {valid && (
              <span className="nums">
                {" "}
                · {width} × {height}
              </span>
            )}
          </summary>
          <div className="mt-2 grid grid-cols-4 gap-2 narrow:grid-cols-2">
            {fields.map(([name, label, max]) => (
              <label key={name} className="min-w-0 text-sm">
                {label}
                <Input
                  type="number"
                  min={0}
                  max={max}
                  value={rect[name] || ""}
                  placeholder="0"
                  onChange={(e) =>
                    edit(name, Math.min(max, Math.max(0, Math.floor(Number(e.target.value) || 0))))
                  }
                />
              </label>
            ))}
          </div>
        </details>
      )}
    </div>
  );
}
