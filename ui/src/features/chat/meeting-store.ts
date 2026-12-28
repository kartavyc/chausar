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
): Promise<T> {
  const db = await open();
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(["meetings", "audio"], mode);
      tx.onabort = () => reject(tx.error ?? new Error("Meeting changed in another window"));
      const result = start(tx.objectStore("meetings"), tx.objectStore("audio"));
      tx.oncomplete = () => {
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

export function meetingCount(scope: string) {
  return transact("readonly", (meetings) => {
    const result = meetings.count(IDBKeyRange.bound([scope, ""], [scope, []]));
    return () => result.result;
  });
}

export function savedMeetings(scope: string): Promise<Meeting[]> {
  return transact("readonly", (meetings) => {
    const request = meetings.getAll(IDBKeyRange.bound([scope, ""], [scope, []]));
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
