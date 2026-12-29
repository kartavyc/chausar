import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type RefObject,
  useLayoutEffect,
  useRef,
} from "react";
import { t } from "@/i18n";
import { cx } from "@/kit";
import type { Action } from "./lesson";
import type { Frame } from "./stream";

/** Where the person's pointer and keyboard meet the page. This element stays while the
 * picture inside it is taken away and replaced, so a navigation does not drop the keyboard.
 * It takes focus only on a press, so someone who has moved elsewhere is left there. */
export function Surface({
  frame,
  image,
  title,
  mine,
  interactive,
  driving,
  send,
  children,
}: {
  frame: Frame | null;
  image: RefObject<HTMLImageElement | null>;
  title: string;
  mine: boolean;
  interactive: boolean;
  /** This view drives the page whenever there is a picture to drive. */
  driving: boolean;
  send: (events: unknown[], kind?: Action) => void;
  /** Shown while there is no picture. */
  children: ReactNode;
}) {
  const surface = useRef<HTMLDivElement>(null);
  // A release or a repeat belongs to the document that saw the press, and to no other.
  const keys = useRef(new Map<string, string | undefined>());
  const press = useRef<{ document?: string } | null>(null);
  useLayoutEffect(() => {
    keys.current.clear();
    press.current = null;
  }, [frame?.document, frame?.viewer]);
  const holds = interactive || (!frame && driving);
  /** Screen pixels to page pixels. */
  const at = (e: { clientX: number; clientY: number }) => {
    const r = image.current!.getBoundingClientRect();
    const w = frame?.width ?? r.width;
    const h = frame?.height ?? r.height;
    return {
      x: Math.round(((e.clientX - r.left) / r.width) * w),
      y: Math.round(((e.clientY - r.top) / r.height) * h),
    };
  };
  const mouse = (type: string, e: MouseEvent, clicks = 0) =>
    send(
      [
        {
          kind: "mouse",
          type,
          ...at(e),
          button: type === "mouseMoved" ? "none" : "left",
          clicks,
          buttons: e.buttons,
        },
      ],
      type === "mousePressed" ? "click" : undefined,
    );
  const pressedHere = () => !!press.current && press.current.document === frame?.document;
  const key = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget || !holds) return;
    // Without a picture, Tab is the person leaving. Never keep them waiting here.
    if (e.key === "Tab" && (!mine || !frame)) return;
    e.preventDefault();
    // Nothing typed blind is saved up for a page the person has not seen.
    if (!frame) return;
    const down = e.type === "keydown";
    const held = e.code || e.key;
    if (down && !e.repeat) keys.current.set(held, frame.document);
    else if (!keys.current.has(held) || keys.current.get(held) !== frame.document) return;
    if (!down) keys.current.delete(held);
    const ev: Record<string, unknown> = {
      kind: "key",
      type: down ? "keyDown" : "keyUp",
      key: e.key,
      code: e.code,
      // The page needs the key code for Enter, Tab, Backspace and the arrows to do anything.
      vk: e.keyCode,
      modifiers: (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0),
    };
    if (down && !e.metaKey && !e.ctrlKey) {
      if (e.key.length === 1) ev.text = e.key;
      else if (e.key === "Enter") ev.text = "\r";
    }
    send([ev], down ? (e.key === "Enter" || e.key === "Tab" ? "key" : "input") : undefined);
  };

  return (
    <div
      ref={surface}
      role="group"
      aria-label={t("Live page")}
      tabIndex={holds ? 0 : -1}
      className={cx(
        "relative",
        !frame && "h-full",
        holds && "outline-none focus-visible:ring-2 focus-visible:ring-focus",
        frame && (interactive ? "cursor-default" : "cursor-not-allowed"),
      )}
      onKeyDown={key}
      onKeyUp={key}
      onPaste={(e) => {
        if (interactive && frame && e.target === e.currentTarget)
          send([{ kind: "text", text: e.clipboardData.getData("text") }], "input");
      }}
    >
      {frame ? (
        <img
          key={frame.document}
          ref={image}
          src={`data:image/jpeg;base64,${frame.data}`}
          alt={title}
          draggable={false}
          className="block w-full select-none"
          onMouseDown={(e) => {
            surface.current?.focus({ preventScroll: true });
            press.current = { document: frame.document };
            mouse("mousePressed", e, e.detail);
          }}
          onMouseUp={(e) => {
            if (pressedHere()) mouse("mouseReleased", e, e.detail);
            press.current = null;
          }}
          onMouseMove={(e) => {
            if (interactive && e.buttons && pressedHere()) mouse("mouseMoved", e);
          }}
          onWheel={(e) => send([{ kind: "wheel", ...at(e), dx: e.deltaX, dy: e.deltaY }], "scroll")}
        />
      ) : (
        children
      )}
    </div>
  );
}
