import { useState } from "react";
import type { QueuedMessage } from "@/engine";

type Seen = Pick<QueuedMessage, "text" | "state">;
type Edit = { seen: Seen; text: string };

// A draft belongs to the person who started the edit, including across a reload in this tab.
// Never reconstruct the base from a newer copy of the message.
function recover(key: string, seen: Seen): Edit {
  try {
    const raw = sessionStorage.getItem(key);
    if (raw !== null) {
      const d = JSON.parse(raw);
      if (
        typeof d?.text === "string" &&
        typeof d.seen?.text === "string" &&
        (d.seen.state === "held" || d.seen.state === "after_stop")
      )
        return d;
    }
  } catch {
    // Storage can be disabled.
  }
  return { seen, text: seen.text };
}

export function useQueueDrafts(scope: string) {
  const [open, setOpen] = useState<Map<string, Edit>>(() => new Map());
  const storageKey = (id: string) => JSON.stringify(["queue-edit", scope, id]);
  function change(id: string, edit?: Edit) {
    setOpen((prior) => {
      const next = new Map(prior);
      if (edit) next.set(id, edit);
      else next.delete(id);
      return next;
    });
    try {
      if (edit && edit.text !== edit.seen.text) sessionStorage.setItem(storageKey(id), JSON.stringify(edit));
      else sessionStorage.removeItem(storageKey(id));
    } catch {
      // The editor still works in memory.
    }
  }
  return {
    open,
    begin: (id: string, seen: Seen) => change(id, recover(storageKey(id), seen)),
    change,
    finish: (id: string) => change(id),
  };
}
export type QueueDrafts = ReturnType<typeof useQueueDrafts>;
