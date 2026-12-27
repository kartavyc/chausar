import { Mic } from "lucide-react";
import { useLayoutEffect, useRef } from "react";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { spokenText, type useVoiceCall } from "./voice-call";

type Call = ReturnType<typeof useVoiceCall>;

export function Transcript({ voice: v }: { voice: Call }) {
  const who = useWho();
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
      className="min-h-28 flex-1 space-y-4 overflow-y-auto overscroll-contain px-6 pb-3 text-base leading-relaxed [overflow-wrap:anywhere] narrow:px-3"
    >
      {!v.lines.length && !v.partial && (
        <p className="text-sm text-mute">
          {v.capture === "typing"
            ? t("Only new messages will appear here.")
            : t("Your words appear here after you speak.")}
        </p>
      )}
      {v.lines.map((m) => {
        const text = spokenText(m);
        if (!text) return null;
        const reading = v.reading?.id === m.id && v.speaking && text === v.reading.text ? v.reading : null;
        return (
          <div key={m.id} className="space-y-1">
            <h3
              className={
                who.mine(m.sender)
                  ? "text-xs font-semibold text-fg2"
                  : "text-xs font-semibold text-accent-text"
              }
            >
              {who.actor(m.sender)}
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
    <div aria-hidden className="flex h-24 w-full items-center justify-center text-accent-text">
      <svg viewBox="0 0 286 80" className="w-[min(19rem,86%)] motion-reduce:hidden" fill="currentColor">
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
      <div className="hidden items-center gap-1 motion-reduce:flex">
        <Mic size={18} />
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
