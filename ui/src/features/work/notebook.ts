import { t } from "@/i18n";
import type { Me } from "@/contracts";

/** No text or links go in preferences, addresses, analytics or the engine. A browser
 * profile is the security boundary, as it is for device-local meeting recordings. */
export const statuses = ["open", "later", "done"] as const;
export type State = (typeof statuses)[number];
export type Content = { title: string; text: string; state: State };
export type Note = Content & {
  id: string;
  modified: number;
  // Write the claim before dispatch. An interruption must not turn into a second task.
  shared?: { origin: string; task?: string };
};
export type Book = { revision: string; notes: Note[] };
export const maxNotes = 200;
export const maxBytes = 8 * 1024 * 1024;
export const titleSize = 140;
export const bodySize = 4000;
export const fresh = (): Book => ({ revision: "", notes: [] });
export function notebookKey(url: string, workspace: string, me?: Me) {
  if (!me || !workspace || (!me.device_id && me.role !== "owner")) return null;
  return JSON.stringify([new URL(url).origin, workspace, me.role, me.device_id ?? null]);
}

// Best effort against accidental pastes. The notebook is explicitly not a password store.
export function sensitive(value: string) {
  return /PRIVATE KEY-----|\b(?:bearer|basic)\s+[a-z0-9._~+/=-]{8,}|(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key)["']?\s*(?:[:=]|\sis\s)\s*["']?[^\s"',}&]+|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[A-Za-z0-9_-]{10,}|:\/\/[^/\s:]+:[^/\s@]+@/i.test(
    value,
  );
}

export function valid(c: Content) {
  return (
    typeof c?.title === "string" &&
    typeof c.text === "string" &&
    statuses.includes(c.state) &&
    Boolean(c.title.trim()) &&
    c.title.length <= titleSize &&
    c.text.length <= bodySize &&
    !/[\r\n]/.test(c.title) &&
    !/[\u202a-\u202e\u2066-\u2069]/.test(c.title + c.text) &&
    !sensitive(c.title + "\n" + c.text)
  );
}
const content = ({ title, text, state }: Content): Content => ({ title, text, state });
export function backup(notes: Note[]) {
  return JSON.stringify({ format: "chausar-notes-1", notes: notes.map(content) }, null, 2);
}
export function restore(raw: string, existing: Note[]): Content[] | null {
  if (raw.length > maxBytes || new TextEncoder().encode(raw).byteLength > maxBytes) return null;
  try {
    const file = JSON.parse(raw);
    if (
      file.format !== "chausar-notes-1" ||
      !Array.isArray(file.notes) ||
      !file.notes.length ||
      file.notes.length > maxNotes
    )
      return null;
    const known = new Set(existing.map((n) => JSON.stringify([n.title, n.text])));
    const result: Content[] = [];
    for (const item of file.notes) {
      if (!valid(item)) return null;
      // Never take identifiers, linkage, dates or an account from a file.
      const key = JSON.stringify([item.title, item.text]);
      if (known.has(key)) continue;
      known.add(key);
      result.push(content(item));
    }
    return result;
  } catch {
    return null;
  }
}

export class Changed extends Error {}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("chausar.notes", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("books");
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
}

// One bounded record per device, workspace and identity. Check revisions inside
// the same transaction for edits, imports, clear and the two steps of a handoff.
async function transaction(key: string, change?: { before: Book; notes: Note[] }): Promise<Book> {
  const db = await open();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction("books", change ? "readwrite" : "readonly");
      const books = tx.objectStore("books");
      const request = books.get(key);
      let result: Book;
      let stale = false;
      tx.onabort = () => reject(stale ? new Changed() : tx.error);
      tx.oncomplete = () => resolve(result);
      request.onsuccess = () => {
        result = request.result ?? fresh();
        if (!change) return;
        if (result.revision !== change.before.revision) {
          stale = true;
          tx.abort();
          return;
        }
        if (change.notes.length > maxNotes || !change.notes.every(valid)) {
          tx.abort();
          return;
        }
        result = { revision: crypto.randomUUID(), notes: change.notes };
        // Keep a fresh revision even when empty so an older tab cannot resurrect notes.
        books.put(result, key);
      };
    });
  } finally {
    db.close();
  }
}
export const readBook = (key: string) => transaction(key);
export const replaceBook = (key: string, before: Book, notes: Note[]) => transaction(key, { before, notes });

export function saveText(filename: string, text: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(
    new Blob([text], { type: filename.endsWith(".json") ? "application/json" : "text/plain;charset=utf-8" }),
  );
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
}

export const privateWords = () =>
  t(
    "On this device only. People using this computer profile could read these notes. Avoid passwords and keys.",
  );
export function localFailure(e: unknown) {
  return e instanceof Changed
    ? t("Notes changed in another window. Reopen My notes to see the latest version.")
    : t("Could not save on this device. Check available space and browser storage.");
}
export type Shelf = {
  scope: string;
  book: Book;
  accept: (next: Book) => void;
  change: (notes: Note[]) => Promise<Book>;
};
