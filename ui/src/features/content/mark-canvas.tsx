import { useState, type PointerEvent } from "react";
import type { PictureMark, PictureTool, FrameImage } from "@/contracts";
import { t } from "@/i18n";

type Point = PictureMark["from"];
type Part = "from" | "to" | "move" | "draw";
type Gesture = { id: number; origin: Point; base: PictureMark; index: number; part: Part; next: PictureMark };
const clip = (x: number, l = 0, r = 1) => Math.max(l, Math.min(r, x));
function point(e: PointerEvent<SVGSVGElement>): Point {
  const b = e.currentTarget.getBoundingClientRect();
  return [clip((e.clientX - b.left) / b.width), clip((e.clientY - b.top) / b.height)];
}

export function placed(kind: PictureTool, [x, y]: Point = [0.5, 0.5]): PictureMark {
  if (kind === "pin") return { kind, from: [x, y], to: [x, y] };
  const left = clip(x, 0.16, 0.84),
    center = clip(y, 0.1, 0.9);
  const tall = kind === "box" || kind === "arrow" ? 0.1 : 0.037;
  return { kind, from: [left - 0.16, center + tall], to: [left + 0.16, center - tall] };
}
export function valid(m: PictureMark) {
  const dx = m.to[0] - m.from[0],
    dy = m.to[1] - m.from[1];
  return (
    m.kind === "pin" ||
    (m.kind === "arrow" ? Math.hypot(dx, dy) > 0.003 : Math.min(Math.abs(dx), Math.abs(dy)) > 0.003)
  );
}
export function shift(m: PictureMark, dx: number, dy: number, resize = false): PictureMark {
  if (resize && m.kind !== "pin") {
    const moved: PictureMark = { ...m, to: [clip(m.to[0] + dx), clip(m.to[1] + dy)] };
    return valid(moved) ? moved : m;
  }
  const a = m.from,
    b = m.kind === "pin" ? a : m.to;
  dx = clip(dx, -Math.min(a[0], b[0]), 1 - Math.max(a[0], b[0]));
  dy = clip(dy, -Math.min(a[1], b[1]), 1 - Math.max(a[1], b[1]));
  return { ...m, from: [clip(a[0] + dx), clip(a[1] + dy)], to: [clip(b[0] + dx), clip(b[1] + dy)] };
}
function drag(g: Gesture, at: Point): PictureMark {
  if (g.part === "move") return shift(g.base, at[0] - g.origin[0], at[1] - g.origin[1]);
  if (g.base.kind === "pin") return placed("pin", at);
  return { ...g.base, [g.part === "from" ? "from" : "to"]: at };
}

// Quick geometry while drawing. The final check uses the export renderer.
function Ink({
  mark: m,
  w,
  h,
  n,
  active,
}: {
  mark: PictureMark;
  w: number;
  h: number;
  n: number;
  active: boolean;
}) {
  const s = Math.min(w, h) / 1000;
  const [x, y, u, v] = [m.from[0] * w, m.from[1] * h, m.to[0] * w, m.to[1] * h];
  const left = Math.min(x, u),
    top = Math.min(y, v),
    width = Math.abs(u - x),
    height = Math.abs(v - y);
  const angle = Math.atan2(v - y, u - x);
  const head = Math.min(32 * s, Math.hypot(u - x, v - y) * 0.45);
  const wing = (a: number) =>
    "M" + u + "," + v + "L" + (u - head * Math.cos(a)) + "," + (v - head * Math.sin(a));
  const arrow = "M" + x + "," + y + "L" + u + "," + v + wing(angle - 0.54) + wing(angle + 0.54);
  const box = "M" + left + "," + top + "h" + width + "v" + height + "h-" + width + "Z";
  const ink = "#cf3125";
  if (m.kind === "pin")
    return (
      <g transform={"translate(" + clip(x, 30 * s, w - 30 * s) + " " + clip(y, 30 * s, h - 30 * s) + ")"}>
        <circle r={28 * s} fill={ink} stroke="white" strokeWidth={4 * s} />
        <text fill="white" textAnchor="middle" fontSize={29 * s} fontWeight="700" y={10 * s}>
          {n}
        </text>
        {active && <circle r={35 * s} fill="none" stroke="var(--accent)" strokeWidth={3 * s} />}
      </g>
    );
  return (
    <>
      {m.kind === "arrow" || m.kind === "box" ? (
        <g fill="none" strokeLinejoin="round" strokeLinecap="round">
          <path d={m.kind === "arrow" ? arrow : box} stroke="transparent" strokeWidth={36 * s} />
          <path d={m.kind === "arrow" ? arrow : box} stroke="white" strokeWidth={11 * s} />
          <path d={m.kind === "arrow" ? arrow : box} stroke={ink} strokeWidth={6 * s} />
        </g>
      ) : (
        <rect
          x={left}
          y={top}
          width={width}
          height={height}
          fill={m.kind === "cover" ? "#14161a" : "#ffd0007e"}
        />
      )}
      {active && (
        <g fill="white" stroke="#14161a" strokeWidth={2 * s}>
          <circle data-handle="from" cx={x} cy={y} r={12 * s} className="cursor-crosshair" />
          <circle data-handle="to" cx={u} cy={v} r={12 * s} className="cursor-crosshair" />
        </g>
      )}
    </>
  );
}

export function MarkCanvas({
  image,
  marks,
  tool,
  index,
  zoom,
  select,
  limit,
  commit,
  remove,
}: {
  image: FrameImage;
  marks: PictureMark[];
  tool: PictureTool;
  index: number;
  select: (n: number) => void;
  limit: number;
  zoom: number;
  commit: (n: number, m: PictureMark) => void;
  remove: () => void;
}) {
  const [gesture, set] = useState<Gesture>();
  const shown = marks.slice();
  if (gesture) shown[gesture.index] = gesture.next;
  const { width: w, height: h } = image;

  return (
    <svg
      tabIndex={0}
      role="group"
      aria-label={t("Picture to mark")}
      className="mx-auto block max-w-none touch-none cursor-crosshair select-none"
      viewBox={"0 0 " + w + " " + h}
      style={{ aspectRatio: w + "/" + h, width: "min(" + 100 * zoom + "%, " + (39 * zoom * w) / h + "vh)" }}
      onPointerDown={(e) => {
        if (!e.isPrimary || e.button !== 0 || gesture) return;
        const hit = (e.target as Element).closest("[data-mark]");
        const i = hit ? Number(hit.getAttribute("data-mark")) : marks.length;
        if (!hit && i >= limit) return;
        const handle = (e.target as Element).getAttribute("data-handle");
        const origin = point(e);
        const base = marks[i] ?? { kind: tool, from: origin, to: origin };
        const part = handle === "from" || handle === "to" ? handle : hit ? "move" : "draw";
        e.currentTarget.focus({ preventScroll: true });
        e.currentTarget.setPointerCapture(e.pointerId);
        set({ id: e.pointerId, index: i, part, origin, base, next: base });
        if (hit) select(i);
      }}
      onPointerMove={(e) => {
        if (!gesture || gesture.id !== e.pointerId) return;
        set({ ...gesture, next: drag(gesture, point(e)) });
      }}
      onPointerUp={(e) => {
        if (!gesture || gesture.id !== e.pointerId) return;
        const m = drag(gesture, point(e));
        if (valid(m)) commit(gesture.index, m);
        else if (gesture.part === "draw") commit(gesture.index, placed(tool, gesture.origin));
        set(undefined);
      }}
      onLostPointerCapture={() => set(undefined)}
      onPointerCancel={() => set(undefined)}
      onKeyDown={(e) => {
        if (gesture || e.altKey || e.metaKey || e.ctrlKey) return;
        const m = marks[index],
          k = e.key;
        if (k === "Enter" && marks.length < limit) {
          e.preventDefault();
          commit(marks.length, placed(tool));
          return;
        }
        if (!m) return;
        if (k === "Backspace" || k === "Delete") {
          e.preventDefault();
          remove();
          return;
        }
        const dx = Number(k === "ArrowRight") - Number(k === "ArrowLeft");
        const dy = Number(k === "ArrowDown") - Number(k === "ArrowUp");
        if (dx || dy) {
          e.preventDefault();
          commit(index, shift(m, dx / 100, dy / 100, e.shiftKey));
        }
      }}
    >
      <image href={"data:image/png;base64," + image.png_base64} width={w} height={h} />
      {shown.map((m, i) => (
        <g key={i} data-mark={i} className="cursor-move">
          <Ink
            mark={m}
            n={m.kind === "pin" ? shown.slice(0, i + 1).filter((v) => v.kind === "pin").length : 0}
            w={w}
            h={h}
            active={i === (gesture?.index ?? index)}
          />
        </g>
      ))}
    </svg>
  );
}
