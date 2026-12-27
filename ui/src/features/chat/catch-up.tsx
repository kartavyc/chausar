import type { Virtualizer } from "@tanstack/react-virtual";
import { ArrowUpToLine, ChevronLeft, ChevronRight, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import type { Conversation, GroupCatchUp } from "@/contracts";
import { useCall, useOperations } from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, IconButton, clock } from "@/kit";
import type { useTranscript } from "./live";

type View = Virtualizer<HTMLDivElement, Element, string | number>;
type State = "opening" | "seeking" | "failed" | "off" | GroupCatchUp;
const frame = () => new Promise<void>((done) => requestAnimationFrame(() => done()));

// Capture this visit once. Later arrivals, other panes advancing the read
// position and changes to estimated row heights must never restart the jump.
export function useCatchUp(
  chat: Conversation,
  data: ReturnType<typeof useTranscript>,
  box: RefObject<HTMLDivElement | null>,
  v: View,
  restored: boolean,
  jump: boolean,
) {
  const { reader, store, reach } = data;
  const operations = useOperations();
  const call = useCall();
  const [state, set] = useState<State>(() =>
    !restored && !jump && chat.kind === "group" && chat.state !== "archived" && chat.unread > 0
      ? "opening"
      : "off",
  );
  const controller = useRef<AbortController | null>(null);
  const dismiss = useCallback(() => {
    controller.current?.abort();
    set("off");
  }, []);
  // An explicit jump can also need a slow page. Keep the timer off until
  // that row is on screen or the reader takes over.
  const seek = useCallback(() => {
    controller.current?.abort();
    controller.current = new AbortController();
    set("seeking");
    return controller.current.signal;
  }, []);
  useEffect(() => () => controller.current?.abort(), []);
  const supported = operations.data?.has("conversations.catch_up");
  const opening = state === "opening" && !jump && supported !== false && chat.state !== "archived";
  const ready = data.messages.length > 0 && !!reader;
  const pending = opening || state === "seeking";
  const interrupt = useCallback(() => {
    if (pending) dismiss();
  }, [pending, dismiss]);
  useEffect(() => {
    if (!opening || !ready || !supported) return;
    const c = new AbortController();
    controller.current = c;
    const { signal } = c;
    const start = async () => {
      const batch = await call("conversations.catch_up", { id: chat.id }, signal);
      if (signal.aborted) return;
      const target = batch.points[0]?.id;
      if (!target) return dismiss();
      if (!(await reach(target, signal))) throw Error();
      // Loading an older page changes both the index and the measured
      // height of the row. Confirm this pane reached it before read-through.
      for (let n = 0; n < 15; n++) {
        await frame();
        if (signal.aborted || !box.current) return;
        const i = store.getList().findIndex((m) => m.id === target);
        if (i < 0) throw Error();
        const first = box.current.querySelector<HTMLElement>("#" + CSS.escape(target));
        const view = box.current.getBoundingClientRect();
        const top = first?.getBoundingClientRect().top;
        if (top !== undefined && top >= view.top - 1 && top < view.bottom) {
          if (v.isAtEnd(1)) dismiss();
          else set(batch);
          return;
        }
        v.scrollToIndex(i, { align: "start" });
      }
      throw Error();
    };
    void start().catch(() => {
      if (!signal.aborted) set("failed");
    });
    return () => c.abort();
  }, [opening, jump, supported, ready, chat.id, chat.state, call, reach, box, v, store, dismiss]);
  const failed = state === "failed";
  const batch = typeof state === "object" ? state : undefined;
  return {
    hold: pending || failed,
    seek,
    batch,
    dismiss,
    interrupt,
    failed: failed && (
      <div className="flex flex-wrap items-center justify-center gap-2 px-3 py-1 text-sm">
        <span role="status">{t("Couldn’t reach the first new message.")}</span>
        <Button size="sm" onClick={() => set("opening")}>
          {t("Try again")}
        </Button>
        <Button
          size="sm"
          onClick={() => {
            dismiss();
            v.scrollToEnd();
          }}
        >
          {t("Latest")}
        </Button>
      </div>
    ),
  };
}

export function CatchUpBar({
  batch,
  index,
  v,
  dismiss,
}: {
  batch: GroupCatchUp;
  index: Map<string, number>;
  v: View;
  dismiss: () => void;
}) {
  const { actor } = useWho();
  const rows = batch.points.filter((p) => index.has(p.id));
  const first = v.calculateRange()?.startIndex ?? 0;
  const current = rows.findIndex((p) => (index.get(p.id) ?? -1) >= first);
  const pos = current < 0 ? rows.length - 1 : current;
  const point = rows[pos];
  if (!point || rows.length < 2) return null;
  const move = (n: number) => {
    const item = rows[n];
    const target = item && index.get(item.id);
    if (target !== undefined) v.scrollToIndex(target, { align: "start" });
  };
  const detail = [actor(point.sender), point.team_post ? t("Team post") : null, clock(point.at)]
    .filter(Boolean)
    .join(" · ");
  const more = batch.total > batch.points.length;
  const count = rows.length + batch.total - batch.points.length;
  const total = t("{n} of {total} new", { n: pos + 1, total: count });
  const hint = more ? t("Scroll past {n} for more", { n: rows.length }) : detail;
  const progress = (pos / (rows.length - 1)) * 100 + "%";
  const at = t("Message {n} of {total}", { n: pos + 1, total: count });
  return (
    <div
      role="group"
      aria-label={t("Since your last visit")}
      className="@container mx-auto flex w-full max-w-[47rem] items-center gap-1 px-5 py-1.5 narrow:px-2"
    >
      <IconButton size="sm" icon={ArrowUpToLine} label={t("First new message")} onClick={() => move(0)} />
      <div className="w-[5.75rem] min-w-0 text-xs text-fg2 @[24rem]:w-44">
        <p className="font-medium text-fg tabular-nums">{total}</p>
        {more ? (
          <p className="text-[11px]">{hint}</p>
        ) : (
          <p className="hidden max-w-48 truncate @[24rem]:block">{detail}</p>
        )}
      </div>
      <IconButton
        size="sm"
        icon={ChevronLeft}
        label={t("Previous new message")}
        disabled={pos === 0}
        onClick={() => move(pos - 1)}
      />
      <span className="relative grid h-8 min-w-12 flex-1 place-items-center rounded-md px-2 focus-within:outline-2 focus-within:outline-focus">
        <span aria-hidden className="relative h-1 w-full rounded-full bg-line-strong">
          <span className="absolute left-0 h-full rounded-full bg-accent" style={{ width: progress }} />
          <span
            className="absolute top-1/2 size-3.5 -translate-1/2 rounded-full bg-accent-strong"
            style={{ left: progress }}
          />
        </span>
        <input
          type="range"
          className="absolute inset-0 h-full w-full cursor-pointer opacity-0"
          min={1}
          max={rows.length}
          value={pos + 1}
          aria-label={t("Jump through new messages")}
          aria-valuetext={at + " · " + detail}
          title={at + " · " + detail}
          onChange={(e) => move(e.currentTarget.valueAsNumber - 1)}
        />
      </span>
      <IconButton
        size="sm"
        icon={ChevronRight}
        label={t("Next new message")}
        disabled={pos === rows.length - 1}
        onClick={() => move(pos + 1)}
      />
      <IconButton size="sm" icon={X} label={t("Hide new message controls")} onClick={dismiss} />
    </div>
  );
}
