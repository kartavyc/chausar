import { useLayoutEffect, useRef } from "react";
import { messageAuthor } from "./message-author";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import type { useVoiceCall } from "./voice-call";
import { spokenText } from "./voice-playback";

type Call = ReturnType<typeof useVoiceCall>;

export function Transcript({ voice: v }: { voice: Call }) {
  const who = useWho({ showDevice: false });
  const end = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const last = v.lines.at(-1);
  const highlight = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const view = end.current;
    if (!view || !pinned.current) return;
    const reading = highlight.current;
    if (!reading) {
      view.scrollTop = view.scrollHeight;
      return;
    }
    const y = reading.getBoundingClientRect().top - view.getBoundingClientRect().top;
    if (y < 0 || y > view.clientHeight - 48) view.scrollTop += y - view.clientHeight / 3;
  }, [last, v.sentence, v.partial]);
  return (
    <div
      ref={end}
      role="region"
      aria-label={t("Transcript")}
      tabIndex={0}
      onWheel={(e) => {
        if (e.deltaY < 0) pinned.current = false;
      }}
      onTouchMove={() => {
        pinned.current = false;
      }}
      onKeyDown={(e) => {
        if (e.key === "ArrowUp" || e.key === "PageUp") pinned.current = false;
      }}
      onScroll={(e) => {
        const box = e.currentTarget;
        if (box.scrollHeight - box.scrollTop - box.clientHeight < 48) pinned.current = true;
      }}
      className="mt-3 min-h-28 flex-1 space-y-5 overflow-y-auto overscroll-contain px-3 py-3 text-base leading-relaxed [overflow-wrap:anywhere] narrow:px-1"
    >
      {!v.lines.length && !v.partial && (
        <p className="mt-3 text-center text-sm text-mute">
          {v.capture === "typing"
            ? t("Only new messages will appear here.")
            : t("Your words appear here after you speak.")}
        </p>
      )}
      {v.lines.map((m) => {
        const text = spokenText(m);
        if (!text) return null;
        const mine = who.mine(m.sender);
        const reading = v.reading?.id === m.id && v.speaking && text === v.reading.text ? v.reading : null;
        return (
          <div
            key={m.id}
            className={
              mine
                ? "ml-auto w-fit max-w-[88%] space-y-1 rounded-xl bg-wash px-4 py-2.5"
                : "mr-auto max-w-[94%] space-y-1"
            }
          >
            <h3
              className={mine ? "text-xs font-semibold text-fg2" : "text-xs font-semibold text-accent-text"}
            >
              {messageAuthor(m, who.actor)}
            </h3>
            <p className="whitespace-pre-wrap text-read">
              {reading && v.sentence ? (
                <>
                  {text.slice(0, reading.said)}
                  <mark ref={highlight} className="rounded-xs bg-accent-soft font-medium text-accent-text">
                    {text.slice(reading.said, v.sentence.end)}
                  </mark>
                  {text.slice(v.sentence.end)}
                </>
              ) : (
                text
              )}
            </p>
          </div>
        );
      })}
      {v.partial && (
        <p className="text-fg2">
          <span className="mr-2 text-xs font-semibold">{t("Hearing you")}</span>
          {v.partial}
        </p>
      )}
    </div>
  );
}

export function Signal({ levels }: { levels: number[] }) {
  // Empty positions are silence. Reduced motion keeps a single level meter.
  const last = levels.at(-1) ?? 0;
  return (
    <div
      aria-hidden
      className="flex h-10 w-36 shrink-0 items-center justify-center overflow-hidden text-accent-text narrow:w-20"
    >
      <svg viewBox="0 0 286 80" className="w-full motion-reduce:hidden" fill="currentColor">
        {Array.from({ length: 48 }, (_, i) => {
          const height = 4 + (levels[levels.length - 48 + i] ?? 0) * 72;
          return (
            <rect
              key={i}
              x={i * 6}
              y={40 - height / 2}
              rx={2}
              width={4}
              height={height}
              opacity={height === 4 ? 0.48 : 1}
            />
          );
        })}
      </svg>
      <div className="hidden w-full items-center gap-0.5 motion-reduce:flex">
        {Array.from({ length: 24 }, (_, i) => (
          <span
            key={i}
            className="h-5 w-1 rounded-full bg-current"
            style={{ opacity: i < Math.ceil(last * 24) ? 1 : 0.2 }}
          />
        ))}
      </div>
    </div>
  );
}
