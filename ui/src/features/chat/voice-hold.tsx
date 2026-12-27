import { Mic } from "lucide-react";
import { useLayoutEffect, useRef } from "react";
import { Button } from "@/kit";
import { t } from "@/i18n";
import type { TalkKey } from "./voice-input";
import { useLatest } from "./voice";

type Gesture = number | "Space" | "Enter" | "talk";

/** Only the matching key or pointer released on this button can commit.
 * A click, pointer cancellation, focus loss or interrupted permission prompt
 * cannot finish a turn on the person's behalf. */
export function HoldToTalk({
  talkKey,
  disabled,
  active,
  begin,
  release,
}: {
  talkKey: TalkKey;
  disabled: boolean;
  active: boolean;
  begin: () => void;
  release: (send: boolean) => void;
}) {
  const pressed = useRef<Gesture | null>(null);
  const finish = useLatest(release);
  const cancel = () => {
    if (pressed.current === null) return;
    pressed.current = null;
    finish.current(false);
  };
  const end = (gesture: Gesture, send: boolean) => {
    if (pressed.current !== gesture) return;
    pressed.current = null;
    finish.current(send && !disabled && !document.hidden && document.hasFocus());
  };
  const reset = useLatest(cancel);
  useLayoutEffect(() => {
    const leave = () => reset.current();
    const visibility = () => {
      if (document.hidden) leave();
    };
    window.addEventListener("blur", leave);
    window.addEventListener("pagehide", leave);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      leave();
      window.removeEventListener("blur", leave);
      window.removeEventListener("pagehide", leave);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [reset]);
  useLayoutEffect(() => {
    if (disabled || !active) reset.current();
  }, [disabled, active, reset]);
  const button = useRef<HTMLButtonElement>(null);
  const current = useLatest({ disabled, begin, end, cancel });
  useLayoutEffect(() => {
    if (!talkKey) return;
    const usable = (e: KeyboardEvent) => {
      const element = e.target;
      const dialog = button.current?.closest('[role="dialog"]');
      return (
        e.isTrusted &&
        !e.defaultPrevented &&
        !e.isComposing &&
        !e.metaKey &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.shiftKey &&
        e.key.toUpperCase() === talkKey &&
        !document.hidden &&
        document.hasFocus() &&
        element instanceof HTMLElement &&
        !!dialog &&
        element.closest('[role="dialog"]') === dialog &&
        !element.isContentEditable &&
        !element.closest('input, textarea, select, [role="textbox"], [role="combobox"], [role="menu"]')
      );
    };
    const down = (e: KeyboardEvent) => {
      if (pressed.current === "talk" && !e.repeat && !usable(e)) current.current.cancel();
      if (e.repeat || current.current.disabled || pressed.current !== null || !usable(e)) return;
      e.preventDefault();
      const node = button.current;
      if (!node) return;
      node.focus({ preventScroll: true });
      if (document.activeElement !== node) return;
      pressed.current = "talk";
      current.current.begin();
    };
    const up = (e: KeyboardEvent) => {
      if (pressed.current !== "talk") return;
      const send = usable(e) && e.target === button.current;
      e.preventDefault();
      current.current.end("talk", send);
    };
    const cancelTalk = () => {
      if (pressed.current === "talk") current.current.cancel();
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("compositionstart", cancelTalk);
    window.addEventListener("pointerdown", cancelTalk, true);
    return () => {
      cancelTalk();
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("compositionstart", cancelTalk);
      window.removeEventListener("pointerdown", cancelTalk, true);
    };
  }, [current, talkKey]);
  return (
    <Button
      ref={button}
      data-voice-hold=""
      size="lg"
      kind="primary"
      icon={Mic}
      className="w-52 touch-none select-none"
      aria-keyshortcuts={talkKey ? "Space Enter " + talkKey : "Space Enter"}
      aria-label={t("Hold to talk")}
      aria-pressed={active}
      disabled={disabled}
      onContextMenu={(e) => e.preventDefault()}
      onBlur={cancel}
      onPointerCancel={cancel}
      onLostPointerCapture={cancel}
      onPointerDown={(e) => {
        if (e.button !== 0 || !e.isPrimary || pressed.current !== null || disabled) return;
        e.preventDefault();
        e.currentTarget.focus({ preventScroll: true });
        e.currentTarget.setPointerCapture(e.pointerId);
        pressed.current = e.pointerId;
        begin();
      }}
      onPointerUp={(e) => {
        const hit = document.elementFromPoint(e.clientX, e.clientY);
        end(e.pointerId, e.currentTarget.contains(hit));
      }}
      onKeyDown={(e) => {
        if (e.code !== "Space" && e.code !== "Enter") return;
        if (e.altKey || e.metaKey || e.ctrlKey || e.shiftKey || e.nativeEvent.isComposing) return;
        e.preventDefault();
        if (e.repeat || pressed.current !== null || disabled) return;
        pressed.current = e.code;
        begin();
      }}
      onKeyUp={(e) => {
        if (e.code !== "Space" && e.code !== "Enter") return;
        e.preventDefault();
        end(e.code, e.currentTarget === document.activeElement);
      }}
    >
      {active ? t("Release to send") : t("Hold to talk")}
    </Button>
  );
}
