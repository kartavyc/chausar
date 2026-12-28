import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import { agentWindowId, hasDock } from "./dock-window";
import { draftStore, needsOriginalWindow, useDraftKey } from "./drafts";

// A native chat can be open in several windows. The browser lock owns the
// right to edit, the channel only asks for a handoff and never carries text.
type Writer = {
  listeners: Set<() => void>;
  release?: () => void;
  channel: BroadcastChannel;
  abort: AbortController;
  state: "waiting" | "here" | "busy" | "unavailable";
  unsubscribe: () => void;
};
const held = new Map<string, Writer>();
// A side panel may outlive the composer. It can observe this window's right
// to append to the draft, but must never acquire or keep a lock on its own.
const observers = new Set<() => void>();
function observe(listener: () => void) {
  observers.add(listener);
  return () => {
    observers.delete(listener);
  };
}
function changedWriter() {
  for (const fn of observers) fn();
}
const supportsLocks = () => !!navigator.locks && typeof BroadcastChannel !== "undefined";
export function writableHere(key: string) {
  if (!hasDock() || !supportsLocks()) return true;
  const writer = held.get(key);
  return writer?.state === "here" && writer.listeners.size > 0;
}
export function useWritableHere(key: string) {
  return useSyncExternalStore(observe, () => writableHere(key));
}

function notify(w: Writer, state: Writer["state"]) {
  w.state = state;
  for (const render of w.listeners) render();
  changedWriter();
}
function acquire(key: string, changed: () => void) {
  const existing = held.get(key);
  if (existing) {
    existing.listeners.add(changed);
    changedWriter();
    return existing;
  }
  const source = draftStore(key);
  const name = "chausar.writer." + key;
  const w: Writer = {
    listeners: new Set([changed]),
    channel: new BroadcastChannel(name),
    abort: new AbortController(),
    state: "waiting",
    unsubscribe: source.subscribe(() => releaseUnused(key, w)),
  };
  held.set(key, w);
  const { signal } = w.abort;
  const wait = () => {
    void navigator.locks
      .request(name, { signal }, async () => {
        if (signal.aborted) return;
        // The final storage event from the other window may still be in flight.
        source.refresh?.();
        await new Promise<void>((done) => {
          w.release = done;
          notify(w, "here");
        });
        if (!signal.aborted) wait();
      })
      .catch(() => {
        if (!signal.aborted) notify(w, "unavailable");
      });
  };
  w.channel.onmessage = ({ data }) => {
    if (!w.release) {
      if (data === "busy") notify(w, "busy");
      return;
    }
    if (data !== "take") return;
    if (
      needsOriginalWindow(source.get()) ||
      document.querySelector('[data-chat-recording],[data-draft-busy],[role="dialog"],[role="alertdialog"]')
    ) {
      w.channel.postMessage("busy");
      return;
    }
    // Unmount the editor before granting the other window a write.
    flushSync(() => notify(w, "waiting"));
    w.release();
    w.release = undefined;
  };
  wait();
  return w;
}
function releaseUnused(key: string, w: Writer) {
  if (w.listeners.size || held.get(key) !== w) return;
  // Even after navigation an upload or delivery receipt can still update this
  // draft. Leave the writer here until that finishes or this window closes.
  if (w.release && needsOriginalWindow(draftStore(key).get())) return;
  held.delete(key);
  w.unsubscribe();
  w.channel.close();
  w.abort.abort();
  w.release?.();
}

export function useDraftWriter(chat: string, enabled: boolean) {
  const desktop = hasDock();
  const supported = supportsLocks();
  const separate = desktop && !supported && new URLSearchParams(location.search).get("compact") === "1";
  const windowId = separate && agentWindowId();
  const area = windowId
    ? "dock-window-" + windowId + "-" + chat
    : separate && !chat.startsWith("dock-")
      ? "dock-chat-" + chat
      : chat;
  const key = useDraftKey(area);
  const controlled = desktop && supported && enabled;
  const [current, setCurrent] = useState<{ key: string; state: Writer["state"] }>();
  const writer = useRef<Writer | undefined>(undefined);
  // Returning to a new-chat draft must acquire its lock again.
  if (current && (!controlled || current.key !== key)) setCurrent(undefined);
  useEffect(() => {
    if (!controlled) return;
    const update = () => setCurrent({ key, state: w.state });
    const w = acquire(key, update);
    writer.current = w;
    update();
    return () => {
      writer.current = undefined;
      w.listeners.delete(update);
      releaseUnused(key, w);
      changedWriter();
    };
  }, [key, controlled]);
  const state = current?.key === key ? current.state : "waiting";
  return {
    area,
    separate,
    owns: enabled && (!controlled || state === "here"),
    state,
    take: useCallback(() => writer.current?.channel.postMessage("take"), []),
  };
}
