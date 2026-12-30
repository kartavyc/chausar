/**
 * A conversation in memory. Stored messages come from `messages.list`; what is being written right
 * now comes from signals and is laid over them. Signals can be lost, stored messages cannot, so the
 * overlay is only ever used for a message that is still being written.
 */
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import {
  type DeltaSignal,
  type EngineError,
  type Message,
  type Part,
  type PartSignal,
  type RunSignal,
  asError,
  useCall,
  useCurrentServer,
  useEvents,
  useOp,
  useSignal,
  useStatus,
  useWorkspace,
} from "@/engine";

import { staleHelperSignal } from "./provider-help-source";

const PAGE = 40;
export const recentMessages = (conversation_id: string) => ({ conversation_id, limit: PAGE });
const SEEK_PAGE = 100;

/**
 * Parts newer than the stored ones, which of them each item of arriving text belongs to, and pieces
 * that came while something before them was missing.
 */
type Overlay = {
  parts: Map<number, Part>;
  items: Map<string, number>;
  early: DeltaSignal[];
  version: number;
};
const NONE: Part[] = [];

// A signal can arrive before an earlier part. Rendering skips those holes,
// but an inspector link must still point at the engine's original index.
const sparsePositions = new WeakMap<Part[], number[]>();
export function storedPosition(parts: Part[], index: number) {
  return sparsePositions.get(parts)?.[index] ?? index;
}

const isWriting = (p: Part | undefined): p is Extract<Part, { type: "text" | "thinking" }> =>
  p?.type === "text" || p?.type === "thinking";

export class Transcript {
  private byId = new Map<string, Message>();
  private live = new Map<string, Overlay>();
  private erased = new Set<string>();
  private discarded = false;
  private watchers = new Set<() => void>();
  private writers = new Map<string, Set<() => void>>();
  private waiting = false;
  private touched = new Set<string>();
  private mending = new Set<string>();
  private fetch?: (id: string) => Promise<Message>;
  list: Message[] = [];
  /** Everything from the first message on has been loaded. */
  complete = false;

  subscribe = (f: () => void) => {
    this.watchers.add(f);
    return () => void this.watchers.delete(f);
  };
  getList = () => this.list;
  /** How to get one message as the engine has it now. */
  fetchWith(f: (id: string) => Promise<Message>) {
    this.fetch = f;
  }
  has = (id: string) => this.byId.has(id);

  private changed() {
    this.list = [...this.byId.values()].toSorted((a, b) => a.seq - b.seq);
    for (const f of this.watchers) f();
  }

  /** The newest page, as the engine has it now. Newest first. */
  newest(page: Message[], limit = PAGE) {
    const low = page.at(-1)?.seq ?? Infinity;
    const seen = new Set(page.map((m) => m.id));
    const gap = this.list.length > 0 && page.length === limit && !page.some((m) => this.byId.has(m.id));
    for (const m of this.list) {
      // Missing from a page that covers it means deleted; a page that touches nothing we hold
      // means we slept through more than a page, so older ones are fetched again on scrolling up.
      if (gap || ((m.seq >= low || page.length < limit) && !seen.has(m.id))) this.byId.delete(m.id);
    }
    if (page.length < limit) this.complete = true;
    else if (gap) this.complete = false;
    this.put(page);
  }
  older(page: Message[], limit = PAGE) {
    if (page.length < limit) this.complete = true;
    this.put(page);
  }
  async reach(
    target: Message,
    pageBefore: (id: string, limit: number) => Promise<Message[]>,
    signal?: AbortSignal,
  ): Promise<boolean> {
    while (!signal?.aborted && !this.has(target.id) && !this.complete) {
      const first = this.list[0];
      if (!first || first.seq <= target.seq) break;
      const page = await pageBefore(first.id, SEEK_PAGE);
      if (signal?.aborted) return false;
      // A refresh can replace the loaded history while the page is in flight.
      if (!this.has(first.id)) continue;
      this.older(page, SEEK_PAGE);
      if (this.list[0]?.id === first.id) break;
    }
    return !signal?.aborted && this.has(target.id);
  }
  put(messages: Message[]) {
    if (this.discarded) return;
    for (let m of messages) {
      if (this.erased.has(m.id)) continue;
      const old = this.byId.get(m.id);
      if (old && old.updated_at > m.updated_at) continue;
      // A page and a decision read can share a millisecond. An older page
      // cannot reopen a question whose answer or withdrawal we already saw.
      if (old && old.updated_at === m.updated_at && old !== m) {
        const parts = m.parts.map((p, index) => {
          const prior = old.parts[index];
          return p.type === "question" &&
            p.answer == null &&
            !p.gone &&
            prior?.type === "question" &&
            prior.id === p.id &&
            (prior.answer != null || prior.gone)
            ? prior
            : p;
        });
        if (parts.some((p, i) => p !== m.parts[i])) m = { ...m, parts };
      }
      this.byId.set(m.id, m);
      if (m.state !== "writing") {
        this.live.delete(m.id);
        this.cache.delete(m.id);
      } else this.catchUp(m);
      this.touched.add(m.id);
    }
    this.changed();
    this.flush();
  }
  remove(id: string) {
    if (this.byId.delete(id)) this.changed();
  }
  erase(id: string) {
    this.erased.add(id);
    this.live.delete(id);
    this.cache.delete(id);
    this.remove(id);
  }
  discard() {
    this.discarded = true;
    this.complete = true;
    this.byId.clear();
    this.live.clear();
    this.cache.clear();
    this.erased.clear();
    this.changed();
  }

  // --- what is being written ---

  private overlay(id: string): Overlay {
    let o = this.live.get(id);
    if (!o) this.live.set(id, (o = { parts: new Map(), items: new Map(), early: [], version: 0 }));
    o.version++;
    return o;
  }
  /** More text for a part that was announced before it. */
  delta(d: DeltaSignal) {
    if (this.discarded || this.erased.has(d.message_id)) return;
    const o = this.overlay(d.message_id);
    if (!this.add(o, d)) {
      o.early.push(d);
      void this.mend(d.message_id);
    }
    this.touch(d.message_id);
  }
  /** False when something before it has not arrived: this screen opened in the middle, or one was lost. */
  private add(o: Overlay, { message_id, item, at: from, text }: DeltaSignal): boolean {
    const stored = this.byId.get(message_id)?.parts ?? [];
    const at = (i: number) => o.parts.get(i) ?? stored[i];
    let i = o.items.get(item);
    if (i === undefined) {
      // A delta names its item and not its place. The newest text nobody has claimed is its own.
      const taken = new Set(o.items.values());
      i = Math.max(stored.length, ...[...o.parts.keys()].map((k) => k + 1)) - 1;
      while (i >= 0 && (taken.has(i) || !isWriting(at(i)))) i--;
      if (i < 0) return false;
      o.items.set(item, i);
    }
    const part = at(i);
    if (!isWriting(part)) return true;
    if (part.text.length < from) return false;
    // The stored text may already hold this piece, or the start of it.
    if (part.text.length < from + text.length)
      o.parts.set(i, { ...part, text: part.text.slice(0, from) + text });
    return true;
  }
  /** A newer stored copy: keep whichever text is longer, then add what was waiting for it. */
  private catchUp(m: Message) {
    const o = this.live.get(m.id);
    if (!o) return;
    for (const [i, p] of o.parts) {
      const s = m.parts[i];
      if (staleHelperSignal(s, p) || (isWriting(s) && isWriting(p) && s.text.length > p.text.length))
        o.parts.delete(i);
    }
    o.early = o.early.filter((d) => !this.add(o, d));
    o.version++;
  }
  /** The engine saves half-written text every second or two, so the missing words come soon. */
  private async mend(id: string) {
    if (!this.fetch || this.mending.has(id)) return;
    this.mending.add(id);
    for (let i = 0; i < 8 && this.live.get(id)?.early.length; i++) {
      const m = await this.fetch(id).catch(() => null);
      if (m) this.put([m]);
      if (this.live.get(id)?.early.length) await new Promise((r) => setTimeout(r, 500));
    }
    this.mending.delete(id);
  }
  part({ message_id, index, part }: PartSignal) {
    if (this.discarded || this.erased.has(message_id)) return;
    const current = this.live.get(message_id)?.parts.get(index) ?? this.byId.get(message_id)?.parts[index];
    if (staleHelperSignal(current, part)) return;
    if (
      current?.type === "question" &&
      (current.answer != null || current.gone) &&
      part.type === "question" &&
      part.id === current.id &&
      part.answer == null &&
      !part.gone
    )
      return;
    this.overlay(message_id).parts.set(index, part);
    // A decision can arrive while its message is still being written.
    if (
      this.has(message_id) &&
      ((part.type === "question" && part.id.startsWith("qst_")) ||
        (part.type === "card" && part.kind === "approval"))
    )
      this.changed();
    this.touch(message_id);
  }
  /** Many small pieces a second become one redraw a frame, and only of the message they are in. */
  private touch(id: string) {
    this.touched.add(id);
    if (this.waiting) return;
    this.waiting = true;
    requestAnimationFrame(() => {
      this.waiting = false;
      this.flush();
    });
  }
  private flush() {
    const ids = [...this.touched];
    this.touched.clear();
    for (const id of ids) for (const f of this.writers.get(id) ?? []) f();
  }
  onWriting(id: string, f: () => void) {
    const set = this.writers.get(id) ?? new Set();
    this.writers.set(id, set.add(f));
    return () => void set.delete(f);
  }
  private cache = new Map<string, { base: Message; version: number; parts: Part[] }>();
  partsOf(id: string): Part[] {
    const m = this.byId.get(id);
    if (!m) return NONE;
    const o = this.live.get(id);
    if (!o || m.state !== "writing") return m.parts;
    const old = this.cache.get(id);
    if (old && old.base === m && old.version === o.version) return old.parts;
    const parts = [...m.parts];
    for (const [i, p] of o.parts) {
      const stored = parts[i];
      if (stored?.type === "question" && (stored.answer != null || stored.gone)) continue;
      parts[i] = p;
    }
    const out = parts.filter(Boolean);
    if (out.length !== parts.length) {
      const indices: number[] = [];
      parts.forEach((part, index) => {
        if (part) indices.push(index);
      });
      sparsePositions.set(out, indices);
    }
    this.cache.set(id, { base: m, version: o.version, parts: out });
    return out;
  }
}

// Kept while the app is open, so going back to a conversation is instant.
const open = new Map<string, Transcript>();
function transcriptFor(key: string): Transcript {
  let one = open.get(key);
  if (!one) {
    open.set(key, (one = new Transcript()));
    if (open.size > 30) open.delete(open.keys().next().value ?? "");
  }
  return one;
}

/**
 * Answers that were cut off and then written again in full by the same piece of work. The full one
 * says it all, so the first try is folded away. Returns their ids.
 */
export function writtenAgain(messages: Message[]): Set<string> {
  const full = new Set<string>();
  const again = new Set<string>();
  for (const m of messages.toReversed()) {
    if (!m.run_id || m.sender.kind !== "agent") continue;
    if (m.state === "complete") full.add(m.run_id);
    else if (m.state === "failed" && full.has(m.run_id)) again.add(m.id);
  }
  return again;
}

/** Observe the open chat without starting another fetch or live subscription. */
export function useOpenTranscript(conversation: string) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}).data;
  const reader = me?.device_id ?? me?.role ?? "";
  const store = transcriptFor(JSON.stringify([server.id, workspace.id, reader, conversation]));
  const messages = useSyncExternalStore(store.subscribe, store.getList);
  return { store, messages, reader };
}

export function useTranscript(conversation: string) {
  const { store, messages, reader } = useOpenTranscript(conversation);
  const call = useCall();
  const latest = useOp("messages.list", recentMessages(conversation));
  const [older, setOlder] = useState<{ busy: boolean; error: EngineError | null }>({
    busy: false,
    error: null,
  });

  useEffect(() => {
    store.fetchWith((id) => call("messages.get", { id }));
  }, [call, store]);
  useEffect(() => {
    if (latest.data) store.newest(latest.data);
  }, [latest.data, store]);
  useSignal(conversation, (s) => {
    if (s.kind === "delta") store.delta(s.data as DeltaSignal);
    if (s.kind === "part") store.part(s.data as PartSignal);
  });
  // Older messages are not in the live page, so follow changes to them one by one.
  useEvents((e) => {
    if (e.kind === "deleted" && e.topic === "conversations" && e.entity_id === conversation) {
      store.discard();
      return;
    }
    if (e.kind === "deleted" && e.topic === "messages") {
      const chat = (e.data as { conversation_id?: string } | null)?.conversation_id;
      if (chat === conversation || store.has(e.entity_id)) store.erase(e.entity_id);
      return;
    }
    if (e.topic !== "messages" || !e.entity_id || !store.has(e.entity_id)) return;
    const id = e.entity_id;
    if (latest.data?.some((m) => m.id === id)) return;
    call("messages.get", { id }).then(
      (m) => store.put([m]),
      (x) => asError(x).code === "not_found" && store.remove(id),
    );
  });

  const loadOlder = useCallback(async () => {
    const first = store.list[0];
    if (!first || store.complete) return;
    setOlder({ busy: true, error: null });
    try {
      store.older(
        await call("messages.list", { conversation_id: conversation, before: first.id, limit: PAGE }),
      );
      setOlder({ busy: false, error: null });
    } catch (x) {
      setOlder({ busy: false, error: asError(x) });
    }
  }, [call, conversation, store]);

  /** Load back to a message, for search results, replies and pins. */
  const reach = useCallback(
    async (id: string, signal?: AbortSignal): Promise<boolean> => {
      if (signal?.aborted || store.complete || store.has(id)) return !signal?.aborted && store.has(id);
      const target = await call("messages.get", { id }, signal);
      if (target.conversation_id !== conversation) return false;
      return store.reach(
        target,
        (before, limit) => call("messages.list", { conversation_id: conversation, before, limit }, signal),
        signal,
      );
    },
    [call, conversation, store],
  );
  return { store, messages, latest, loadOlder, older, reach, reader };
}

/** The parts of one message, redrawn as they arrive. */
export function useParts(store: Transcript, id: string): Part[] {
  return useSyncExternalStore(
    useCallback((f) => store.onWriting(id, f), [store, id]),
    () => store.partsOf(id),
  );
}

/** What the working agent is doing this moment, in a few words. */
export function useRunStep(conversation: string): Map<string, RunSignal> {
  const connection = useStatus();
  const workspace = useWorkspace().id;
  const [last, setLast] = useState(() => ({
    connection,
    workspace,
    conversation,
    runs: new Map<string, RunSignal>(),
  }));
  // Live step text has no turn number. A reconnect must fall back to
  // the saved plan until this connection observes another step.
  const current = (snapshot: typeof last) =>
    snapshot.connection === connection &&
    snapshot.workspace === workspace &&
    snapshot.conversation === conversation;
  useSignal(conversation, (s) => {
    if (connection.state !== "online" || s.workspace_id !== workspace || s.kind !== "run") return;
    const r = s.data as RunSignal;
    setLast((prior) => {
      const runs = new Map(current(prior) ? prior.runs : undefined);
      return { connection, workspace, conversation, runs: runs.set(r.run_id, r) };
    });
  });
  return current(last) ? last.runs : new Map();
}
