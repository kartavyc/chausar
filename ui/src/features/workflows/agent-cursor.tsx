import { useReactFlow } from "@xyflow/react";
import { type RefObject, useEffectEvent, useLayoutEffect, useRef } from "react";
import { t } from "@/i18n";
import { useReducedMotion } from "@/kit/startup-motion";
import type { AgentEdits } from "./agent-focus";
import type { Def, Spot } from "./model";

type Props = {
  def: Def;
  revision?: number;
  edits?: AgentEdits;
  suggestion?: string;
  proposed?: readonly string[];
};

// A short tour of the visible changes, never a claim about the order they were written in.
// All steps, including ones outside the viewport, stay marked for review.
export function cursorStops(def: Def, ids: readonly string[], visible: (point: Spot) => boolean) {
  const steps = new Map(def.nodes.map((step) => [step.id, step]));
  const stops: Spot[] = [];
  for (const id of ids) {
    const step = steps.get(id);
    if (!step) continue;
    const point = step.position ?? { x: 0, y: 0 };
    if (visible(point)) stops.push(point);
    if (stops.length === 5) break;
  }
  return stops;
}

/** Lives in the same panned and zoomed viewport as the cards. Never moves the camera or focus. */
export function useAgentMotion(
  cursor: RefObject<HTMLDivElement | null>,
  { def, revision, edits, suggestion, proposed }: Props,
) {
  const flow = useReactFlow();
  const reduced = useReducedMotion();
  // Mounting the drawing again, resolving a clash or closing a suggestion is not a fresh save.
  const seen = useRef({ revision, suggestion });
  const interrupted = useRef<Spot | undefined>(undefined);
  const proposing = !!suggestion && !!proposed?.length;
  const marked = !!edits;
  const draw = useEffectEvent(() => {
    const from = interrupted.current;
    interrupted.current = undefined;
    const el = cursor.current;
    const board = el?.closest(".react-flow");
    if (!el || !board || !el.animate || document.hidden) return;
    const { x, y, zoom } = flow.getViewport();
    const { width, height } = board.getBoundingClientRect();
    // The pointer sits over the right end of the label, at the current text scale.
    const inset = el.offsetLeft;
    const ids = proposing ? proposed : [...(edits?.keys() ?? [])];
    const visible = (p: Spot) => {
      const left = x + (p.x + inset) * zoom;
      const top = y + p.y * zoom;
      return left > 0 && left < width && top > 0 && top < height;
    };
    const stops = cursorStops(def, ids, visible);
    const first = stops[0];
    if (!first) return;
    const at = (p: Spot) => `translate3d(${p.x}px, ${p.y}px, 0)`;
    // If another save arrives mid-flight, continue from the visible pointer.
    const resume = from && visible(from);
    const frames: Keyframe[] = [
      {
        transform: at(resume ? from : { x: first.x + 46, y: first.y - 34 }),
        visibility: "visible",
        opacity: resume ? 1 : 0,
        offset: 0,
        easing: "ease-out",
      },
    ];
    stops.forEach((p, i) => {
      frames.push(
        { transform: at(p), opacity: 1, offset: (i + 0.36) / stops.length },
        { transform: at(p), opacity: 1, offset: (i + 0.8) / stops.length, easing: "ease-in-out" },
      );
    });
    frames.push({ transform: at(stops.at(-1)!), visibility: "visible", opacity: 0, offset: 1 });
    const tour = el.animate(frames, { duration: stops.length * 780 });
    const arrow = "polygon(0% 0%, 100% 40%, 54% 54%, 40% 100%)";
    const point = "polygon(0% 35%, 35% 0%, 70% 35%, 35% 70%)";
    const tip = el.firstElementChild?.animate(
      [
        { offset: 0, clipPath: arrow },
        { offset: 0.34, clipPath: arrow },
        { offset: 0.46, clipPath: point },
        { offset: 0.65, clipPath: arrow },
        { offset: 1, clipPath: arrow },
      ],
      { duration: 780, iterations: stops.length },
    );
    return () => {
      if (tour.playState === "running" && el.isConnected) {
        const transform = getComputedStyle(el).transform;
        if (transform !== "none") {
          const matrix = new DOMMatrixReadOnly(transform);
          interrupted.current = { x: matrix.e, y: matrix.f };
        }
      }
      tour.cancel();
      tip?.cancel();
    };
  });
  useLayoutEffect(() => {
    const fresh = proposing ? suggestion !== seen.current.suggestion : revision !== seen.current.revision;
    if (revision !== undefined) seen.current.revision = revision;
    if (proposing) seen.current.suggestion = suggestion;
    if (fresh && !reduced && (marked || proposing)) return draw();
    interrupted.current = undefined;
  }, [revision, suggestion, proposing, reduced, marked]);
  return proposing;
}

export function AgentCursor(props: Props) {
  const cursor = useRef<HTMLDivElement>(null);
  const proposing = useAgentMotion(cursor, props);
  return (
    <div
      ref={cursor}
      aria-hidden
      className="pointer-events-none invisible absolute top-2 left-[13rem] z-10 select-none opacity-0"
      data-workflow-cursor=""
    >
      <span className="block size-5 bg-accent-text" />
      <span className="absolute bottom-full left-0 -translate-x-1/2 rounded-full border border-line bg-surface px-2 py-0.5 text-sm font-medium whitespace-nowrap text-accent-text shadow-sm">
        {proposing ? t("Agent suggests a change") : t("Saved by an agent")}
      </span>
    </div>
  );
}
