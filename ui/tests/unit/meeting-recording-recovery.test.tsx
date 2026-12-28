import { act, type ReactNode, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  type LiveTranscriptState,
  MeetingRecorder,
  type MeetingRecorderStore,
} from "@/features/chat/meeting-recorder";
import { ReviewMeeting } from "@/features/chat/meeting-review";
import { MeetingHost } from "@/features/chat/meeting-host";
import { useMeetingNotes } from "@/features/chat/meetings";
import { RecordingLibrary } from "@/features/settings/recording-library";
import {
  actOnDeviceRecording,
  listDeviceRecordings,
  type Meeting,
  recording,
  recordingSlice,
  savedMeeting,
  savedMeetings,
  saveMeeting,
} from "@/features/chat/meeting-store";
import { RATE } from "@/features/chat/voice";
import { Document } from "./fake-dom";

const SECOND = RATE * 2;

type Props = { children?: ReactNode; [name: string]: unknown };

const { call, on, earHooks, storeApi, speech } = vi.hoisted(() => ({
  call: vi.fn(),
  speech: {
    server: "http://127.0.0.1:4123",
    status: { state: "online" },
    host: false,
    workspace: { id: "ws-1", created_at: 1, state: "active" },
    verify: vi.fn(),
    voice: {} as Record<string, unknown>,
  },
  on: new Map<string, Props>(),
  earHooks: {
    active: null as {
      onLevel: (n: number) => void;
      onFrame?: (samples: Float32Array) => void;
      onEnded?: () => void;
    } | null,
    stopped: 0,
    /** Permission answers to hand out, one per request. Without one the microphone opens at once. */
    requests: [] as Promise<void>[],
  },
  storeApi: {
    meetings: new Map<string, Meeting>(),
    audio: new Map<string, { end: number; blob: Blob }[]>(),
  },
}));

const language = vi.hoisted(() => ({ current: "en" }));

const listeners = new Set<() => void>();
const engine = {
  getStatus: () => speech.status,
  call: speech.verify,
  onStatus(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
};
vi.mock("@/engine", () => ({
  useEngine: () => engine,
  useStatus: () => useSyncExternalStore(engine.onStatus, engine.getStatus),
  useCall: () => call,
  useCurrentServer: () => ({ id: "local", url: speech.server }),
  useWorkspace: () => speech.workspace,
  useHasAll: () => true,
  useOp: (op: string) => {
    if (op === "people.me")
      return { data: { role: "owner", host_owner: speech.host, device_id: speech.host ? null : "dev-1" } };
    if (op === "voice.local_status") {
      return {
        isLoading: false,
        refetch: vi.fn(),
        data: {
          listen: "this_computer",
          ready: true,
          hindi: true,
          missing: [],
          leaves: null,
          keep: false,
          kept: 0,
          ...speech.voice,
        },
      };
    }
    return { data: undefined };
  },
  useAction: () => ({ isPending: false, mutate: vi.fn() }),
}));

vi.mock("@/shell/role", () => ({
  useOwner: () => true,
  useMay: () => speech.status.state === "online",
}));

vi.mock("@/kit/prefs", () => ({
  prefs: { get: () => ({ language: language.current }) },
}));

vi.mock("@/kit", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/kit")>();
  return {
    ...actual,
    prefs: { get: () => ({ language: language.current }) },
    Button: (p: Props) => (on.set(String(p.children), p), null),
    Checkbox: (p: Props) => (on.set(String(p.label), p), null),
    Dialog: (p: Props) => (
      <div>
        {p.children}
        {p.actions as ReactNode}
      </div>
    ),
    Field: (p: Props) => <div>{p.children}</div>,
    Input: (p: Props) => (on.set("input", p), null),
    Row: (p: Props) => (on.set(String(p.title), p), (<li>{p.title as ReactNode}</li>)),
    Spinner: () => null,
    Textarea: (p: Props) => (on.set("textarea", p), null),
    bytes: (n: number) => `${n} B`,
  };
});

vi.mock("@/features/chat/voice", async () => {
  const actual = await vi.importActual<typeof import("@/features/chat/voice")>("@/features/chat/voice");
  class FakeEar {
    onLevel: (n: number) => void = () => {};
    onFrame?: (samples: Float32Array) => void;
    onEnded?: () => void;
    async start() {
      await earHooks.requests.shift();
      earHooks.active = this;
    }
    stop() {
      earHooks.stopped++;
      if (earHooks.active === this) earHooks.active = null;
    }
  }
  return {
    ...actual,
    canRecord: true,
    Ear: FakeEar,
  };
});

function keyOf(m: Pick<Meeting, "scope" | "id">) {
  return JSON.stringify([m.scope, m.id]);
}

function createMemoryStore(): MeetingRecorderStore & {
  meetings: Map<string, Meeting>;
  audio: Map<string, { end: number; blob: Blob }[]>;
  fullAudio: (m: Meeting) => Promise<Blob>;
} {
  const meetings = new Map<string, Meeting>();
  const audio = new Map<string, { end: number; blob: Blob }[]>();
  return {
    meetings,
    audio,
    async save(m: Meeting, piece?: Blob) {
      const k = keyOf(m);
      const prev = meetings.get(k);
      if (
        (prev?.revision ?? 0) !== m.revision - 1 ||
        (prev?.bytes ?? 0) + (piece ? piece.size : 0) !== m.bytes
      ) {
        throw new Error("Meeting changed in another window");
      }
      if (piece) {
        const list = audio.get(k) ?? [];
        list.push({ end: m.bytes, blob: piece });
        audio.set(k, list);
      }
      meetings.set(k, m);
    },
    async slice(m: Meeting, start: number, end: number) {
      if (start < 0 || end < start || end > m.bytes) throw new Error("Incomplete recording");
      const list = audio.get(keyOf(m)) ?? [];
      const parts: Blob[] = [];
      let cursor = start;
      for (const item of list) {
        if (item.end <= start) continue;
        if (cursor >= end) break;
        const pieceStart = item.end - item.blob.size;
        if (pieceStart > cursor || item.end <= cursor) throw new Error("Incomplete recording");
        const from = cursor - pieceStart;
        const to = Math.min(end, item.end) - pieceStart;
        parts.push(from === 0 && to === item.blob.size ? item.blob : item.blob.slice(from, to));
        cursor = Math.min(end, item.end);
      }
      if (cursor !== end) throw new Error("Incomplete recording");
      return new Blob(parts);
    },
    async fullAudio(m: Meeting) {
      const list = audio.get(keyOf(m)) ?? [];
      return new Blob(list.map((p) => p.blob));
    },
  };
}

function tone(seconds: number, amplitude = 0.25): Float32Array {
  const count = Math.round(seconds * RATE);
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i++) samples[i] = amplitude * ((i % 7) / 7 - 0.5);
  return samples;
}

function silence(seconds: number): Float32Array {
  return new Float32Array(Math.round(seconds * RATE));
}

function decodedWavPcmBytes(audioBase64: string): number {
  const raw = Uint8Array.from(atob(audioBase64), (c) => c.charCodeAt(0));
  expect(String.fromCharCode(...raw.slice(0, 4))).toBe("RIFF");
  const view = new DataView(raw.buffer, raw.byteOffset, raw.byteLength);
  expect(view.getUint32(40, true)).toBe(raw.length - 44);
  return raw.length - 44;
}

function deferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush(turns = 4) {
  for (let i = 0; i < turns; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

function makeFakeDocument() {
  const doc = new Document();
  const create = doc.createElement.bind(doc);
  doc.createElement = (tag: string) => {
    const el = create(tag);
    if (tag.toLowerCase() === "select") (el as unknown as { options: unknown[] }).options = [];
    return el;
  };
  return doc;
}

function blankMeeting(overrides: Partial<Meeting> = {}): Meeting {
  return {
    scope: '["desktop","ws-1","dev-1"]',
    id: "mtg-1",
    started: 1_700_000_000_000,
    title: "Weekly standup",
    notes: "",
    bytes: 0,
    heard: 0,
    finished: false,
    revision: 0,
    ...overrides,
  };
}

/** Minimal in-memory IndexedDB supporting the exact key-range cursor and store calls in meeting-store.ts. */
function installFakeIndexedDb() {
  const stores = {
    meetings: new Map<string, { key: unknown; value: unknown }>(),
    audio: new Map<string, { key: unknown; value: unknown }>(),
  };

  function cmpKey(a: unknown, b: unknown): number {
    if (a === b) return 0;
    if (Array.isArray(a) && Array.isArray(b)) {
      const len = Math.min(a.length, b.length);
      for (let i = 0; i < len; i++) {
        const d = cmpKey(a[i], b[i]);
        if (d !== 0) return d;
      }
      return a.length - b.length;
    }
    if (Array.isArray(a) && !Array.isArray(b)) return 1;
    if (!Array.isArray(a) && Array.isArray(b)) return -1;
    if (typeof a === "number" && typeof b === "number") return a - b;
    // IndexedDB compares string keys by code unit, including a trailing NUL.
    return String(a) < String(b) ? -1 : 1;
  }

  class FakeKeyRange {
    constructor(
      readonly lower: unknown,
      readonly upper: unknown,
      readonly lowerOpen = false,
      readonly upperOpen = false,
    ) {}
    includes(key: unknown): boolean {
      const lo = cmpKey(key, this.lower);
      if (this.lowerOpen ? lo <= 0 : lo < 0) return false;
      const hi = cmpKey(key, this.upper);
      if (this.upperOpen ? hi >= 0 : hi > 0) return false;
      return true;
    }
    static bound(lower: unknown, upper: unknown, lowerOpen = false, upperOpen = false) {
      return new FakeKeyRange(lower, upper, lowerOpen, upperOpen);
    }
  }

  function entriesFor(name: "meetings" | "audio", range?: FakeKeyRange) {
    return [...stores[name].values()]
      .filter((entry) => (!range ? true : range.includes(entry.key)))
      .sort((a, b) => cmpKey(a.key, b.key));
  }

  const fakeIdb = {
    open() {
      const req: {
        result?: unknown;
        onupgradeneeded?: () => void;
        onsuccess?: () => void;
        onerror?: () => void;
      } = {};
      const db = {
        close() {},
        createObjectStore() {},
        transaction(_names: string[], _mode: IDBTransactionMode) {
          let aborted = false;
          let pending = 0;
          let completed = false;
          const finish = () => {
            if (completed) return;
            completed = true;
            if (aborted) tx.onabort?.();
            else tx.oncomplete?.();
          };
          const schedule = (fn: () => void) => {
            pending++;
            queueMicrotask(() => {
              if (!aborted) fn();
              pending--;
              if (pending === 0) queueMicrotask(finish);
            });
          };
          const makeStore = (name: "meetings" | "audio") => ({
            transaction: null as unknown as typeof tx,
            get(key: unknown) {
              const r: { result?: unknown; onsuccess?: () => void } = {};
              schedule(() => {
                r.result = stores[name].get(JSON.stringify(key))?.value;
                r.onsuccess?.();
              });
              return r;
            },
            getAll(range?: FakeKeyRange) {
              const r: { result?: unknown[]; onsuccess?: () => void } = {};
              schedule(() => {
                r.result = entriesFor(name, range).map((e) => e.value);
                r.onsuccess?.();
              });
              return r;
            },
            count(range?: FakeKeyRange) {
              const r: { result?: number; onsuccess?: () => void } = {};
              schedule(() => {
                r.result = entriesFor(name, range).length;
                r.onsuccess?.();
              });
              return r;
            },
            put(value: Meeting) {
              const r: { onsuccess?: () => void } = {};
              const key = [value.scope, value.id];
              schedule(() => {
                stores[name].set(JSON.stringify(key), { key, value });
                r.onsuccess?.();
              });
              return r;
            },
            add(value: unknown, key: unknown) {
              const r: { onsuccess?: () => void } = {};
              schedule(() => {
                stores[name].set(JSON.stringify(key), { key, value });
                r.onsuccess?.();
              });
              return r;
            },
            delete(target: unknown) {
              const r: { onsuccess?: () => void } = {};
              schedule(() => {
                if (target instanceof FakeKeyRange) {
                  for (const [k, entry] of stores[name].entries()) {
                    if (target.includes(entry.key)) stores[name].delete(k);
                  }
                } else {
                  stores[name].delete(JSON.stringify(target));
                }
                r.onsuccess?.();
              });
              return r;
            },
            openCursor(range?: FakeKeyRange) {
              const r: { result?: unknown; onsuccess?: () => void } = {};
              const list = entriesFor(name, range);
              let idx = 0;
              const step = () => {
                schedule(() => {
                  const item = list[idx];
                  if (!item) {
                    r.result = null;
                    r.onsuccess?.();
                    return;
                  }
                  r.result = {
                    key: item.key,
                    value: item.value,
                    continue: () => {
                      idx++;
                      step();
                    },
                  };
                  r.onsuccess?.();
                });
              };
              step();
              return r;
            },
          });
          const tx = {
            error: null as Error | null,
            onabort: undefined as (() => void) | undefined,
            oncomplete: undefined as (() => void) | undefined,
            abort() {
              aborted = true;
              queueMicrotask(finish);
            },
            objectStore(name: "meetings" | "audio") {
              const s = makeStore(name);
              s.transaction = tx;
              return s;
            },
          };
          return tx;
        },
      };
      req.result = db;
      queueMicrotask(() => req.onsuccess?.());
      return req;
    },
  };

  vi.stubGlobal("indexedDB", fakeIdb);
  vi.stubGlobal("IDBKeyRange", FakeKeyRange);
  return { stores };
}

describe("local recording library (RZ-165)", () => {
  afterEach(() => vi.unstubAllGlobals());

  it.each([
    ["en", "Delete recording", "Delete permanently", "Cancel", "Recording deleted from this device."],
    ["hi", "रिकॉर्डिंग मिटाएँ", "हमेशा के लिए मिटाएँ", "रद्द करें", "रिकॉर्डिंग इस डिवाइस से मिटा दी गई।"],
  ] as const)(
    "waits for confirmation before removing the reviewed recording (%s)",
    async (lang, remove, confirm, cancel, deleted) => {
      installFakeIndexedDb();
      language.current = lang;
      on.clear();
      vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
      const doc = makeFakeDocument();
      vi.stubGlobal("document", doc);
      vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
      doc.defaultView = window;
      const root = createRoot(doc.body as never);
      const item = blankMeeting({ revision: 1, bytes: 2 });
      const hide = vi.fn();
      const removed = vi.fn();
      const press = async (name: string, action = "onClick") => {
        await act(async () => {
          (on.get(name)![action] as () => void)();
          await flush();
        });
      };
      try {
        await saveMeeting(item, new Blob([new Uint8Array(2)]));
        await act(async () => {
          root.render(
            <RecordingLibrary scope={item.scope} canAct={() => true} close={hide} removed={removed} />,
          );
          await flush();
        });
        await press(item.title, "onOpen");
        expect(on.has(confirm)).toBe(false);
        await press(remove);
        await press(cancel);
        expect(await savedMeeting(item.scope, item.id)).toEqual(item);
        expect(removed).not.toHaveBeenCalled();
        await press(remove);
        await press(confirm);
        expect(await savedMeeting(item.scope, item.id)).toBeUndefined();
        expect(removed).toHaveBeenCalledOnce();
        expect(doc.body.textContent).toContain(deleted);
        expect(hide).not.toHaveBeenCalled();
      } finally {
        await act(async () => root.unmount());
        language.current = "en";
      }
    },
  );

  it("exports ordered bytes and removes only the reviewed device's copy", async () => {
    installFakeIndexedDb();
    const mine = blankMeeting({ revision: 1, bytes: 2 });
    const later = { ...mine, revision: 2, bytes: 4, notes: "Private transcript" };
    const theirs = { ...mine, scope: '["desktop","ws-1","dev-2"]' };
    await saveMeeting(mine, new Blob([new Uint8Array([1, 2])]));
    await saveMeeting(later, new Blob([new Uint8Array([3, 4])]));
    await saveMeeting(theirs, new Blob([new Uint8Array([5, 6])]));
    await saveMeeting(blankMeeting({ id: "private-notes", revision: 1, online: true }));

    const { items, unreadable } = await listDeviceRecordings(mine.scope);
    expect(unreadable).toBe(false);
    expect(items).toHaveLength(1);
    expect(items[0]).not.toHaveProperty("notes");
    const reviewed = items[0]!;
    const signal = new AbortController().signal;
    await expect(actOnDeviceRecording(theirs.scope, reviewed, "export", signal)).rejects.toMatchObject({
      issue: "changed",
    });
    await expect(actOnDeviceRecording(theirs.scope, reviewed, "remove", signal)).rejects.toMatchObject({
      issue: "changed",
    });
    const pcm = (await actOnDeviceRecording(mine.scope, reviewed, "export", signal))!;
    expect([...new Uint8Array(await pcm.arrayBuffer())]).toEqual([1, 2, 3, 4]);
    await actOnDeviceRecording(mine.scope, reviewed, "remove", signal);
    expect(await savedMeeting(mine.scope, mine.id)).toBeUndefined();
    expect((await recording(mine)).size).toBe(0);
    expect(await savedMeeting(theirs.scope, theirs.id)).toEqual(theirs);
    expect((await recording(theirs)).size).toBe(2);
    expect(await savedMeeting(mine.scope, "private-notes")).toMatchObject({ online: true });
    await expect(actOnDeviceRecording(mine.scope, reviewed, "remove", signal)).rejects.toMatchObject({
      issue: "changed",
    });
    await expect(saveMeeting({ ...later, revision: 3 })).rejects.toThrow();
  });

  it("rejects a stale review and refuses corrupt audio even when its length matches", async () => {
    const { stores } = installFakeIndexedDb();
    const initial = blankMeeting({ revision: 1, bytes: 2 });
    const next = { ...initial, revision: 2, bytes: 4 };
    const signal = new AbortController().signal;
    await saveMeeting(initial, new Blob([new Uint8Array(2)]));
    const [stale] = (await listDeviceRecordings(initial.scope)).items;
    await saveMeeting(next, new Blob([new Uint8Array(2)]));
    for (const action of ["remove", "export"] as const) {
      await expect(actOnDeviceRecording(initial.scope, stale!, action, signal)).rejects.toMatchObject({
        issue: "changed",
      });
    }
    const [current] = (await listDeviceRecordings(initial.scope)).items;
    stores.audio.delete(JSON.stringify([initial.scope, initial.id, 2]));
    const badKey = [initial.scope, initial.id, 3];
    stores.audio.set(JSON.stringify(badKey), { key: badKey, value: new Blob([new Uint8Array(2)]) });
    await expect(actOnDeviceRecording(initial.scope, current!, "export", signal)).rejects.toMatchObject({
      issue: "audio",
    });
    await expect(
      actOnDeviceRecording(initial.scope, current!, "remove", AbortSignal.abort()),
    ).rejects.toMatchObject({ name: "AbortError" });
    expect(await savedMeeting(initial.scope, initial.id)).toEqual(next);
    await actOnDeviceRecording(initial.scope, current!, "remove", signal);
    expect(stores.audio.size).toBe(0);
  });

  it("reports damaged metadata without discarding readable entries and propagates local storage errors", async () => {
    const { stores } = installFakeIndexedDb();
    const healthy = blankMeeting({ revision: 1, bytes: 2 });
    await saveMeeting(healthy, new Blob([new Uint8Array(2)]));
    const key = [healthy.scope, "bad"];
    stores.meetings.set(JSON.stringify(key), {
      key,
      value: { scope: healthy.scope, id: "bad", revision: "bad" },
    });
    expect(await listDeviceRecordings(healthy.scope)).toMatchObject({
      items: [{ id: healthy.id }],
      unreadable: true,
    });
    vi.stubGlobal("indexedDB", {
      open: () => {
        throw new Error("Storage unavailable");
      },
    });
    await expect(listDeviceRecordings(healthy.scope)).rejects.toThrow("Storage unavailable");
  });
});

describe("meeting recording offline recovery (RZ-164)", () => {
  let root: ReturnType<typeof createRoot> | null = null;
  let fakeDoc: Document | null = null;

  beforeEach(() => {
    language.current = "en";
    on.clear();
    call.mockReset();
    earHooks.active = null;
    earHooks.stopped = 0;
    earHooks.requests.length = 0;
    speech.server = "http://127.0.0.1:4123";
    speech.voice = {};
    speech.status = { state: "online" };
    speech.host = false;
    speech.workspace = { id: "ws-1", created_at: 1, state: "active" };
    speech.verify.mockReset().mockImplementation(async (op: string) => {
      if (op === "people.me") return { role: "owner", host_owner: speech.host };
      if (op === "workspaces.list") return [speech.workspace];
      if (op === "voice.local_status")
        return { listen: "this_computer", ready: true, keep: false, hindi: true, ...speech.voice };
      throw new Error("Unexpected operation");
    });
    storeApi.meetings.clear();
    storeApi.audio.clear();
  });

  afterEach(async () => {
    if (root) {
      await act(async () => root?.unmount());
      root = null;
      fakeDoc = null;
    }
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("retries only missing transcript chunks while recording continues and preserves order without duplicates", async () => {
    const store = createMemoryStore();
    const statuses: LiveTranscriptState[] = [];
    const savedSnapshots: Meeting[] = [];
    const doneCalls: { meeting: Meeting; failed: boolean }[] = [];

    const chunk2Gate = deferred<string>();
    const transcribe = vi
      .fn<(audioBase64: string, signal: AbortSignal) => Promise<string>>()
      .mockResolvedValueOnce("Opening")
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce("Budget review")
      .mockReturnValueOnce(chunk2Gate.promise)
      .mockResolvedValueOnce("Action items");

    const recorder = new MeetingRecorder(
      blankMeeting(),
      {
        level: () => {},
        saved: (m) => savedSnapshots.push(m),
        transcription: (s) => statuses.push(s),
        done: (meeting, failed) => doneCalls.push({ meeting, failed }),
      },
      {
        store,
        live: { language: "en", transcribe },
      },
    );

    // Seconds 1..4: audio commits, but first chunk threshold (5s) has not been reached.
    for (let s = 0; s < 4; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(transcribe).not.toHaveBeenCalled();
    expect(savedSnapshots.at(-1)?.bytes).toBe(4 * SECOND);

    // Second 5: first 5s chunk transcribes and commits.
    recorder.push(tone(1));
    await flush();
    expect(transcribe).toHaveBeenCalledTimes(1);
    expect(savedSnapshots.at(-1)).toMatchObject({
      bytes: 5 * SECOND,
      heard: 5 * SECOND,
      notes: "[00:00] Opening",
    });

    // Seconds 6..26: second chunk (5s..15s) fails offline at 15s, but recording keeps saving audio.
    for (let s = 0; s < 21; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(transcribe).toHaveBeenCalledTimes(2);
    expect(statuses.at(-1)).toEqual({ transcribing: false, paused: true });
    expect(savedSnapshots.at(-1)).toMatchObject({
      bytes: 26 * SECOND,
      heard: 5 * SECOND,
      notes: "[00:00] Opening",
    });
    expect(doneCalls).toHaveLength(0);

    // While recording continues, trigger retry twice concurrently: only ONE drain loop runs.
    const retryA = recorder.retryTranscription();
    const retryB = recorder.retryTranscription();
    await flush();
    expect(transcribe).toHaveBeenCalledTimes(4);
    expect(savedSnapshots.at(-1)).toMatchObject({
      bytes: 26 * SECOND,
      heard: 15 * SECOND,
      notes: "[00:00] Opening\n[00:05] Budget review",
    });

    // Recording continues past 35s while chunk 2 (15s..25s) is still in flight.
    for (let s = 0; s < 9; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(savedSnapshots.at(-1)?.bytes).toBe(35 * SECOND);
    expect(transcribe).toHaveBeenCalledTimes(4);

    // Resolve chunk 2 -> drain automatically catches up chunk 3 (25s..35s) in exact order.
    chunk2Gate.resolve("Launch date");
    await Promise.all([retryA, retryB]);
    await flush();

    expect(transcribe).toHaveBeenCalledTimes(5);
    expect(statuses.at(-1)).toEqual({ transcribing: false, paused: false });
    expect(savedSnapshots.at(-1)).toMatchObject({
      bytes: 35 * SECOND,
      heard: 35 * SECOND,
      notes: "[00:00] Opening\n[00:05] Budget review\n[00:15] Launch date\n[00:25] Action items",
    });

    // Verify exact chunk byte sizes: 5s once, 10s failed, 10s retried, 10s, 10s. Chunk 0 was never re-sent.
    expect(transcribe.mock.calls.map(([b64]) => decodedWavPcmBytes(b64))).toEqual([
      5 * SECOND,
      10 * SECOND,
      10 * SECOND,
      10 * SECOND,
      10 * SECOND,
    ]);

    // Stop cleanly and confirm persisted meeting has exact ordered notes and revision continuity.
    recorder.stop();
    await flush();
    expect(doneCalls).toHaveLength(1);
    expect(doneCalls[0]?.failed).toBe(false);
    expect(doneCalls[0]?.meeting).toMatchObject({
      finished: true,
      bytes: 35 * SECOND,
      heard: 35 * SECOND,
      notes: "[00:00] Opening\n[00:05] Budget review\n[00:15] Launch date\n[00:25] Action items",
    });
  });

  it("aborts a stalled live request on interruption, recovers remaining chunks without re-sending earlier ones, and drafts once", async () => {
    installFakeIndexedDb();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    fakeDoc = makeFakeDocument();
    vi.stubGlobal("document", fakeDoc);
    vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:test-audio");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    fakeDoc.defaultView = window;
    root = createRoot(fakeDoc.body as never);

    const stalled = deferred<string>();
    const signals: AbortSignal[] = [];
    const liveTranscribe = vi
      .fn<(audioBase64: string, signal: AbortSignal) => Promise<string>>()
      .mockImplementationOnce(async (_b64, signal) => {
        signals.push(signal);
        return "Opening";
      })
      .mockImplementationOnce((_b64, signal) => {
        signals.push(signal);
        return stalled.promise;
      });

    let finishedMeeting: Meeting | undefined;
    const recorder = new MeetingRecorder(
      blankMeeting({ id: "mtg-interrupted" }),
      {
        level: () => {},
        saved: () => {},
        done: (m) => {
          finishedMeeting = m;
        },
      },
      { live: { language: "en", transcribe: liveTranscribe } },
    );

    // Record 18 seconds: chunk 0 (5s) succeeds, chunk 1 (10s) stalls at 15s, 3 more seconds commit.
    for (let s = 0; s < 18; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(liveTranscribe).toHaveBeenCalledTimes(2);
    expect(signals[1]?.aborted).toBe(false);

    // Interrupt recording (simulating reload/pagehide); stalled request is aborted and late reply is ignored.
    recorder.stop(true);
    expect(signals[1]?.aborted).toBe(true);
    stalled.resolve("Stale duplicate");
    await flush();

    expect(finishedMeeting).toMatchObject({
      finished: false,
      bytes: 18 * SECOND,
      heard: 5 * SECOND,
      notes: "[00:00] Opening",
    });

    // Reopen the interrupted meeting in ReviewMeeting: only the remaining [5s..18s] is transcribed.
    call.mockResolvedValueOnce({ text: "Recovered remainder @team" });
    const drafts: string[] = [];
    await act(async () => {
      root!.render(
        <ReviewMeeting
          meeting={finishedMeeting!}
          local
          back={() => {}}
          add={(words) => drafts.push(words)}
        />,
      );
      await flush();
    });

    expect(on.has("Resume transcription")).toBe(true);
    expect(on.has("Transcribe on this computer")).toBe(false);
    await act(async () => {
      (on.get("Resume transcription")!.onClick as () => void)();
      await flush();
    });

    expect(call).toHaveBeenCalledTimes(1);
    const [op, payload] = call.mock.calls[0] as [string, { audio: string; language: string }];
    expect(op).toBe("voice.hear_local");
    expect(payload.language).toBe("en");
    expect(decodedWavPcmBytes(payload.audio)).toBe(13 * SECOND);
    expect(on.get("textarea")?.value).toBe("[00:00] Opening\n[00:05] Recovered remainder @team");

    // Rapid double-click on Draft follow-up produces exactly ONE ordered draft and neutralizes @mentions.
    const clickDraft = on.get("Draft follow-up")!.onClick as () => void;
    await act(async () => {
      clickDraft();
      clickDraft();
    });
    expect(drafts).toHaveLength(1);
    expect(drafts[0]).toContain("> [00:00] Opening\n> [00:05] Recovered remainder ＠team");
    expect(drafts[0]).not.toContain("Stale duplicate");
  });

  it("keeps audio recording when a transcript metadata save fails and catches up cleanly on retry", async () => {
    const store = createMemoryStore();
    let failNextMetadataSave = true;
    const wrappedStore: MeetingRecorderStore = {
      slice: store.slice,
      async save(m, piece) {
        if (!piece && failNextMetadataSave) {
          failNextMetadataSave = false;
          throw new Error("Transient IDB metadata write error");
        }
        return store.save(m, piece);
      },
    };
    const transcribe = vi
      .fn<(audioBase64: string, signal: AbortSignal) => Promise<string>>()
      .mockResolvedValueOnce("First attempt")
      .mockResolvedValueOnce("First recovered")
      .mockResolvedValueOnce("Second part");
    const states: LiveTranscriptState[] = [];
    let latest: Meeting | undefined;

    const recorder = new MeetingRecorder(
      blankMeeting({ id: "mtg-meta-fail" }),
      {
        level: () => {},
        saved: (m) => {
          latest = m;
        },
        transcription: (s) => states.push(s),
        done: (m) => {
          latest = m;
        },
      },
      { store: wrappedStore, live: { language: "en", transcribe } },
    );

    // 5s triggers chunk 0, whose metadata save fails -> transcription pauses, audio continues to 15s.
    for (let s = 0; s < 15; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(states.at(-1)).toEqual({ transcribing: false, paused: true });
    expect(latest).toMatchObject({ bytes: 15 * SECOND, heard: 0, notes: "" });

    // Retrying transcribes [0..5s] and [5..15s] in order with valid revision continuity.
    await recorder.retryTranscription();
    await flush();
    expect(latest).toMatchObject({
      bytes: 15 * SECOND,
      heard: 15 * SECOND,
      notes: "[00:00] First recovered\n[00:05] Second part",
    });
    expect(transcribe.mock.calls.map(([b64]) => decodedWavPcmBytes(b64))).toEqual([
      5 * SECOND,
      5 * SECOND,
      10 * SECOND,
    ]);
  });

  it("skips digital silence chunks without calling transcription and treats a sub-200ms tail as complete", async () => {
    installFakeIndexedDb();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    fakeDoc = makeFakeDocument();
    vi.stubGlobal("document", fakeDoc);
    vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:test-audio");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    fakeDoc.defaultView = window;
    root = createRoot(fakeDoc.body as never);

    const transcribe = vi
      .fn<(audioBase64: string, signal: AbortSignal) => Promise<string>>()
      .mockResolvedValueOnce("Spoken second block");

    let finishedMeeting: Meeting | undefined;
    const recorder = new MeetingRecorder(
      blankMeeting({ id: "mtg-silence" }),
      {
        level: () => {},
        saved: () => {},
        done: (m) => {
          finishedMeeting = m;
        },
      },
      { live: { language: "en", transcribe } },
    );

    // First 5s are pure digital silence; next 10s have speech; trailing 0.1s (< 0.2s) on stop.
    for (let s = 0; s < 5; s++) {
      recorder.push(silence(1));
      await flush();
    }
    expect(transcribe).not.toHaveBeenCalled();

    for (let s = 0; s < 10; s++) {
      recorder.push(tone(1));
      await flush();
    }
    expect(transcribe).toHaveBeenCalledTimes(1);
    expect(decodedWavPcmBytes(transcribe.mock.calls[0]![0])).toBe(10 * SECOND);

    recorder.push(tone(0.1));
    recorder.stop();
    await flush();

    expect(finishedMeeting).toMatchObject({
      bytes: 15 * SECOND + Math.round(0.1 * RATE) * 2,
      heard: 15 * SECOND,
      notes: "[00:05] Spoken second block",
    });

    await act(async () => {
      root!.render(<ReviewMeeting meeting={finishedMeeting!} local back={() => {}} add={() => {}} />);
      await flush();
    });
    expect(on.has("Resume transcription")).toBe(false);
    expect(call).not.toHaveBeenCalled();
  });

  it("slices exact byte ranges in meeting-store and rejects gaps or truncation", async () => {
    const { stores } = installFakeIndexedDb();
    let m = blankMeeting({ id: "mtg-slice" });

    // Commit three 1-second pieces with distinct byte markers (1, 2, 3).
    for (const marker of [1, 2, 3]) {
      const piece = new Blob([new Uint8Array(SECOND).fill(marker)]);
      m = { ...m, revision: m.revision + 1, bytes: m.bytes + piece.size };
      await saveMeeting(m, piece);
    }

    const full = await recording(m);
    expect(full.size).toBe(3 * SECOND);

    // Slice across piece 1 and piece 2 at mid-piece boundaries.
    const mid = await recordingSlice(m, SECOND / 2, (SECOND * 5) / 2);
    const bytes = new Uint8Array(await mid.arrayBuffer());
    expect(bytes.length).toBe(2 * SECOND);
    expect(bytes[0]).toBe(1);
    expect(bytes[SECOND / 2 - 1]).toBe(1);
    expect(bytes[SECOND / 2]).toBe(2);
    expect(bytes[(SECOND * 3) / 2 - 1]).toBe(2);
    expect(bytes[(SECOND * 3) / 2]).toBe(3);

    // Corrupt by removing the middle piece -> recordingSlice must reject.
    stores.audio.delete(JSON.stringify([m.scope, m.id, 2 * SECOND]));
    await expect(recordingSlice(m, 0, 3 * SECOND)).rejects.toThrow();
  });

  it.each(["en", "hi"] as const)(
    "drives Meetings UI offline retry while recording continues and preserves order (%s)",
    async (lang) => {
      installFakeIndexedDb();
      language.current = lang;
      vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
      fakeDoc = makeFakeDocument();
      vi.stubGlobal("document", fakeDoc);
      vi.stubGlobal(
        "window",
        Object.assign(new EventTarget(), {
          HTMLIFrameElement: class {},
          __CHAUSAR__: { url: "http://127.0.0.1:4123" },
          location: { origin: "http://127.0.0.1:4123" },
        }),
      );
      vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:test-audio");
      vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
      fakeDoc.defaultView = window;
      root = createRoot(fakeDoc.body as never);

      const drafts: string[] = [];
      let openMenu: (() => void) | undefined;

      function Host() {
        const notes = useMeetingNotes((words) => drafts.push(words));
        openMenu = notes?.item.onSelect;
        return <>{notes?.dialog}</>;
      }

      const words =
        lang === "hi"
          ? {
              agree: "सभी ने रिकॉर्डिंग के लिए सहमति दी है।",
              live: "रिकॉर्डिंग के दौरान इसी कंप्यूटर पर आवाज़ को लिखें",
              record: "बैठक रिकॉर्ड करें",
              paused: "आवाज़ को लिखना रुक गया। इस डिवाइस पर रिकॉर्डिंग जारी है।",
              retry: "फिर से लिखें",
              stop: "रिकॉर्डिंग रोकें",
              resume: "लिखना जारी रखें",
              draft: "अगले संदेश का ड्राफ़्ट बनाएँ",
            }
          : {
              agree: "Everyone has agreed to be recorded.",
              live: "Transcribe on this computer while recording",
              record: "Record meeting",
              paused: "Transcription paused. Recording continues on this device.",
              retry: "Retry transcription",
              stop: "Stop recording",
              resume: "Resume transcription",
              draft: "Draft follow-up",
            };

      call
        .mockResolvedValueOnce({ text: "Part one" })
        .mockRejectedValueOnce(new Error("offline"))
        .mockResolvedValueOnce({ text: "Part two" })
        .mockResolvedValueOnce({ text: "Part three" })
        .mockResolvedValueOnce({ text: "Tail part" });

      await act(async () => {
        root!.render(<Host />);
        await flush();
      });
      await act(async () => {
        openMenu?.();
        await flush();
      });

      // Live transcription is opt-in (unchecked by default so privacy-first audio-only recordings stay silent).
      expect(on.get(words.live)?.checked).toBe(false);
      await act(async () => {
        (on.get(words.agree)!.onChange as (v: boolean) => void)(true);
        (on.get(words.live)!.onChange as (v: boolean) => void)(true);
      });
      await act(async () => {
        (on.get(words.record)!.onClick as () => void)();
        await flush();
      });
      expect(earHooks.active).not.toBeNull();

      // Feed 27 seconds: 5s succeeds, 5s..15s fails offline at 15s, recording continues to 27s.
      for (let s = 0; s < 27; s++) {
        await act(async () => {
          earHooks.active?.onFrame?.(tone(1));
          await flush();
        });
      }

      expect(fakeDoc.body.textContent).toContain("00:27");
      expect(fakeDoc.body.textContent).toContain(words.paused);
      expect(fakeDoc.body.textContent).toContain("[00:00] Part one");
      expect(on.has(words.retry)).toBe(true);
      expect(call).toHaveBeenCalledTimes(2);

      // Click Retry twice while recording is still active -> catches up ONLY [5..15s] and [15..25s].
      const clickRetry = on.get(words.retry)!.onClick as () => void;
      await act(async () => {
        clickRetry();
        clickRetry();
        await flush();
      });

      expect(fakeDoc.body.textContent).not.toContain(words.paused);
      expect(fakeDoc.body.textContent).toContain("[00:00] Part one\n[00:05] Part two\n[00:15] Part three");
      expect(call).toHaveBeenCalledTimes(4);

      // Stop recording -> opens ReviewMeeting with the 2s remaining tail [25..27s].
      await act(async () => {
        (on.get(words.stop)!.onClick as () => void)();
        await flush();
      });
      expect(on.has(words.resume)).toBe(true);
      await act(async () => {
        (on.get(words.resume)!.onClick as () => void)();
        await flush();
      });

      expect(call).toHaveBeenCalledTimes(5);
      expect(
        call.mock.calls.map(([op, input]) => [op, decodedWavPcmBytes(input.audio), input.expected_keep]),
      ).toEqual([
        ["voice.hear_local", 5 * SECOND, false],
        ["voice.hear_local", 10 * SECOND, false],
        ["voice.hear_local", 10 * SECOND, false],
        ["voice.hear_local", 10 * SECOND, false],
        ["voice.hear_local", 2 * SECOND, false],
      ]);

      const clickDraft = on.get(words.draft)!.onClick as () => void;
      await act(async () => {
        clickDraft();
        clickDraft();
      });
      expect(drafts).toHaveLength(1);
      expect(drafts[0]).toContain(
        "> [00:00] Part one\n> [00:05] Part two\n> [00:15] Part three\n> [00:25] Tail part",
      );
    },
  );

  /** The recorder's screen on a desktop whose engine is at `speech.server`. */
  async function openMeetings(add = vi.fn()) {
    installFakeIndexedDb();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    fakeDoc = makeFakeDocument();
    vi.stubGlobal("document", fakeDoc);
    vi.stubGlobal(
      "window",
      Object.assign(new EventTarget(), {
        HTMLIFrameElement: class {},
        location: { origin: speech.server },
      }),
    );
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:test-audio");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    fakeDoc.defaultView = window;
    root = createRoot(fakeDoc.body as never);
    let openMenu: (() => void) | undefined;
    function Host() {
      const notes = useMeetingNotes(add);
      openMenu = notes?.item.onSelect;
      return <>{notes?.dialog}</>;
    }
    async function render(composer = true) {
      await act(async () => {
        for (const listener of listeners) listener();
        root!.render(<MeetingHost>{composer && <Host />}</MeetingHost>);
        await flush();
      });
    }
    await render();
    await act(async () => {
      openMenu?.();
      await flush();
    });
    return render;
  }

  async function press(name: string) {
    await act(async () => {
      (on.get(name)!.onClick as () => void)();
      await flush();
    });
  }

  async function tick(name: string) {
    await act(async () => {
      (on.get(name)!.onChange as (v: boolean) => void)(true);
    });
  }

  async function capture(seconds: number, amplitude: number) {
    await act(async () => {
      earHooks.active!.onFrame!(tone(seconds, amplitude));
      await flush();
    });
  }

  it("explains catch-up before recording and keeps a connected owner's notes private until requested", async () => {
    speech.host = true;
    const add = vi.fn();
    await openMeetings(add);
    expect(on.get("Transcribe on this computer while recording")?.checked).toBe(false);
    await tick("Transcribe on this computer while recording");
    expect(fakeDoc!.body.textContent).toContain("transcribes missed audio on this computer");
    expect(on.get("Record meeting")?.disabled).toBe(true);
    await tick("Everyone has agreed to be recorded.");
    await press("Record meeting");
    call.mockResolvedValueOnce({ text: "Meeting words" });
    await capture(5, 0.1);
    await press("Stop recording");
    expect(add).not.toHaveBeenCalled();
    await press("Add notes to draft");
    expect(add).toHaveBeenCalledExactlyOnceWith(expect.stringContaining("[00:00] Meeting words"));
  });

  it("keeps Stop through a lost composer and catches up exact saved audio after host verification", async () => {
    speech.host = true;
    const add = vi.fn();
    const render = await openMeetings(add);
    await tick("Everyone has agreed to be recorded.");
    await tick("Transcribe on this computer while recording");
    await press("Record meeting");
    const late = deferred<{ text: string }>();
    call
      .mockResolvedValueOnce({ text: "First" })
      .mockReturnValueOnce(late.promise)
      .mockResolvedValueOnce({ text: "Second" })
      .mockResolvedValueOnce({ text: "Third" });
    await capture(5, 0.1);
    await capture(10, 0.2);
    const lost = call.mock.calls[1]!;
    speech.status = { state: "connecting" };
    await render(false);
    expect(fakeDoc!.body.textContent).toContain("Recording meeting");
    expect(lost[2].aborted).toBe(true);
    await capture(10, 0.3);
    expect(fakeDoc!.body.textContent).toContain("00:25");
    expect(on.get("Retry transcription")?.disabled).toBe(true);
    expect(call).toHaveBeenCalledTimes(2);
    const verified = deferred<unknown>();
    speech.verify.mockReturnValueOnce(verified.promise);
    speech.status = { state: "online" };
    await render();
    await capture(2, 0.4);
    expect(call).toHaveBeenCalledTimes(2);
    await act(async () => {
      verified.resolve({ host_owner: true, role: "owner" });
      await flush();
    });
    expect(call).toHaveBeenCalledTimes(2);
    await act(async () => {
      late.resolve({ text: "Stale answer" });
      await flush();
    });
    await act(async () => vi.waitFor(() => expect(call).toHaveBeenCalledTimes(4)));
    expect(speech.verify.mock.calls.map(([op]) => op)).toEqual([
      "people.me",
      "workspaces.list",
      "voice.local_status",
    ]);
    expect(call.mock.calls[2]![1].audio === lost[1].audio).toBe(true);
    expect(call.mock.calls[3]![1].audio === lost[1].audio).toBe(false);
    await press("Stop recording");
    expect(earHooks.active).toBeNull();
    expect(on.get("textarea")?.value).toBe("[00:00] First\n[00:05] Second\n[00:15] Third");
    expect(on.has("Resume transcription")).toBe(true);
    expect(on.has("Draft follow-up")).toBe(false);
    expect(add).not.toHaveBeenCalled();
  });

  it.each([
    "audio only",
    "changed host",
    "changed workspace",
    "retention enabled",
    "stale speech settings",
    "stopped offline",
  ] as const)("does not resume speech on reconnect when %s", async (reason) => {
    speech.host = true;
    const render = await openMeetings();
    await tick("Everyone has agreed to be recorded.");
    if (reason !== "audio only") await tick("Transcribe on this computer while recording");
    await press("Record meeting");
    speech.status = { state: "connecting" };
    await render(false);
    await capture(6, 0.2);
    if (reason === "stopped offline") await press("Stop recording");
    if (reason === "changed host") speech.verify.mockResolvedValueOnce({ role: "owner", host_owner: false });
    if (reason === "changed workspace")
      speech.verify
        .mockResolvedValueOnce({ role: "owner", host_owner: true })
        .mockResolvedValueOnce([{ ...speech.workspace, created_at: 2 }]);
    if (reason === "retention enabled") speech.voice = { keep: true };
    if (reason === "stale speech settings")
      speech.verify
        .mockResolvedValueOnce({ role: "owner", host_owner: true })
        .mockResolvedValueOnce([speech.workspace])
        .mockResolvedValueOnce({ ready: true, keep: false, listen: "openai", leaves: "OpenAI" });
    speech.status = { state: "online" };
    await render();
    if (reason === "changed host" || reason === "changed workspace" || reason === "stopped offline")
      expect(earHooks.active).toBeNull();
    else {
      await capture(10, 0.3);
      await press("Stop recording");
    }
    expect(call).not.toHaveBeenCalled();
  });

  it.each(["change chats", "sign out", "lose the workspace", "lose the host role"])(
    "stops and removes private words when you %s",
    async (change) => {
      speech.host = true;
      const render = await openMeetings();
      await tick("Everyone has agreed to be recorded.");
      await tick("Transcribe on this computer while recording");
      await press("Record meeting");
      call.mockResolvedValueOnce({ text: "Private words" });
      await capture(5, 0.1);
      expect(fakeDoc!.body.textContent).toContain("Private words");
      if (change !== "change chats") {
        speech.status = { state: "connecting" };
        await render(false);
        await capture(10, 0.2);
        if (change === "lose the workspace") speech.workspace = { ...speech.workspace, id: "ws-2" };
        if (change === "lose the host role") speech.host = false;
        speech.status = { state: change === "sign out" ? "denied" : "online" };
      }
      await render(false);
      expect(earHooks.active).toBeNull();
      await render();
      expect(fakeDoc!.body.textContent).not.toContain("Private words");
      expect(call).toHaveBeenCalledTimes(1);
    },
  );

  it.each([
    ["speech leaves this computer", { leaves: "OpenAI" }, undefined],
    ["speech is set to OpenAI", { listen: "openai" }, undefined],
    ["recordings are kept", { keep: true }, undefined],
    ["the speech model is missing", { ready: false }, undefined],
    ["the engine is on another computer", {}, "https://engine.example.test"],
  ] as const)("records audio only and offers no live transcription when %s", async (_why, voice, server) => {
    speech.voice = voice;
    if (server) speech.server = server;
    await openMeetings();
    expect(on.has("Transcribe on this computer while recording")).toBe(false);
    await tick("Everyone has agreed to be recorded.");
    await press("Record meeting");
    for (let s = 0; s < 16; s++) {
      await act(async () => {
        earHooks.active?.onFrame?.(tone(1));
        await flush();
      });
    }
    await press("Stop recording");
    expect(call).not.toHaveBeenCalled();
  });

  it("keeps the next recording controllable when a cancelled microphone request fails late", async () => {
    const abandoned = deferred();
    earHooks.requests.push(abandoned.promise);
    await openMeetings();
    await tick("Everyone has agreed to be recorded.");
    await press("Record meeting");
    await press("Cancel");

    await tick("Everyone has agreed to be recorded.");
    await press("Record meeting");
    const microphone = earHooks.active;
    expect(microphone).not.toBeNull();
    await act(async () => {
      abandoned.reject(new DOMException("denied", "NotAllowedError"));
      await flush();
    });

    expect(fakeDoc!.body.textContent).toContain("Recording meeting");
    expect(fakeDoc!.body.textContent).not.toContain("The microphone is not allowed");
    await press("Stop recording");
    expect(earHooks.active).toBeNull();
  });

  it("restarts after every live part was missed: same language, whole backlog in order, abortable", async () => {
    installFakeIndexedDb();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    fakeDoc = makeFakeDocument();
    vi.stubGlobal("document", fakeDoc);
    vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:test-audio");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    fakeDoc.defaultView = window;
    root = createRoot(fakeDoc.body as never);

    // Hindi was chosen for the recording while the app itself stays in English.
    const offline = vi.fn(async () => Promise.reject(new Error("offline")));
    const scope = blankMeeting().scope;
    const recorder = new MeetingRecorder(
      blankMeeting(),
      { level: () => {}, saved: () => {}, done: () => {} },
      { live: { language: "hi", transcribe: offline } },
    );
    for (let block = 0; block < 15; block++) {
      recorder.push(tone(5));
      await flush();
    }
    recorder.stop(true);
    await flush();
    expect(offline).toHaveBeenCalledTimes(1);

    // A restart has nothing but what was saved.
    const [saved] = await savedMeetings(scope);
    expect(saved).toMatchObject({ finished: false, bytes: 75 * SECOND, heard: 0, language: "hi" });

    let stalled: AbortSignal | undefined;
    call
      .mockImplementationOnce((_op, _input, signal: AbortSignal) => {
        stalled = signal;
        return new Promise((_resolve, reject) =>
          signal.addEventListener("abort", () => reject(signal.reason)),
        );
      })
      .mockResolvedValueOnce({ text: "Earlier part" })
      .mockResolvedValueOnce({ text: "Later part" });
    await act(async () => {
      root!.render(<ReviewMeeting meeting={saved!} local back={() => {}} add={() => {}} />);
      await flush();
    });
    await press("Transcribe on this computer");
    await act(async () => vi.waitFor(() => expect(call).toHaveBeenCalledTimes(1)));
    await press("Stop transcription");
    expect(stalled?.aborted).toBe(true);
    expect(fakeDoc.body.textContent).not.toContain("Transcription stopped");
    expect((await savedMeetings(scope))[0]).toMatchObject({ heard: 0, notes: "" });

    await press("Transcribe on this computer");
    await act(async () => {
      await vi.waitFor(() => expect(on.get("textarea")?.value).toContain("Later part"));
      await flush();
    });
    const sent = call.mock.calls.slice(1).map(([, input]) => input);
    expect(sent.map((input) => input.language)).toEqual(["hi", "hi"]);
    const parts = sent.map((input) => decodedWavPcmBytes(input.audio));
    expect(parts[0]).toBeLessThanOrEqual(60 * SECOND);
    expect(parts[0]! + parts[1]!).toBe(75 * SECOND);
    expect(on.get("textarea")?.value).toMatch(/^\[00:00\] Earlier part\n\[00:\d\d\] Later part$/);
    expect((await savedMeetings(scope))[0]).toMatchObject({ heard: 75 * SECOND });
  });
});
