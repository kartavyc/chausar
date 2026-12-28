/** Stored only in this browser profile. Never part of a workspace backup or a chat attachment. */
export type Meeting = {
  scope: string;
  id: string;
  started: number;
  title: string;
  notes: string;
  bytes: number;
  heard: number;
  language?: "en" | "hi";
  finished: boolean;
  online?: boolean;
  revision: number;
};

export function meetingScope(server: { id: string; url: string }, workspace: string, identity: string) {
  const desktop = server.url === window.__CHAUSAR__?.url;
  const local =
    (desktop || server.url === window.location.origin) &&
    /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(server.url).hostname);
  return { scope: JSON.stringify([desktop && local ? "desktop" : server.id, workspace, identity]), local };
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("chausar.meetings", 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore("meetings", { keyPath: ["scope", "id"] });
      request.result.createObjectStore("audio");
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function transact<T>(
  mode: IDBTransactionMode,
  start: (meetings: IDBObjectStore, audio: IDBObjectStore) => () => T,
  signal?: AbortSignal,
): Promise<T> {
  signal?.throwIfAborted();
  const db = await open();
  try {
    signal?.throwIfAborted();
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(["meetings", "audio"], mode);
      const abort = () => {
        try {
          tx.abort();
        } catch {
          // The transaction may have finished before its completion event arrives.
        }
      };
      tx.onabort = () => {
        signal?.removeEventListener("abort", abort);
        reject(signal?.reason ?? tx.error ?? new Error("Meeting changed in another window"));
      };
      const result = start(tx.objectStore("meetings"), tx.objectStore("audio"));
      signal?.addEventListener("abort", abort, { once: true });
      tx.oncomplete = () => {
        signal?.removeEventListener("abort", abort);
        try {
          resolve(result());
        } catch (error) {
          reject(error);
        }
      };
    });
  } finally {
    db.close();
  }
}

const pieces = (m: Meeting) => IDBKeyRange.bound([m.scope, m.id, 0], [m.scope, m.id, Infinity]);
const inScope = (scope: string) => IDBKeyRange.bound([scope, ""], [scope, []]);

export function meetingCount(scope: string) {
  return transact("readonly", (meetings) => {
    const result = meetings.count(inScope(scope));
    return () => result.result;
  });
}

export function savedMeetings(scope: string): Promise<Meeting[]> {
  return transact("readonly", (meetings) => {
    const request = meetings.getAll(inScope(scope));
    return () => (request.result as Meeting[]).sort((a, b) => b.started - a.started);
  });
}

export function savedMeeting(scope: string, id: string): Promise<Meeting | undefined> {
  return transact("readonly", (meetings) => {
    const request = meetings.get([scope, id]);
    return () => request.result;
  });
}

export function recording(m: Meeting): Promise<Blob> {
  return transact("readonly", (_, audio) => {
    const request = audio.getAll(pieces(m));
    return () => new Blob(request.result);
  });
}

export type DeviceRecording = Pick<
  Meeting,
  "scope" | "id" | "title" | "started" | "bytes" | "finished" | "revision"
>;

function deviceRecording(item: Meeting | undefined, scope: string): DeviceRecording | undefined {
  if (!item || item.scope !== scope || (item.online !== undefined && item.online !== false)) return;
  const { id, title, started, bytes, finished, revision } = item;
  if (
    typeof id !== "string" ||
    !id ||
    typeof title !== "string" ||
    !Number.isSafeInteger(started) ||
    started < 0 ||
    started > 8.64e15 ||
    !Number.isSafeInteger(bytes) ||
    bytes <= 0 ||
    bytes > 0xffffffff - 36 ||
    bytes % 2 !== 0 ||
    typeof finished !== "boolean" ||
    !Number.isSafeInteger(revision) ||
    revision < 1
  )
    return;
  return { scope, id, title, started, bytes, finished, revision };
}

export function listDeviceRecordings(scope: string) {
  return transact("readonly", (meetings) => {
    const request = meetings.getAll(inScope(scope));
    return () => {
      const items: DeviceRecording[] = [];
      let unreadable = false;
      for (const saved of request.result as Meeting[]) {
        if (saved?.online === true) continue;
        const item = deviceRecording(saved, scope);
        if (item) items.push(item);
        else unreadable = true;
      }
      return { items: items.sort((a, b) => b.started - a.started), unreadable };
    };
  });
}

export class LocalRecordingError extends Error {
  constructor(readonly issue: "changed" | "audio") {
    super(issue);
  }
}

/** Recheck the reviewed item and touch only that reader's bytes in the same transaction. */
export async function actOnDeviceRecording(
  scope: string,
  reviewed: DeviceRecording,
  action: "export" | "remove",
  signal: AbortSignal,
): Promise<Blob | undefined> {
  if (reviewed.scope !== scope) throw new LocalRecordingError("changed");
  return transact(
    action === "remove" ? "readwrite" : "readonly",
    (meetings, audio) => {
      let matches = false;
      let position = 0;
      let corrupt = false;
      const chunks: Blob[] = [];
      const key = [scope, reviewed.id];
      const last = meetings.get(key);
      last.onsuccess = () => {
        const current = deviceRecording(last.result, scope);
        if (
          !current ||
          current.id !== reviewed.id ||
          current.revision !== reviewed.revision ||
          current.title !== reviewed.title ||
          current.started !== reviewed.started ||
          current.bytes !== reviewed.bytes ||
          current.finished !== reviewed.finished
        )
          return;
        matches = true;
        // Include the entire key prefix, even when an audio chunk has a damaged offset.
        const range = IDBKeyRange.bound(key, [scope, reviewed.id + "\u0000"], false, true);
        if (action === "remove") {
          meetings.delete(key);
          audio.delete(range);
          return;
        }
        const request = audio.openCursor(range);
        request.onsuccess = () => {
          const entry = request.result;
          if (!entry) return;
          const chunk: unknown = entry.value;
          if (
            !Array.isArray(entry.key) ||
            entry.key.length !== 3 ||
            !(chunk instanceof Blob) ||
            !chunk.size ||
            chunk.size % 2 !== 0 ||
            entry.key[2] !== position + chunk.size ||
            position + chunk.size > current.bytes
          ) {
            corrupt = true;
            return;
          }
          position += chunk.size;
          chunks.push(chunk);
          entry.continue();
        };
      };
      return () => {
        if (!matches) throw new LocalRecordingError("changed");
        if (action === "remove") return;
        if (corrupt || position !== reviewed.bytes) throw new LocalRecordingError("audio");
        return new Blob(chunks);
      };
    },
    signal,
  );
}

/** Read only the committed PCM bytes in [start, end) without loading earlier chunks. */
export function recordingSlice(m: Meeting, start: number, end: number): Promise<Blob> {
  if (start < 0 || end < start || end > m.bytes) return Promise.reject(new Error("Incomplete recording"));
  if (start === end) return Promise.resolve(new Blob());
  return transact("readonly", (_, audio) => {
    const parts: Blob[] = [];
    let cursor = start;
    const range = IDBKeyRange.bound([m.scope, m.id, start], [m.scope, m.id, Infinity], true, false);
    const request = audio.openCursor(range);
    request.onsuccess = () => {
      const entry = request.result;
      if (!entry) {
        if (cursor < end) audio.transaction.abort();
        return;
      }
      if (cursor >= end) return;
      const key = entry.key as [string, string, number];
      const piece = entry.value as Blob;
      const pieceEnd = key[2];
      const pieceStart = pieceEnd - piece.size;
      if (pieceStart > cursor || pieceEnd <= cursor) {
        audio.transaction.abort();
        return;
      }
      const from = cursor - pieceStart;
      const to = Math.min(end, pieceEnd) - pieceStart;
      parts.push(from === 0 && to === piece.size ? piece : piece.slice(from, to));
      cursor = Math.min(end, pieceEnd);
      if (cursor < end) entry.continue();
    };
    return () => {
      if (cursor !== end) throw new Error("Incomplete recording");
      return new Blob(parts);
    };
  });
}

/** Keep the PCM and its length together. Reject a stale tab, including after deletion. */
export function saveMeeting(m: Meeting, piece?: Blob | "delete"): Promise<void> {
  return transact("readwrite", (meetings, audio) => {
    const key = [m.scope, m.id];
    const last = meetings.get(key);
    last.onsuccess = () => {
      const previous: Meeting | undefined = last.result;
      if (
        (previous?.revision ?? 0) !== m.revision - 1 ||
        (previous?.bytes ?? 0) + (piece instanceof Blob ? piece.size : 0) !== m.bytes
      ) {
        meetings.transaction.abort();
        return;
      }
      if (piece === "delete") {
        meetings.delete(key);
        audio.delete(pieces(m));
      } else {
        if (piece) audio.add(piece, [...key, m.bytes]);
        meetings.put(m);
      }
    };
    return () => undefined;
  });
}
