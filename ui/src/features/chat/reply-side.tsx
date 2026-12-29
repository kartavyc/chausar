import { createContext, use, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Resizer } from "@/kit";
import { useNarrow } from "@/shell/layout";

type Choice = { token: string; message: string; scope: string };
type Space = {
  reader?: string;
  active?: Choice;
  wide: boolean;
  inspecting: boolean;
  host: HTMLDivElement | null;
  choose: (token: string, message: string) => void;
  release: (token: string) => void;
};
export const ReplySide = createContext<Space | null>(null);
export const ReplyMessage = createContext<string | null>(null);
const min = 352;
const chatMin = 448;
const initial = 456;

/** The chat owns the space, never another copy of a reply. Its contents are a
 * portal from the original message and expire with that message or its reader. */
export function useReplySpace(chat?: string, inspecting = false) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  const status = useStatus();
  const narrow = useNarrow();
  const [choice, select] = useState<Choice>();
  const [host, target] = useState<HTMLDivElement | null>(null);
  const parent = useRef<HTMLDivElement>(null);
  const [width, measure] = useState(0);
  const [preferred, resize] = useState(initial);
  const reader =
    chat && me
      ? JSON.stringify([server.id, ws.id, chat, me.device_id, me.role, me.may, me.workspaces])
      : undefined;
  const scope = status.state === "online" ? reader : undefined;
  const active = choice && scope === choice.scope ? choice : undefined;
  useLayoutEffect(() => {
    const box = parent.current;
    if (!box) return;
    const update = () => measure(box.clientWidth);
    const observer = new ResizeObserver(update);
    observer.observe(box);
    update();
    return () => observer.disconnect();
  }, []);
  const release = useCallback(
    (token: string) => select((old) => (old?.token === token ? undefined : old)),
    [],
  );
  const choose = useCallback(
    (token: string, message: string) => {
      if (scope) select({ scope, token, message });
    },
    [scope],
  );
  const max = width - chatMin - 1;
  const wide = !inspecting && Boolean(scope) && !narrow && max >= min;
  const split = !!active && wide;
  const space: Space = { reader, active, host, choose, release, wide, inspecting };
  const panel = split && (
    <>
      <Resizer
        label={t("Reply width")}
        side="right"
        min={min}
        max={max}
        value={Math.min(preferred, max)}
        initial={initial}
        onChange={resize}
      />
      <div ref={target} style={{ width: Math.min(preferred, max) }} className="min-h-0 shrink-0 bg-surface" />
    </>
  );
  return { parent, split, space, panel, available: width };
}

export function useReplySide() {
  const slot = use(ReplySide);
  const message = use(ReplyMessage);
  const token = useId();
  // While the inspector uses the right edge, show the original reply inline.
  // Retain the virtual row so an edited form survives even far from the viewport.
  const selected = slot?.active?.token === token;
  const active = selected && !slot?.inspecting;
  const release = slot?.release;
  useLayoutEffect(() => {
    if (selected) return () => release?.(token);
  }, [selected, release, token]);
  return {
    keep: slot?.wide && message ? () => slot.choose(token, message) : undefined,
    here: active,
    host: active && slot?.wide ? slot.host : null,
    compact: active && !slot?.wide,
    close: () => release?.(token),
  };
}
